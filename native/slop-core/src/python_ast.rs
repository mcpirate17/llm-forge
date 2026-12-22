//! Small traversal helpers over CPython's canonical AST objects.

use pyo3::exceptions::{PyRecursionError, PyRuntimeError, PySyntaxError};
use pyo3::prelude::*;
use pyo3::types::{PyList, PyString};
use std::fs;
use std::path::PathBuf;

pub(crate) struct PythonFile {
    pub path: PathBuf,
    pub relative: String,
    pub source: String,
}

/// Read files as Python would: without a leading byte-order mark, and with every
/// line ending as `\n`. Returns the files and how many could not be read.
pub(crate) fn load_files(
    paths: Vec<String>,
    repo: String,
) -> Result<(Vec<PythonFile>, usize), String> {
    let repo = PathBuf::from(repo);
    let mut loaded = Vec::with_capacity(paths.len());
    let mut unreadable = 0;
    for path in paths.into_iter().map(PathBuf::from) {
        let relative = path
            .strip_prefix(&repo)
            .map_err(|_| {
                format!(
                    "path {} is outside repository {}",
                    path.display(),
                    repo.display()
                )
            })?
            .to_string_lossy()
            .replace('\\', "/");
        let Ok(bytes) = fs::read(&path) else {
            unreadable += 1;
            continue;
        };
        let text = String::from_utf8_lossy(&bytes);
        let source = text
            .strip_prefix('\u{feff}')
            .unwrap_or(&text)
            .replace("\r\n", "\n")
            .replace('\r', "\n");
        loaded.push(PythonFile {
            path,
            relative,
            source,
        });
    }
    Ok((loaded, unreadable))
}

/// Parse with CPython's `ast`. `None` means this file cannot be parsed, which must
/// never stop the scan of the others.
pub(crate) fn parse_file<'py>(
    ast: &Bound<'py, PyModule>,
    file: &PythonFile,
) -> PyResult<Option<Bound<'py, PyAny>>> {
    let py = ast.py();
    match ast.call_method1("parse", (&file.source, file.path.to_string_lossy())) {
        Ok(tree) => Ok(Some(tree)),
        Err(error)
            if error.is_instance_of::<PySyntaxError>(py)
                || error.is_instance_of::<PyRecursionError>(py) =>
        {
            Ok(None)
        }
        Err(error) => Err(error),
    }
}

/// `None` when the code is nested too deeply to analyse: like a syntax error, that
/// costs this one file and not the scan. Any other failure is reported.
pub(crate) fn unless_too_deep<T>(
    py: Python<'_>,
    result: PyResult<T>,
    stage: &str,
    relative: &str,
) -> PyResult<Option<T>> {
    match result {
        Ok(value) => Ok(Some(value)),
        Err(error) if error.is_instance_of::<PyRecursionError>(py) => Ok(None),
        Err(error) => Err(PyRuntimeError::new_err(format!(
            "native {stage} extraction failed for {relative}: {error}"
        ))),
    }
}

pub(crate) fn is_docstring(node: &Bound<'_, PyAny>) -> PyResult<bool> {
    if type_name(node)? != "Expr" {
        return Ok(false);
    }
    let value = node.getattr("value")?;
    Ok(type_name(&value)? == "Constant" && value.getattr("value")?.is_instance_of::<PyString>())
}

pub(crate) fn type_name(value: &Bound<'_, PyAny>) -> PyResult<String> {
    Ok(value.get_type().name()?.to_string())
}

pub(crate) fn is_ast(value: &Bound<'_, PyAny>) -> PyResult<bool> {
    value.hasattr("_fields")
}

pub(crate) fn ast_fields<'py>(
    node: &Bound<'py, PyAny>,
) -> PyResult<Vec<(String, Bound<'py, PyAny>)>> {
    let mut output = Vec::new();
    for field in node.getattr("_fields")?.try_iter()? {
        let field: String = field?.extract()?;
        output.push((field.clone(), node.getattr(field.as_str())?));
    }
    Ok(output)
}

pub(crate) fn ast_children<'py>(node: &Bound<'py, PyAny>) -> PyResult<Vec<Bound<'py, PyAny>>> {
    let mut output = Vec::new();
    for (_, value) in ast_fields(node)? {
        if is_ast(&value)? {
            output.push(value);
        } else if let Ok(items) = value.cast::<PyList>() {
            for item in items.iter() {
                if is_ast(&item)? {
                    output.push(item);
                }
            }
        }
    }
    Ok(output)
}

/// The extraction passes recurse once per level. Python gives up at about a thousand
/// levels; stopping well before that keeps a small thread stack from overflowing,
/// which would end the whole process.
const MAX_DEPTH: usize = 500;

pub(crate) fn check_depth(depth: usize) -> PyResult<()> {
    if depth > MAX_DEPTH {
        return Err(PyRecursionError::new_err(
            "syntax tree is nested too deeply",
        ));
    }
    Ok(())
}

pub(crate) fn descendants<'py>(root: &Bound<'py, PyAny>) -> PyResult<Vec<Bound<'py, PyAny>>> {
    let mut output = Vec::new();
    let mut stack = vec![(root.clone(), 0)];
    while let Some((node, depth)) = stack.pop() {
        check_depth(depth)?;
        let children = ast_children(&node)?;
        output.push(node);
        stack.extend(children.into_iter().rev().map(|child| (child, depth + 1)));
    }
    Ok(output)
}

pub(crate) fn list_items<'py>(value: &Bound<'py, PyAny>) -> PyResult<Vec<Bound<'py, PyAny>>> {
    Ok(value.cast::<PyList>()?.iter().collect())
}

pub(crate) fn string_attr(node: &Bound<'_, PyAny>, name: &str) -> PyResult<String> {
    node.getattr(name)?.extract()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_depth_limit_is_inclusive() {
        assert!(check_depth(MAX_DEPTH).is_ok());
        assert!(check_depth(MAX_DEPTH + 1).is_err());
    }

    #[test]
    fn only_unparsable_or_too_deep_files_are_skipped() {
        Python::initialize();
        Python::attach(|py| {
            let file = PythonFile {
                path: "a.py".into(),
                relative: "a.py".into(),
                source: String::new(),
            };
            let parse_raising = |error: &str| {
                let code = format!("def parse(source, path):\n    raise {error}('no')\n");
                let code = std::ffi::CString::new(code).unwrap();
                let module = PyModule::from_code(py, &code, c"fake.py", c"fake").unwrap();
                parse_file(&module, &file)
            };
            assert!(parse_raising("SyntaxError").unwrap().is_none());
            assert!(parse_raising("RecursionError").unwrap().is_none());
            assert!(parse_raising("MemoryError").is_err());

            let deep = PyRecursionError::new_err("deep");
            assert_eq!(
                unless_too_deep::<()>(py, Err(deep), "x", "a.py").unwrap(),
                None
            );
            let other = PyRuntimeError::new_err("broken");
            let error = unless_too_deep::<()>(py, Err(other), "x", "a.py").unwrap_err();
            assert_eq!(
                error.to_string(),
                "RuntimeError: native x extraction failed for a.py: RuntimeError: broken"
            );
        });
    }
}
