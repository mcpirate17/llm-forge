//! The index's contract: it answers the same questions the scans did, plus the one
//! they got wrong.

use crate::index::{build, dotted_for, walk_tests};
use std::path::{Path, PathBuf};

/// A throwaway tree. Tests that index a repository need real files on disk, because
/// walking and reading them is half of what is under test.
pub(crate) struct Tree(PathBuf);

impl Tree {
    pub(crate) fn new(tag: &str) -> Tree {
        let mut p = std::env::temp_dir();
        p.push(format!(
            "slop-core-index-{tag}-{}-{:?}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&p).unwrap();
        Tree(p)
    }

    pub(crate) fn write(&self, rel: &str, body: &str) {
        let path = self.0.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, body).unwrap();
    }

    pub(crate) fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Tree {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The tree the Python side of this package indexes: `<repo>/src`, home of the
/// `conductor` namespace package.
fn repo_root() -> PathBuf {
    // native/slop-core -> repository root -> src. Checked by name, not depth: when
    // the crate moved (twice now: research/runtime/native/rust -> tooling/native ->
    // native), a depth-only walk landed in /tmp and indexed 85k test files from
    // every worktree there while still clearing the "> 200 files" guard.
    let mut p = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    for _ in 0..2 {
        p = p.parent().unwrap().to_path_buf();
    }
    let p = p.join("src");
    assert!(
        p.join("conductor/equivalence_gate.py").is_file(),
        "resolved root {} is not the repository",
        p.display()
    );
    p
}

#[test]
fn from_package_import_module_binds_the_module() {
    // The defect this index exists to fix. `from conductor import equivalence_gate` is the
    // dominant idiom in this repository and the old matcher, which compared only the
    // `module` field of an ImportFrom against the full dotted path, never saw it.
    let t = Tree::new("frompkg");
    t.write(
        "conductor/test_gate.py",
        "from conductor import equivalence_gate\n",
    );
    let idx = build(t.path());
    assert_eq!(
        idx.drivers_for("conductor/equivalence_gate.py"),
        vec!["conductor/test_gate.py"]
    );
}

#[test]
fn the_three_import_forms_all_resolve() {
    let t = Tree::new("forms");
    t.write("pkg/test_a.py", "import pkg.target\n");
    t.write("pkg/test_b.py", "from pkg.target import thing\n");
    t.write("pkg/test_c.py", "from pkg import target\n");
    t.write("pkg/test_d.py", "import pkg.target as tgt\n");
    t.write("pkg/test_e.py", "from pkg import target as tgt\n");
    let idx = build(t.path());
    assert_eq!(
        idx.drivers_for("pkg/target.py"),
        vec![
            "pkg/test_a.py",
            "pkg/test_b.py",
            "pkg/test_c.py",
            "pkg/test_d.py",
            "pkg/test_e.py"
        ]
    );
}

#[test]
fn relative_imports_resolve_against_the_test_s_own_package() {
    let t = Tree::new("relative");
    t.write("pkg/test_here.py", "from . import target\n");
    t.write("pkg/sub/test_up.py", "from .. import target\n");
    t.write("pkg/sub/test_down.py", "from ..target import thing\n");
    let idx = build(t.path());
    assert_eq!(
        idx.drivers_for("pkg/target.py"),
        vec![
            "pkg/sub/test_down.py",
            "pkg/sub/test_up.py",
            "pkg/test_here.py"
        ]
    );
}

#[test]
fn a_relative_import_climbing_past_the_root_is_dropped_not_wrapped() {
    // `from ... import x` two levels above a top-level package has no answer. It must
    // not wrap around into some other package's namespace.
    let t = Tree::new("climb");
    t.write("pkg/test_x.py", "from ... import target\n");
    let idx = build(t.path());
    assert!(idx.drivers_for("target.py").is_empty());
    assert!(idx.drivers_for("pkg/target.py").is_empty());
}

#[test]
fn a_package_is_named_by_its_directory_not_its_init() {
    assert_eq!(dotted_for("conductor/__init__.py"), "conductor");
    assert_eq!(
        dotted_for("conductor/equivalence_gate.py"),
        "conductor.equivalence_gate"
    );
    let t = Tree::new("init");
    t.write("pkg/test_a.py", "from pkg import thing\n");
    let idx = build(t.path());
    assert_eq!(idx.drivers_for("pkg/__init__.py"), vec!["pkg/test_a.py"]);
}

#[test]
fn named_by_matches_whole_words_only() {
    // `git grep -w -F`. A substring hit would silently reclassify a genuine coverage
    // hole as a driver-selection miss, which is the opposite of what the split is for.
    let t = Tree::new("words");
    t.write("test_a.py", "value = compute_thing()\n");
    t.write("test_b.py", "value = compute_thing_extra()\n");
    let idx = build(t.path());
    assert_eq!(idx.named_by("compute_thing"), vec!["test_a.py"]);
    assert_eq!(idx.named_by("compute_thing_extra"), vec!["test_b.py"]);
}

#[test]
fn named_by_sees_strings_and_comments_as_git_grep_does() {
    // A name reached only through getattr is exactly the indirect reference the
    // question is asking about, so a parse-based index would be wrong here.
    let t = Tree::new("strings");
    t.write("test_a.py", "fn = getattr(mod, \"hidden_helper\")\n");
    t.write("test_b.py", "# hidden_helper is covered by the sweep\n");
    let idx = build(t.path());
    assert_eq!(
        idx.named_by("hidden_helper"),
        vec!["test_a.py", "test_b.py"]
    );
}

#[test]
fn conditional_and_nested_imports_are_indexed() {
    // Optional native paths in this repository are loaded inside `try` and inside
    // functions. A test that imports a module only on one branch still drives it.
    let t = Tree::new("nested");
    t.write(
        "test_a.py",
        "def test_native():\n    from pkg import target\n    assert target\n",
    );
    t.write(
        "test_b.py",
        "try:\n    import pkg.target\nexcept ImportError:\n    pass\n",
    );
    let idx = build(t.path());
    assert_eq!(
        idx.drivers_for("pkg/target.py"),
        vec!["test_a.py", "test_b.py"]
    );
}

#[test]
fn only_test_files_are_indexed_and_vendor_trees_are_skipped() {
    let t = Tree::new("skip");
    t.write("test_real.py", "from pkg import target\n");
    t.write("helper.py", "from pkg import target\n");
    t.write(".venv/lib/test_vendored.py", "from pkg import target\n");
    t.write("node_modules/test_dep.py", "from pkg import target\n");
    let idx = build(t.path());
    assert_eq!(idx.drivers_for("pkg/target.py"), vec!["test_real.py"]);
    assert_eq!(idx.file_count(), 1);
}

#[test]
fn an_unparseable_test_still_contributes_its_names() {
    // A syntax error costs its imports, not its whole row: the word index is a byte
    // scan and cannot fail. The old code dropped the file entirely on SyntaxError.
    let t = Tree::new("broken");
    t.write("test_broken.py", "def (((:\n  mentions_a_name\n");
    let idx = build(t.path());
    assert_eq!(idx.named_by("mentions_a_name"), vec!["test_broken.py"]);
}

#[test]
fn the_index_over_this_repository_resolves_it_at_scale() {
    // Guards the resolved root as much as the index: a tool that silently walks the
    // wrong tree reports a clean, meaningless answer.
    let root = repo_root();
    let tests = walk_tests(&root);
    let idx = build(&root);
    assert_eq!(idx.file_count(), tests.len());

    // Keep a known Python driver in a temporary copy of the live input corpus.
    // The repository's own drivers migrate to Rust, so neither a Python-suite
    // count floor nor a particular live Python test path is a stable contract.
    let corpus = Tree::new("repository-scale");
    for relative in &tests {
        corpus.write(
            relative.to_str().unwrap(),
            &std::fs::read_to_string(root.join(relative)).unwrap(),
        );
    }
    let driver = "conductor/test_native_index_reference.py";
    assert!(!root.join(driver).exists());
    corpus.write(driver, "from conductor import equivalence_gate\n");
    let reference = build(corpus.path());
    assert_eq!(reference.file_count(), tests.len() + 1);
    assert!(reference.import_key_count() >= idx.import_key_count());
    // The import form whose bound name the old matcher could not see.
    assert!(
        reference
            .drivers_for("conductor/equivalence_gate.py")
            .contains(&driver.to_owned()),
        "the known Python driver is still unresolved"
    );
}

#[test]
fn an_empty_directory_indexes_to_nothing_rather_than_guessing() {
    // The Python surface refuses a root that is not a directory; a real but empty
    // one is a legitimate answer, and must not be confused with the refusal.
    let t = Tree::new("empty");
    let idx = build(t.path());
    assert_eq!(idx.file_count(), 0);
    assert!(idx.drivers_for("pkg/target.py").is_empty());
    assert!(idx.named_by("anything").is_empty());
}

#[test]
fn a_relative_import_at_the_root_and_a_future_import_resolve() {
    let t = Tree::new("root-relative");
    t.write("test_a.py", "from .pkg import target\n");
    t.write("test_b.py", "from . import target\n");
    t.write("test_c.py", "from __future__ import annotations\n");
    t.write("pkg/test_d.py", "from ..other import target\n");
    let idx = build(t.path());
    assert_eq!(idx.drivers_for("pkg/target.py"), ["test_a.py"]);
    assert_eq!(idx.drivers_for("other/target.py"), ["pkg/test_d.py"]);
    assert_eq!(
        idx.drivers_for_dotted("__future__.annotations"),
        ["test_c.py"]
    );
    for nameless in ["", ".target", "target"] {
        assert!(idx.drivers_for_dotted(nameless).is_empty(), "{nameless}");
    }
    // pkg, pkg.target; other, other.target; __future__, __future__.annotations.
    assert_eq!(idx.import_key_count(), 6);
    // from, pkg, other, import, target, __future__, annotations.
    assert_eq!(idx.name_key_count(), 7);
}
