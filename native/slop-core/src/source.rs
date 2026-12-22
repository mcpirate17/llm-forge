//! One immutable source bound to both native ASTs. Multiple checks share parsing.
use crate::engine;
use ruff_python_ast::ModModule;
use tree_sitter::Tree;

pub const MAX_SOURCE_BYTES: usize = 1024 * 1024;
pub const MAX_NODES: usize = 65536;
pub const MAX_DEPTH: usize = 128;

pub struct PythonSource<'a> {
    source: &'a str,
    tree: Tree,
    module: ModModule,
}

/// Checked before any parser sees the text.
pub(crate) fn check_bounds(source: &str) -> Result<(), String> {
    if source.len() > MAX_SOURCE_BYTES || source.contains('\0') {
        return Err("source exceeds size/NUL bound".into());
    }
    Ok(())
}

pub(crate) fn validate_tree(tree: &Tree) -> Result<(), String> {
    if tree.root_node().has_error() {
        return Err("source grammar reported a syntax error".into());
    }
    let mut nodes = engine::descendants(tree.root_node());
    let mut count = 0;
    while nodes.next().is_some() {
        count += 1;
        if count > MAX_NODES || nodes.depth() > MAX_DEPTH {
            return Err("AST exceeds node/depth bound".into());
        }
    }
    Ok(())
}

impl<'a> PythonSource<'a> {
    pub fn new(source: &'a str) -> Result<Self, String> {
        check_bounds(source)?;
        let tree = engine::parse(source).ok_or("cannot initialize native Python parser")?;
        validate_tree(&tree)?;
        let module = ruff_python_parser::parse_module(source)
            .map_err(|e| format!("invalid Python: {e}"))?
            .into_syntax();
        Ok(Self {
            source,
            tree,
            module,
        })
    }

    pub fn text(&self) -> &str {
        self.source
    }
    pub(crate) fn tree(&self) -> &Tree {
        &self.tree
    }
    pub(crate) fn module(&self) -> &ModModule {
        &self.module
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{detector_scan, hot_loop_scan, style_scan, test_value_scan, verbosity_scan};

    #[test]
    fn shared_ast_preserves_independent_scanner_findings() {
        let source = "def test_array(x: Tensor):\n    try:\n        for i in range(len(x)):\n            print(x[i].item())\n        assert True\n    except Exception:\n        pass\n";
        let parsed = PythonSource::new(source).unwrap();
        for path in ["models/a.py", "tests/test_array.py"] {
            assert_eq!(
                detector_scan::scan_source(path, source).unwrap(),
                detector_scan::scan_parsed(path, &parsed)
            );
            assert_eq!(
                style_scan::scan_source(path, source).unwrap(),
                style_scan::scan_parsed(path, &parsed)
            );
            assert_eq!(
                hot_loop_scan::scan_source(path, source).unwrap(),
                hot_loop_scan::scan_parsed(path, &parsed)
            );
            assert_eq!(
                test_value_scan::scan_source(path, source).unwrap(),
                test_value_scan::scan_parsed(path, &parsed)
            );
            assert_eq!(
                verbosity_scan::scan_source(path, source).unwrap(),
                verbosity_scan::scan_parsed(path, &parsed)
            );
        }
        assert!(!detector_scan::scan_parsed("a.py", &parsed).is_empty());
        assert!(!test_value_scan::scan_parsed("tests/test_array.py", &parsed).is_empty());
    }

    #[test]
    fn source_validation_rejects_invalid_targets_depth_and_size() {
        assert!(PythonSource::new("1.0 = x\n").is_err());
        assert!(PythonSource::new("def f(:").is_err());
        assert!(PythonSource::new(&"#".repeat(MAX_SOURCE_BYTES + 1)).is_err());
        assert!(PythonSource::new(&"#".repeat(MAX_SOURCE_BYTES)).is_ok());
        assert!(PythonSource::new("# \0").is_err());
        let deep = format!(
            "x={}1{}",
            "(".repeat(MAX_DEPTH + 1),
            ")".repeat(MAX_DEPTH + 1)
        );
        assert!(PythonSource::new(&deep).is_err());
    }

    #[test]
    fn a_tree_may_reach_the_node_and_depth_limits_but_not_pass_them() {
        let size = |source: &str| {
            let tree = engine::parse(source).unwrap();
            let mut nodes = engine::descendants(tree.root_node());
            let (mut count, mut depth) = (0, 0);
            while nodes.next().is_some() {
                count += 1;
                depth = depth.max(nodes.depth());
            }
            (count, depth, validate_tree(&tree).is_ok())
        };
        // Each comment is one node under the root.
        let comments = |n: usize| "#\n".repeat(n);
        assert_eq!(size(&comments(MAX_NODES - 1)), (MAX_NODES, 1, true));
        assert_eq!(size(&comments(MAX_NODES)), (MAX_NODES + 1, 1, false));
        // Each pair of parentheses is one level.
        let nested = |n: usize| format!("{}1{}\n", "(".repeat(n), ")".repeat(n));
        let base = size(&nested(1)).1 - 1;
        let (_, depth, accepted) = size(&nested(MAX_DEPTH - base));
        assert_eq!((depth, accepted), (MAX_DEPTH, true));
        let (_, depth, accepted) = size(&nested(MAX_DEPTH - base + 1));
        assert_eq!((depth, accepted), (MAX_DEPTH + 1, false));
    }
}
