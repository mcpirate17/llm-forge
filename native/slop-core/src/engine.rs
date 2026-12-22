//! Parse Python once, walk it once, emit byte-span edits.
//!
//! An ablation is a set of edits rather than a single span because the signature
//! rules must rewrite every use of a parameter along with the parameter itself;
//! a one-span representation cannot express that and the Python version could not
//! carry those rules at all.

use std::cell::Cell;
use tree_sitter::{Node, Parser, TreeCursor};

#[derive(Clone, Debug, serde::Serialize)]
pub struct Edit {
    pub start: usize,
    pub end: usize,
    pub replacement: String,
}

#[derive(Clone, Debug, serde::Serialize)]
pub struct Ablation {
    pub rule: String,
    pub qualname: String,
    pub line: usize,
    pub description: String,
    pub edits: Vec<Edit>,
}

#[derive(Clone, Debug)]
pub struct Param {
    pub name: String,
    pub default: Option<String>,
}

#[derive(Clone, Debug)]
pub struct FuncInfo {
    pub params: Vec<Param>,
}

/// Everything a rule needs that is not the node itself.
pub struct Ctx<'a> {
    pub src: &'a [u8],
    /// Module-level `def`s, so the call rules can refuse to fire on builtins.
    /// Dropping an argument to `isinstance` says nothing; dropping one to a
    /// local function with a default for it is a real question.
    pub funcs: std::collections::HashMap<String, FuncInfo>,
    /// Lines carrying a `# noqa` suppression, for the import rule.
    pub silenced: std::collections::HashSet<usize>,
    proposal_bytes: Cell<usize>,
    exhausted: Cell<bool>,
}

impl<'a> Ctx<'a> {
    pub(crate) fn fail_budget(&self) {
        self.exhausted.set(true);
    }

    pub(crate) fn admit(&self, count: usize, bytes: usize) -> bool {
        let next = self.proposal_bytes.get().saturating_add(bytes);
        if count >= 4096 || next > 8 * 1024 * 1024 {
            self.fail_budget();
            return false;
        }
        self.proposal_bytes.set(next);
        true
    }

    pub fn text(&self, n: Node) -> String {
        String::from_utf8_lossy(&self.src[n.byte_range()]).into_owned()
    }
    pub fn line(&self, n: Node) -> usize {
        n.start_position().row + 1
    }
    pub fn col(&self, n: Node) -> usize {
        n.start_position().column
    }
}

pub fn parse(source: &str) -> Option<tree_sitter::Tree> {
    let mut p = Parser::new();
    p.set_language(&tree_sitter_python::LANGUAGE.into()).ok()?;
    p.parse(source, None)
}

/// Named children only — tree-sitter emits punctuation as anonymous nodes and no
/// rule wants to see a comma as a candidate.
pub fn named(n: Node) -> Vec<Node> {
    let mut c = n.walk();
    n.named_children(&mut c).collect()
}

/// `root` and every named node under it, parents before children, in source order.
///
/// One cursor serves the whole walk. Calling [`named`] at each node instead costs
/// a cursor and a `Vec` per node, which dominated the scanners.
pub(crate) struct Descendants<'t> {
    cursor: TreeCursor<'t>,
    depth: usize,
    started: bool,
    descend: bool,
}

pub(crate) fn descendants(root: Node) -> Descendants {
    Descendants {
        cursor: root.walk(),
        depth: 0,
        started: false,
        descend: true,
    }
}

impl Descendants<'_> {
    /// Leave out everything under the node `next` just returned.
    pub(crate) fn skip_children(&mut self) {
        self.descend = false;
    }

    /// Depth of the node `next` just returned; the root is 0.
    pub(crate) fn depth(&self) -> usize {
        self.depth
    }

    fn advance(&mut self) -> bool {
        if std::mem::replace(&mut self.descend, true) && self.cursor.goto_first_child() {
            self.depth += 1;
            return true;
        }
        while !self.cursor.goto_next_sibling() {
            if !self.cursor.goto_parent() {
                return false;
            }
            self.depth -= 1;
        }
        true
    }
}

impl<'t> Iterator for Descendants<'t> {
    type Item = Node<'t>;

    fn next(&mut self) -> Option<Node<'t>> {
        if !std::mem::replace(&mut self.started, true) {
            return Some(self.cursor.node());
        }
        while self.advance() {
            let node = self.cursor.node();
            if node.is_named() {
                return Some(node);
            }
            self.descend = false;
        }
        None
    }
}

fn param_of(ctx: &Ctx, n: Node) -> Option<Param> {
    match n.kind() {
        "identifier" => Some(Param {
            name: ctx.text(n),
            default: None,
        }),
        "default_parameter" | "typed_default_parameter" => {
            let name = n.child_by_field_name("name")?;
            let val = n.child_by_field_name("value")?;
            Some(Param {
                name: ctx.text(name),
                default: Some(ctx.text(val)),
            })
        }
        "typed_parameter" => {
            let inner = named(n).into_iter().next()?;
            Some(Param {
                name: ctx.text(inner),
                default: None,
            })
        }
        _ => None,
    }
}

