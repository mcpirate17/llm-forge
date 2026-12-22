//! Deterministic repository scanning and logical-line accounting for audit snapshots.
//!
//! Policy stays in Python. This module owns the filesystem-heavy portion: one recursive
//! walk, exact suffix and relative-component filtering, logical LOC counts, stable test
//! classification, and the content-independent snapshot digest.

use std::collections::{BTreeSet, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

#[cfg(feature = "python")]
use pyo3::exceptions::PyValueError;
#[cfg(feature = "python")]
use pyo3::prelude::*;

fn is_line_break(ch: char) -> bool {
    matches!(
        ch,
        '\n' | '\r'
            | '\u{000b}'
            | '\u{000c}'
            | '\u{001c}'
            | '\u{001d}'
            | '\u{001e}'
            | '\u{0085}'
            | '\u{2028}'
            | '\u{2029}'
    )
}

/// Lines that are neither blank nor a whole-line comment. `\r\n` needs no special
/// case: the empty piece between the two breaks is blank.
fn logical_loc(bytes: &[u8], comment_prefixes: &[String]) -> usize {
    String::from_utf8_lossy(bytes)
        .split(is_line_break)
        .map(str::trim)
        .filter(|line| {
            !line.is_empty()
                && !comment_prefixes
                    .iter()
                    .any(|prefix| line.starts_with(prefix))
        })
        .count()
}

fn has_code_suffix(path: &Path, suffixes: &HashSet<String>) -> bool {
    path.extension()
        .and_then(|suffix| suffix.to_str())
        .is_some_and(|suffix| suffixes.contains(&format!(".{}", suffix.to_ascii_lowercase())))
}

/// Skipped names are matched below `root`, never on `root` itself.
fn collect_files(
    root: &Path,
    suffixes: &HashSet<String>,
    skip_parts: &HashSet<String>,
    files: &mut BTreeSet<PathBuf>,
) {
    let Ok(entries) = fs::read_dir(root) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        if name.to_str().is_some_and(|name| skip_parts.contains(name)) {
            continue;
        }
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        let path = entry.path();
        if file_type.is_dir() {
            collect_files(&path, suffixes, skip_parts, files);
        } else if has_code_suffix(&path, suffixes)
            && (file_type.is_file() || (file_type.is_symlink() && path.is_file()))
        {
            files.insert(path);
        }
    }
}

pub fn scan(
    repo: &Path,
    targets: &[String],
    suffixes: &[String],
    skip_parts: &[String],
    comment_prefixes: &[String],
) -> Result<Vec<(String, usize)>, String> {
    let suffixes: HashSet<String> = suffixes
        .iter()
        .map(|suffix| suffix.to_ascii_lowercase())
        .collect();
    let skip_parts: HashSet<String> = skip_parts.iter().cloned().collect();
    let roots: Vec<PathBuf> = if targets.is_empty() {
        vec![repo.to_path_buf()]
    } else {
        targets.iter().map(|target| repo.join(target)).collect()
    };
    let mut files = BTreeSet::new();
    for root in roots {
        collect_files(&root, &suffixes, &skip_parts, &mut files);
    }

    let mut records = Vec::with_capacity(files.len());
    for path in files {
        let relative = path.strip_prefix(repo).map_err(|_| {
            format!(
                "audit snapshot path {:?} is outside repository {:?}",
                path.display(),
                repo.display()
            )
        })?;
        let loc = fs::read(&path).map_or(0, |bytes| logical_loc(&bytes, comment_prefixes));
        let relative_text = relative
            .to_str()
            .ok_or_else(|| format!("audit snapshot path {:?} is not UTF-8", path.display()))?
            .replace('\\', "/");
        records.push((relative_text, loc));
    }
    Ok(records)
}

