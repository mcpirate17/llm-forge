//! Syntax-only facts for Forge's structural code graph.
//!
//! These parsers do not infer dynamic dispatch, imports, or semantic similarity.
//! A caller must resolve each call conservatively against definitions it indexed.

use ruff_python_ast as ast;
use ruff_python_ast::visitor::source_order::{walk_expr, walk_stmt, SourceOrderVisitor};
use std::fmt;
use syn::spanned::Spanned;
use syn::visit::{self, Visit};

#[derive(Clone, Debug, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Definition {
    /// Stable within a file while the lexical scope and name are unchanged.
    pub qualified: String,
    pub name: String,
    pub kind: String,
    pub line_start: usize,
    pub line_end: usize,
    pub signature: String,
}

#[derive(Clone, Debug, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Call {
    /// Lexical definition containing the call; empty for module-level calls.
    pub caller: String,
    /// Syntactic call path, such as `helper`, `self.helper`, or `module.helper`.
    pub target: String,
    pub line: usize,
}

#[derive(Clone, Debug, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Import {
    /// Local name used at a call site.
    pub alias: String,
    /// Dotted Python module path. A leading dot denotes a relative import.
    pub module: String,
    /// Imported definition name; absent for `import module`.
    pub member: Option<String>,
}

#[derive(Clone, Debug, Default, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct FileFacts {
    pub definitions: Vec<Definition>,
    pub calls: Vec<Call>,
    pub imports: Vec<Import>,
    /// Calls whose callable is a dynamic expression and has no static path.
    pub dynamic_calls: usize,
    /// Module names passed as string literals to `import_module`, `__import__`,
    /// `run_module` or pytest's `importorskip`.
    #[serde(default)]
    pub literal_imports: Vec<String>,
    /// Import-by-name sites whose target is not a string literal (or is a file path).
    #[serde(default)]
    pub dynamic_imports: usize,
    /// Process launches: `subprocess.*`, `os.system`, `os.exec*`, `os.spawn*`, `os.popen`.
    #[serde(default)]
    pub process_spawns: usize,
    /// Reads of files as data: `ast.parse`, `inspect.getsource*`, `read_text`, `read_bytes`, `glob`.
    #[serde(default)]
    pub file_reads: usize,
    /// Literal include/import paths from the native multi-language syntax registry.
    #[serde(default)]
    pub path_imports: Vec<String>,
    /// Syntax facts are useful, but do not close linker/bundler/type-checker dependencies.
    #[serde(default)]
    pub cross_file_incomplete: bool,
}

#[derive(Debug)]
pub struct ParseError(pub String);

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for ParseError {}

struct Lines(Vec<usize>);

impl Lines {
    fn new(source: &str) -> Self {
        let mut starts = vec![0];
        starts.extend(
            source
                .bytes()
                .enumerate()
                .filter_map(|(i, byte)| (byte == b'\n').then_some(i + 1)),
        );
        Self(starts)
    }

    fn at(&self, offset: usize) -> usize {
        self.0.partition_point(|start| *start <= offset)
    }
}

fn py_path(expr: &ast::Expr) -> Option<String> {
    match expr {
        ast::Expr::Name(name) => Some(name.id.as_str().to_owned()),
        ast::Expr::Attribute(attr) => Some(format!(
            "{}.{}",
            py_path(attr.value.as_ref())?,
            attr.attr.as_str()
        )),
        _ => None,
    }
}

struct PythonCollector<'a> {
    source: &'a str,
    lines: Lines,
    scope: Vec<String>,
    facts: FileFacts,
}