pub fn params_of(ctx: &Ctx, func: Node) -> Vec<Param> {
    func.child_by_field_name("parameters")
        .map(|ps| named(ps).iter().filter_map(|c| param_of(ctx, *c)).collect())
        .unwrap_or_default()
}

/// Index every `def` in the module, at any nesting depth, by bare name.
fn index_funcs(src: &[u8], root: Node) -> std::collections::HashMap<String, FuncInfo> {
    let probe = Ctx {
        src,
        funcs: Default::default(),
        silenced: Default::default(),
        proposal_bytes: Cell::new(0),
        exhausted: Cell::new(false),
    };
    let mut out = std::collections::HashMap::new();
    let mut stack = vec![root];
    while let Some(n) = stack.pop() {
        if n.kind() == "function_definition" {
            if let Some(name) = n.child_by_field_name("name") {
                out.insert(
                    probe.text(name),
                    FuncInfo {
                        params: params_of(&probe, n),
                    },
                );
            }
        }
        stack.extend(named(n));
    }
    out
}

fn silenced_lines(source: &str) -> std::collections::HashSet<usize> {
    source
        .lines()
        .enumerate()
        .filter(|(_, l)| l.contains("# noqa"))
        .map(|(i, _)| i + 1)
        .collect()
}

pub type Rule = fn(&Ctx, Node, &str, &mut Vec<Ablation>);

pub use crate::ablation::{apply, collect};

pub(crate) fn collect_tree(
    source: &str,
    tree: &tree_sitter::Tree,
    rules: &[(&str, Rule)],
) -> Result<Vec<Ablation>, String> {
    let root = tree.root_node();
    let src = source.as_bytes();
    let ctx = Ctx {
        src,
        funcs: index_funcs(src, root),
        silenced: silenced_lines(source),
        proposal_bytes: Cell::new(0),
        exhausted: Cell::new(false),
    };
    let mut out = Vec::new();
    walk(&ctx, root, &mut Vec::new(), rules, &mut out);
    if ctx.exhausted.get() {
        return Err("ablation proposal budget exceeded".into());
    }
    out.sort_by_key(|a| (a.line, a.rule.clone()));
    Ok(out)
}

fn walk(
    ctx: &Ctx,
    n: Node,
    scope: &mut Vec<String>,
    rules: &[(&str, Rule)],
    out: &mut Vec<Ablation>,
) {
    if ctx.exhausted.get() {
        return;
    }
    let pushed = match n.kind() {
        "function_definition" | "class_definition" => n
            .child_by_field_name("name")
            .map(|name| {
                scope.push(ctx.text(name));
                true
            })
            .unwrap_or(false),
        _ => false,
    };
    let qual = scope.join(".");
    for (_, rule) in rules {
        rule(ctx, n, &qual, out);
        if ctx.exhausted.get() {
            break;
        }
    }
    for child in named(n) {
        walk(ctx, child, scope, rules, out);
    }
    if pushed {
        scope.pop();
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) fn context(src: &str) -> Ctx<'_> {
        Ctx {
            src: src.as_bytes(),
            funcs: Default::default(),
            silenced: Default::default(),
            proposal_bytes: Cell::new(0),
            exhausted: Cell::new(false),
        }
    }

    #[test]
    fn the_proposal_budget_can_be_filled_but_not_passed() {
        let ctx = context("");
        assert!(ctx.admit(4095, 8 * 1024 * 1024));
        assert!(!ctx.exhausted.get());
        assert!(!ctx.admit(0, 1));
        assert!(ctx.exhausted.get());
        assert!(!context("").admit(4096, 0));
    }

    #[test]
    fn parameters_are_read_with_or_without_types_and_defaults() {
        let src = "\n\ndef f(a, b: int, c=1, d: int = 2):\n    pass\n";
        let tree = parse(src).unwrap();
        let ctx = context(src);
        let function = tree.root_node().named_child(0).unwrap();
        assert_eq!(ctx.line(function), 3);
        let found: Vec<_> = params_of(&ctx, function)
            .into_iter()
            .map(|param| (param.name, param.default))
            .collect();
        let expected = [("a", None), ("b", None), ("c", Some("1")), ("d", Some("2"))]
            .map(|(name, default)| (name.to_owned(), default.map(str::to_owned)));
        assert_eq!(found, expected);
    }

    #[test]
    fn suppressed_lines_are_numbered_from_one() {
        let lines = silenced_lines("import a  # noqa\nimport b\nimport c  # noqa: F401\n");
        assert_eq!(lines, [1, 3].into());
    }
}