/// Scan code files under `targets`, returning sorted repository-relative path/LOC pairs.
#[cfg(feature = "python")]
#[pyfunction]
#[pyo3(signature = (repo, targets, suffixes, skip_parts, comment_prefixes))]
pub fn audit_repository_scan(
    py: Python<'_>,
    repo: &str,
    targets: Vec<String>,
    suffixes: Vec<String>,
    skip_parts: Vec<String>,
    comment_prefixes: Vec<String>,
) -> PyResult<Vec<(String, usize)>> {
    let repo = PathBuf::from(repo);
    py.detach(move || scan(&repo, &targets, &suffixes, &skip_parts, &comment_prefixes))
        .map_err(PyValueError::new_err)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strings(values: &[&str]) -> Vec<String> {
        values.iter().map(|value| (*value).to_owned()).collect()
    }

    /// A throwaway repository, removed again when the test ends.
    struct Repo(PathBuf);

    impl Repo {
        fn new(name: &str, files: &[(&str, &str)]) -> Self {
            let root =
                std::env::temp_dir().join(format!("forge-repo-scan-{}-{name}", std::process::id()));
            for (file, text) in files {
                let path = root.join(file);
                fs::create_dir_all(path.parent().unwrap()).unwrap();
                fs::write(path, text).unwrap();
            }
            Self(root)
        }

        fn scan(&self, targets: &[&str], skip: &[&str]) -> Vec<(String, usize)> {
            scan(
                &self.0,
                &strings(targets),
                &strings(&[".py", ".RS"]),
                &strings(skip),
                &strings(&["#"]),
            )
            .unwrap()
        }
    }

    impl Drop for Repo {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn found(rows: &[(&str, usize)]) -> Vec<(String, usize)> {
        rows.iter().map(|(p, n)| ((*p).to_owned(), *n)).collect()
    }

    #[test]
    fn counts_lines_that_are_neither_blank_nor_comments() {
        let prefixes = strings(&["#", "//"]);
        let count = |text: &str| logical_loc(text.as_bytes(), &prefixes);
        assert_eq!(count(""), 0);
        assert_eq!(count("\n  \n\t\n"), 0);
        assert_eq!(count("# a\n  // b\n#c"), 0);
        assert_eq!(count("a = 1  # trailing\nb\n\nc"), 3);
        assert_eq!(count("a\nb\n"), 2);
        // A line ending is one break however it is spelled.
        assert_eq!(count("a\r\nb\rc\r\n\r\nd"), 4);
        assert_eq!(count("a\r# b\r\nc"), 2);
        // The same breaks Python's splitlines() uses, one line each side.
        for ch in "\u{b}\u{c}\u{1c}\u{1d}\u{1e}\u{85}\u{2028}\u{2029}".chars() {
            assert_eq!(count(&format!("é{ch}é{ch}# no")), 2, "{ch:?}");
        }
        assert_eq!(logical_loc(b"ok\n\xff\xfe\n", &prefixes), 2);
    }

    #[test]
    fn walks_nested_folders_and_filters_by_suffix_and_folder_name() {
        let repo = Repo::new(
            "walk",
            &[
                ("b.py", "x\ny\n"),
                ("a/deep/c.PY", "x\n"),
                ("a/d.rs", "\n"),
                ("a/readme.md", "x\n"),
                ("a/py", "x\n"),
                ("vendor/e.py", "x\n"),
                ("a/vendor/f.py", "x\n"),
                ("a/vendored/g.py", "x\n"),
            ],
        );
        assert_eq!(
            repo.scan(&[], &["vendor"]),
            found(&[
                ("a/d.rs", 0),
                ("a/deep/c.PY", 1),
                ("a/vendored/g.py", 1),
                ("b.py", 2)
            ])
        );
        // Skips are matched below the target, never on the target itself.
        assert_eq!(
            repo.scan(&["vendor"], &["vendor"]),
            found(&[("vendor/e.py", 1)])
        );
        // Overlapping targets report a file once; missing ones are ignored.
        assert_eq!(
            repo.scan(&["a/deep", "a", "./a", "gone"], &["vendor", "vendored"]),
            found(&[("a/d.rs", 0), ("a/deep/c.PY", 1)])
        );
    }

    #[test]
    fn a_target_outside_the_repository_is_an_error() {
        let repo = Repo::new("inside", &[("a.py", "x")]);
        let other = Repo::new("outside", &[("b.py", "x")]);
        let target = other.0.to_str().unwrap();
        let error = scan(&repo.0, &strings(&[target]), &strings(&[".py"]), &[], &[]).unwrap_err();
        assert!(error.contains("is outside repository"), "{error}");
    }

    #[cfg(unix)]
    #[test]
    fn follows_links_to_files_but_not_to_folders_or_nowhere() {
        use std::os::unix::fs::symlink;
        let repo = Repo::new("links", &[("real/a.py", "x\n")]);
        symlink(repo.0.join("real/a.py"), repo.0.join("link.py")).unwrap();
        symlink(repo.0.join("real"), repo.0.join("folder.py")).unwrap();
        symlink(repo.0.join("gone"), repo.0.join("broken.py")).unwrap();
        assert_eq!(
            repo.scan(&[], &[]),
            found(&[("link.py", 1), ("real/a.py", 1)])
        );
    }

    #[cfg(feature = "python")]
    #[test]
    fn python_gets_each_file_with_its_line_count() {
        let files = [
            ("a.py", "x = 1\n\n# note\ny = 2\n"),
            ("skip/b.py", "x = 1\n"),
        ];
        crate::consolidation::tests::Repo::new("scan", &files).check(
            cr##"
assert audit_repository_scan(repo, ["."], [".py"], ["skip"], ["#"]) == [("a.py", 2)]
"##,
        );
    }
}