impl PythonCollector<'_> {
    fn definition(&mut self, name: &str, kind: &'static str, range: ruff_text_size::TextRange) {
        let qualified = if self.scope.is_empty() {
            name.to_owned()
        } else {
            format!("{}.{}", self.scope.join("."), name)
        };
        let start = self.lines.at(range.start().to_usize());
        let end = self.lines.at(range.end().to_usize().saturating_sub(1));
        let raw_signature = self
            .source
            .lines()
            .nth(start.saturating_sub(1))
            .unwrap_or_default()
            .trim();
        let signature = raw_signature
            .char_indices()
            .take_while(|(index, _)| *index < 512)
            .map(|(_, ch)| ch)
            .collect();
        self.facts.definitions.push(Definition {
            qualified,
            name: name.to_owned(),
            kind: kind.to_owned(),
            line_start: start,
            line_end: end.max(start),
            signature,
        });
    }
}

const IMPORT_BY_NAME: [&str; 4] = ["import_module", "__import__", "run_module", "importorskip"];
const IMPORT_BY_PATH: [&str; 3] = ["run_path", "spec_from_file_location", "load_source"];
const FILE_READS: [&str; 12] = [
    "parse",
    "getsource",
    "getsourcelines",
    "getsourcefile",
    "read_text",
    "read_bytes",
    "glob",
    "rglob",
    "iterdir",
    "walk",
    "listdir",
    "scandir",
];

impl PythonCollector<'_> {
    /// Record import-by-name sites, process launches and data reads. These are the
    /// dependencies the import graph cannot see; the selector treats files that
    /// carry them as always-run when anything they depend on changes.
    fn classify_call(&mut self, target: &str, call: &ast::ExprCall) {
        let (head, last) = target.rsplit_once('.').unwrap_or(("", target));
        if IMPORT_BY_NAME.contains(&last) {
            match call.arguments.args.first() {
                Some(ast::Expr::StringLiteral(text))
                    if !text.value.to_str().is_empty() && !text.value.to_str().starts_with('.') =>
                {
                    self.facts
                        .literal_imports
                        .push(text.value.to_str().to_owned());
                }
                _ => self.facts.dynamic_imports += 1,
            }
        } else if IMPORT_BY_PATH.contains(&last) {
            self.facts.dynamic_imports += 1;
        }
        let spawns = match head {
            "subprocess" => true,
            "os" => {
                matches!(last, "system" | "popen")
                    || last.starts_with("exec")
                    || last.starts_with("spawn")
            }
            _ => matches!(last, "Popen" | "check_output" | "check_call"),
        };
        if spawns {
            self.facts.process_spawns += 1;
        }
        if FILE_READS.contains(&last)
            && (last != "parse" || head == "ast")
            && (last != "walk" || head == "os")
        {
            self.facts.file_reads += 1;
        }
    }
}

impl<'a> SourceOrderVisitor<'a> for PythonCollector<'_> {
    fn visit_stmt(&mut self, statement: &'a ast::Stmt) {
        match statement {
            ast::Stmt::FunctionDef(function) => {
                let name = function.name.as_str();
                let kind = if self.scope.is_empty() {
                    "Function"
                } else {
                    "Method"
                };
                self.definition(name, kind, function.range);
                self.scope.push(name.to_owned());
                for child in &function.body {
                    self.visit_stmt(child);
                }
                self.scope.pop();
            }
            ast::Stmt::ClassDef(class) => {
                let name = class.name.as_str();
                self.definition(name, "Class", class.range);
                self.scope.push(name.to_owned());
                for child in &class.body {
                    self.visit_stmt(child);
                }
                self.scope.pop();
            }
            ast::Stmt::Import(import) => {
                for alias in &import.names {
                    self.facts.imports.push(Import {
                        alias: alias
                            .asname
                            .as_ref()
                            .map_or(alias.name.as_str(), |name| name.as_str())
                            .to_owned(),
                        module: alias.name.as_str().to_owned(),
                        member: None,
                    });
                }
            }
            ast::Stmt::ImportFrom(import) => {
                let module = format!(
                    "{}{}",
                    ".".repeat(import.level as usize),
                    import.module.as_ref().map_or("", |name| name.as_str())
                );
                for alias in &import.names {
                    // A star import binds no name callers can resolve, but it does load
                    // the module, so it is a module import.
                    if alias.name.as_str() == "*" {
                        self.facts.imports.push(Import {
                            alias: "*".to_owned(),
                            module: module.clone(),
                            member: None,
                        });
                        continue;
                    }
                    self.facts.imports.push(Import {
                        alias: alias
                            .asname
                            .as_ref()
                            .map_or(alias.name.as_str(), |name| name.as_str())
                            .to_owned(),
                        module: module.clone(),
                        member: Some(alias.name.as_str().to_owned()),
                    });
                }
            }
            _ => walk_stmt(self, statement),
        }
    }

    fn visit_expr(&mut self, expression: &'a ast::Expr) {
        if let ast::Expr::Call(call) = expression {
            if let Some(target) = py_path(call.func.as_ref()) {
                self.classify_call(&target, call);
                self.facts.calls.push(Call {
                    caller: self.scope.join("."),
                    target,
                    line: self.lines.at(call.range.start().to_usize()),
                });
            } else {
                self.facts.dynamic_calls += 1;
            }
        }
        walk_expr(self, expression);
    }
}

pub fn extract_python(source: &str) -> Result<FileFacts, ParseError> {
    let module = ruff_python_parser::parse_module(source)
        .map_err(|error| ParseError(error.to_string()))?
        .into_syntax();
    let mut collector = PythonCollector {
        source,
        lines: Lines::new(source),
        scope: Vec::new(),
        facts: FileFacts::default(),
    };
    for statement in &module.body {
        collector.visit_stmt(statement);
    }
    Ok(collector.facts)
}

fn rust_path(path: &syn::Path) -> String {
    path.segments
        .iter()
        .map(|segment| segment.ident.to_string())
        .collect::<Vec<_>>()
        .join("::")
}

fn rust_type_name(ty: &syn::Type) -> Option<String> {
    match ty {
        syn::Type::Path(path) => Some(rust_path(&path.path)),
        syn::Type::Reference(reference) => rust_type_name(&reference.elem),
        _ => None,
    }
}

fn rust_signature(lines: &[&str], span: proc_macro2::Span) -> String {
    let start = span.start().line.saturating_sub(1);
    let end = span
        .end()
        .line
        .saturating_sub(1)
        .min(lines.len().saturating_sub(1));
    if start >= lines.len() || start > end {
        return String::new();
    }
    let joined = lines[start..=end]
        .iter()
        .map(|line| line.trim())
        .filter(|line| !line.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    let trimmed = joined.trim_end_matches('{').trim();
    trimmed
        .char_indices()
        .take_while(|(index, _)| *index < 512)
        .map(|(_, ch)| ch)
        .collect()
}

fn collect_use_tree(prefix: &mut Vec<String>, tree: &syn::UseTree, imports: &mut Vec<Import>) {
    match tree {
        syn::UseTree::Path(path) => {
            prefix.push(path.ident.to_string());
            collect_use_tree(prefix, &path.tree, imports);
            prefix.pop();
        }
        syn::UseTree::Name(name) => {
            let ident = name.ident.to_string();
            if ident == "self" {
                if let Some(alias) = prefix.last() {
                    imports.push(Import {
                        alias: alias.clone(),
                        module: prefix.join("::"),
                        member: None,
                    });
                }
            } else if !prefix.is_empty() {
                imports.push(Import {
                    alias: ident.clone(),
                    module: prefix.join("::"),
                    member: Some(ident),
                });
            }
        }
        syn::UseTree::Rename(rename) => {
            let ident = rename.ident.to_string();
            let alias = rename.rename.to_string();
            if ident == "self" {
                if !prefix.is_empty() {
                    imports.push(Import {
                        alias,
                        module: prefix.join("::"),
                        member: None,
                    });
                }
            } else if !prefix.is_empty() {
                imports.push(Import {
                    alias,
                    module: prefix.join("::"),
                    member: Some(ident),
                });
            }
        }
        syn::UseTree::Group(group) => {
            for item in &group.items {
                collect_use_tree(prefix, item, imports);
            }
        }
        syn::UseTree::Glob(_) => {
            if !prefix.is_empty() {
                imports.push(Import {
                    alias: "*".to_owned(),
                    module: prefix.join("::"),
                    member: None,
                });
            }
        }
    }
}

struct RustCollector<'a> {
    lines: Vec<&'a str>,
    scope: Vec<String>,
    facts: FileFacts,
}

impl<'a> RustCollector<'a> {
    fn new(source: &'a str) -> Self {
        Self {
            lines: source.lines().collect(),
            scope: Vec::new(),
            facts: FileFacts::default(),
        }
    }

    fn definition_with_signature(
        &mut self,
        name: &str,
        kind: &'static str,
        span: proc_macro2::Span,
        signature: String,
    ) {
        let qualified = if self.scope.is_empty() {
            name.to_owned()
        } else {
            format!("{}::{name}", self.scope.join("::"))
        };
        self.facts.definitions.push(Definition {
            qualified,
            name: name.to_owned(),
            kind: kind.to_owned(),
            line_start: span.start().line,
            line_end: span.end().line.max(span.start().line),
            signature,
        });
    }

    fn definition(&mut self, name: &str, kind: &'static str, span: proc_macro2::Span) {
        self.definition_with_signature(name, kind, span, String::new());
    }
}

impl<'ast> Visit<'ast> for RustCollector<'_> {
    fn visit_item_use(&mut self, node: &'ast syn::ItemUse) {
        let mut prefix = Vec::new();
        collect_use_tree(&mut prefix, &node.tree, &mut self.facts.imports);
    }

    fn visit_item_mod(&mut self, node: &'ast syn::ItemMod) {
        let name = node.ident.to_string();
        self.definition(&name, "Module", node.span());
        self.scope.push(name);
        visit::visit_item_mod(self, node);
        self.scope.pop();
    }

    fn visit_item_struct(&mut self, node: &'ast syn::ItemStruct) {
        self.definition(&node.ident.to_string(), "Struct", node.span());
    }

    fn visit_item_enum(&mut self, node: &'ast syn::ItemEnum) {
        self.definition(&node.ident.to_string(), "Enum", node.span());
    }

    fn visit_item_fn(&mut self, node: &'ast syn::ItemFn) {
        let name = node.sig.ident.to_string();
        let kind = if node.attrs.iter().any(|attr| {
            attr.path()
                .segments
                .last()
                .is_some_and(|part| part.ident == "test")
        }) {
            "Test"
        } else {
            "Function"
        };
        let sig = rust_signature(&self.lines, node.sig.span());
        self.definition_with_signature(&name, kind, node.span(), sig);
        self.scope.push(name);
        visit::visit_item_fn(self, node);
        self.scope.pop();
    }

    fn visit_item_impl(&mut self, node: &'ast syn::ItemImpl) {
        let Some(type_name) = rust_type_name(&node.self_ty) else {
            visit::visit_item_impl(self, node);
            return;
        };
        self.scope.push(type_name);
        if let Some((_, trait_path, _)) = &node.trait_ {
            self.scope.push(rust_path(trait_path));
        }
        visit::visit_item_impl(self, node);
        if node.trait_.is_some() {
            self.scope.pop();
        }
        self.scope.pop();
    }

    fn visit_item_trait(&mut self, node: &'ast syn::ItemTrait) {
        let name = node.ident.to_string();
        self.definition(&name, "Trait", node.span());
        self.scope.push(name);
        visit::visit_item_trait(self, node);
        self.scope.pop();
    }

    fn visit_trait_item_fn(&mut self, node: &'ast syn::TraitItemFn) {
        let name = node.sig.ident.to_string();
        let sig = rust_signature(&self.lines, node.sig.span());
        self.definition_with_signature(&name, "Method", node.span(), sig);
        self.scope.push(name);
        visit::visit_trait_item_fn(self, node);
        self.scope.pop();
    }

    fn visit_impl_item_fn(&mut self, node: &'ast syn::ImplItemFn) {
        let name = node.sig.ident.to_string();
        let sig = rust_signature(&self.lines, node.sig.span());
        self.definition_with_signature(&name, "Method", node.span(), sig);
        self.scope.push(name);
        visit::visit_impl_item_fn(self, node);
        self.scope.pop();
    }

    fn visit_expr_call(&mut self, node: &'ast syn::ExprCall) {
        match node.func.as_ref() {
            syn::Expr::Path(path) => self.facts.calls.push(Call {
                caller: self.scope.join("::"),
                target: rust_path(&path.path),
                line: node.span().start().line,
            }),
            _ => self.facts.dynamic_calls += 1,
        }
        visit::visit_expr_call(self, node);
    }

    fn visit_expr_method_call(&mut self, node: &'ast syn::ExprMethodCall) {
        let receiver = match node.receiver.as_ref() {
            syn::Expr::Path(path) => rust_path(&path.path),
            _ => String::new(),
        };
        if receiver.is_empty() {
            self.facts.dynamic_calls += 1;
        } else {
            self.facts.calls.push(Call {
                caller: self.scope.join("::"),
                target: format!("{receiver}::{}", node.method),
                line: node.span().start().line,
            });
        }
        visit::visit_expr_method_call(self, node);
    }
}

pub fn extract_rust(source: &str) -> Result<FileFacts, ParseError> {
    let file = syn::parse_file(source).map_err(|error| ParseError(error.to_string()))?;
    let mut collector = RustCollector::new(source);
    collector.visit_file(&file);
    Ok(collector.facts)
}

/// Keep the mature Python/Rust analyzers and share the multi-language registry
/// with interactive inspection and patch validation.
pub fn extract(source: &str, language: &str) -> Result<FileFacts, ParseError> {
    match language {
        "python" => extract_python(source),
        "rust" => extract_rust(source),
        _ => crate::syntax::Language::from_name(language)
            .and_then(|language| crate::syntax::inspect(source, language))
            .map(|inspection| inspection.graph_facts())
            .map_err(|error| ParseError(error.to_string())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extract_rust_captures_use_imports_and_function_signatures() {
        let src = r#"
use crate::alpha::{self, beta, gamma as delta};
use super::sibling::helper;

pub fn compute(
    x: usize,
    y: &str,
) -> bool {
    delta(x) && helper(y)
}

struct Worker;
impl Worker {
    fn run(&self, limit: u32) -> usize {
        beta(limit)
    }
}
"#;
        let facts = extract_rust(src).unwrap();
        assert!(facts.imports.contains(&Import {
            alias: "alpha".into(),
            module: "crate::alpha".into(),
            member: None,
        }));
        assert!(facts.imports.contains(&Import {
            alias: "beta".into(),
            module: "crate::alpha".into(),
            member: Some("beta".into()),
        }));
        assert!(facts.imports.contains(&Import {
            alias: "delta".into(),
            module: "crate::alpha".into(),
            member: Some("gamma".into()),
        }));
        assert!(facts.imports.contains(&Import {
            alias: "helper".into(),
            module: "super::sibling".into(),
            member: Some("helper".into()),
        }));
        let compute = facts
            .definitions
            .iter()
            .find(|d| d.qualified == "compute")
            .unwrap();
        assert_eq!(
            compute.signature,
            "pub fn compute( x: usize, y: &str, ) -> bool"
        );
        let run = facts
            .definitions
            .iter()
            .find(|d| d.qualified == "Worker::run")
            .unwrap();
        assert_eq!(run.signature, "fn run(&self, limit: u32) -> usize");
    }
}
