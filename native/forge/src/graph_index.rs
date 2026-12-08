//! Forge-owned syntax graph index. A complete SQLite snapshot is built beside
//! the destination and atomically replaced only after every source parses.

use anyhow::{ensure, Context, Result};
use conductor_native::graph_index::{extract, Call, Definition, FileFacts};
use conductor_native::syntax::Language;
use rusqlite::{params, Connection};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use walkdir::{DirEntry, WalkDir};

#[path = "graph_index_cache.rs"]
mod cache;
#[path = "graph_index_crates.rs"]
mod crates;
#[path = "graph_index_paths.rs"]
mod paths;

pub const DEFAULT_DB: &str = ".forge/graph.db";
const MAX_TOTAL_SOURCE_BYTES: usize = 128 << 20;
const MAX_FILES: usize = 30_000;
const MAX_DEFINITIONS: usize = 100_000;
const MAX_CALLS: usize = 1_000_000;

struct IndexedFile {
    path: String,
    hash: String,
    language: &'static str,
    facts: FileFacts,
}

#[derive(Serialize)]
pub struct IndexReport {
    schema_version: u8,
    authority: &'static str,
    database: String,
    files: usize,
    definitions: usize,
    resolved_calls: usize,
    unresolved_calls: usize,
    dynamic_calls: usize,
    embeddings: &'static str,
    parsed_files: usize,
    reused_files: usize,
    elapsed_ms: u128,
}

fn is_source(entry: &DirEntry) -> bool {
    Language::from_path(entry.path()).is_some()
}

fn may_enter(entry: &DirEntry) -> bool {
    if entry.depth() == 0 {
        return true;
    }
    let name = entry.file_name().to_string_lossy();
    !name.starts_with('.')
        && !matches!(
            name.as_ref(),
            "target" | "node_modules" | "__pycache__" | ".venv" | "venv" | "build" | "dist"
        )
}

fn scan(host: &Path, cached: &cache::FactCache) -> Result<(Vec<IndexedFile>, usize)> {
    let root = forge::source_file::SourceRoot::open(host)?;
    let mut files = Vec::new();
    let mut total_bytes = 0usize;
    let mut total_definitions = 0usize;
    let mut total_calls = 0usize;
    let mut parsed_files = 0usize;
    for entry in WalkDir::new(host)
        .follow_links(false)
        .sort_by_file_name()
        .into_iter()
        .filter_entry(may_enter)
    {
        let entry = entry.with_context(|| format!("walk source tree: {}", host.display()))?;
        if !entry.file_type().is_file() || !is_source(&entry) {
            continue;
        }
        ensure!(
            files.len() < MAX_FILES,
            "source file limit exceeded ({MAX_FILES})"
        );
        let path = entry.path();
        let relative = path
            .strip_prefix(host)?
            .to_string_lossy()
            .replace('\\', "/");
        ensure!(
            relative.len() <= 400 && !relative.contains('\0'),
            "indexed path exceeds 400 bytes or contains NUL: {relative}"
        );
        let snapshot = root
            .read(Path::new(&relative))
            .with_context(|| format!("read source: {relative}"))?;
        total_bytes += snapshot.content().len();
        ensure!(
            total_bytes <= MAX_TOTAL_SOURCE_BYTES,
            "source byte budget exceeded ({MAX_TOTAL_SOURCE_BYTES}): {relative}"
        );
        let hash = snapshot.sha256().to_owned();
        let source = snapshot.content();
        let language = Language::from_path(path)
            .context("source language disappeared")?
            .name();
        let facts = match cached.get(&relative) {
            Some((previous, facts)) if previous == &hash => facts.clone(),
            _ => {
                parsed_files += 1;
                extract(source, language).with_context(|| format!("parse source: {relative}"))?
            }
        };
        total_definitions += facts.definitions.len();
        total_calls += facts.calls.len();
        ensure!(
            total_definitions <= MAX_DEFINITIONS && total_calls <= MAX_CALLS,
            "syntax fact budget exceeded (definitions {MAX_DEFINITIONS}, calls {MAX_CALLS}): {relative}"
        );
        files.push(IndexedFile {
            path: relative,
            hash,
            language,
            facts,
        });
    }
    Ok((files, parsed_files))
}

type Definitions = BTreeMap<(String, String), String>;

fn symbol_id(path: &str, qualified: &str, count: usize) -> String {
    if count == 0 {
        format!("{path}::{qualified}")
    } else {
        format!("{path}::{qualified}#{count}")
    }
}

fn definitions(files: &[IndexedFile]) -> (Definitions, Vec<(String, Definition, String)>) {
    let mut ids = Definitions::new();
    let mut rows = Vec::new();
    let mut seen = BTreeMap::<(String, String), usize>::new();
    for file in files {
        for definition in &file.facts.definitions {
            let key = (file.path.clone(), definition.qualified.clone());
            let count = seen.entry(key.clone()).or_default();
            let id = symbol_id(&file.path, &definition.qualified, *count);
            *count += 1;
            // Duplicate definitions are inherently ambiguous for static call
            // resolution. Keep both nodes, but remove the ambiguous lookup.
            if *count == 1 {
                ids.insert(key, id.clone());
            } else {
                ids.remove(&key);
            }
            rows.push((file.path.clone(), definition.clone(), id));
        }
    }
    (ids, rows)
}

fn lexical_target(path: &str, call: &Call, ids: &Definitions, separator: &str) -> Option<String> {
    let mut scope = call.caller.as_str();
    let target = if let Some(method) = call.target.strip_prefix(&format!("self{separator}")) {
        scope = scope
            .rsplit_once(separator)
            .map_or("", |(parent, _)| parent);
        method
    } else {
        call.target.as_str()
    };
    loop {
        let qualified = if scope.is_empty() {
            target.to_owned()
        } else {
            format!("{scope}{separator}{target}")
        };
        if let Some(id) = ids.get(&(path.to_owned(), qualified)) {
            return Some(id.clone());
        }
        let Some((parent, _)) = scope.rsplit_once(separator) else {
            break;
        };
        scope = parent;
    }
    ids.get(&(path.to_owned(), target.to_owned())).cloned()
}

type ModuleLookup = BTreeMap<(String, String), Option<String>>;

fn module_lookup(files: &[IndexedFile]) -> ModuleLookup {
    let mut lookup = BTreeMap::new();
    for file in files {
        let mut suffix = file.path.as_str();
        loop {
            let key = (file.language.to_owned(), suffix.to_owned());
            lookup
                .entry(key)
                .and_modify(|slot| *slot = None)
                .or_insert_with(|| Some(file.path.clone()));
            let Some((_, rest)) = suffix.split_once('/') else {
                break;
            };
            suffix = rest;
        }
    }
    // A repository-root-relative path is exact and beats any deeper path it is a suffix of.
    for file in files {
        lookup.insert(
            (file.language.to_owned(), file.path.clone()),
            Some(file.path.clone()),
        );
    }
    lookup
}

fn unique_module(lookup: &ModuleLookup, language: &str, candidates: &[String]) -> Option<String> {
    for candidate in candidates.iter().rev() {
        if let Some(Some(path)) = lookup.get(&(language.to_owned(), candidate.clone())) {
            if path == candidate {
                return Some(path.clone());
            }
        }
    }
    let mut found = None;
    for candidate in candidates {
        match lookup.get(&(language.to_owned(), candidate.clone())) {
            Some(Some(path)) if found.is_none() => found = Some(path.clone()),
            Some(_) => return None,
            None => {}
        }
    }
    found
}

fn python_module_file(lookup: &ModuleLookup, from: &str, module: &str) -> Option<String> {
    let relative_level = module.bytes().take_while(|b| *b == b'.').count();
    let rest = &module[relative_level..];
    let dotted = if relative_level == 0 {
        rest.replace('.', "/")
    } else {
        let parent = Path::new(from).parent()?;
        let mut base = parent.to_path_buf();
        for _ in 1..relative_level {
            base = base.parent()?.to_path_buf();
        }
        base.join(rest.replace('.', "/"))
            .to_string_lossy()
            .replace('\\', "/")
    };
    let candidates = [format!("{dotted}.py"), format!("{dotted}/__init__.py")];
    unique_module(lookup, "python", &candidates)
}

fn imported_python_target(
    file: &IndexedFile,
    call: &Call,
    lookup: &ModuleLookup,
    ids: &Definitions,
) -> Option<String> {
    for import in &file.facts.imports {
        let remaining = if call.target == import.alias {
            ""
        } else if let Some(rest) = call.target.strip_prefix(&format!("{}.", import.alias)) {
            rest
        } else {
            continue;
        };
        let Some(module_file) = python_module_file(lookup, &file.path, &import.module) else {
            continue;
        };
        let qualified = match &import.member {
            Some(member) if remaining.is_empty() => member.clone(),
            Some(member) => format!("{member}.{remaining}"),
            None if !remaining.is_empty() => remaining.to_owned(),
            None => continue,
        };
        if let Some(id) = ids.get(&(module_file, qualified)) {
            return Some(id.clone());
        }
    }
    None
}

fn rust_module_file(lookup: &ModuleLookup, from: &str, module: &str) -> Option<String> {
    if module == "crate" {
        return unique_module(lookup, "rust", &["lib.rs".into(), "main.rs".into()]);
    }
    if let Some(rest) = module.strip_prefix("crate::") {
        let rel = rest.replace("::", "/");
        return unique_module(
            lookup,
            "rust",
            &[format!("{rel}.rs"), format!("{rel}/mod.rs")],
        );
    }
    let parts: Vec<&str> = module.split("::").collect();
    if !matches!(parts.first().copied(), Some("super" | "self")) {
        return None;
    }
    let from_path = Path::new(from);
    let file_name = from_path.file_name().and_then(|s| s.to_str()).unwrap_or("");
    let mut base = if matches!(file_name, "mod.rs" | "lib.rs" | "main.rs") {
        from_path.parent()?.to_path_buf()
    } else {
        from_path.with_extension("")
    };
    let mut idx = 0;
    while idx < parts.len() {
        match parts[idx] {
            "self" => idx += 1,
            "super" => {
                base = base.parent()?.to_path_buf();
                idx += 1;
            }
            _ => break,
        }
    }
    for segment in &parts[idx..] {
        base.push(segment);
    }
    let rel = base.to_string_lossy().replace('\\', "/");
    if rel.is_empty() {
        return unique_module(lookup, "rust", &["lib.rs".into(), "main.rs".into()]);
    }
    unique_module(
        lookup,
        "rust",
        &[format!("{rel}.rs"), format!("{rel}/mod.rs")],
    )
}

fn imported_rust_target(
    file: &IndexedFile,
    call: &Call,
    lookup: &ModuleLookup,
    ids: &Definitions,
) -> Option<String> {
    for import in &file.facts.imports {
        if import.alias == "*" {
            continue;
        }
        let remaining = if call.target == import.alias {
            ""
        } else if let Some(rest) = call.target.strip_prefix(&format!("{}::", import.alias)) {
            rest
        } else {
            continue;
        };
        if let Some(module_file) = rust_module_file(lookup, &file.path, &import.module) {
            let qualified = match &import.member {
                Some(member) if remaining.is_empty() => member.clone(),
                Some(member) => format!("{member}::{remaining}"),
                None if !remaining.is_empty() => remaining.to_owned(),
                None => String::new(),
            };
            if !qualified.is_empty() {
                if let Some(id) = ids.get(&(module_file, qualified)) {
                    return Some(id.clone());
                }
            }
        }
        if !remaining.is_empty() {
            if let Some(member) = &import.member {
                let sub_module = format!("{}::{member}", import.module);
                if let Some(sub_file) = rust_module_file(lookup, &file.path, &sub_module) {
                    if let Some(id) = ids.get(&(sub_file, remaining.to_owned())) {
                        return Some(id.clone());
                    }
                }
            }
        }
    }
    None
}

fn explicit_rust_target(call: &Call, lookup: &ModuleLookup, ids: &Definitions) -> Option<String> {
    let target = call.target.strip_prefix("crate::")?;
    let (module, name) = target.rsplit_once("::")?;
    let module = module.replace("::", "/");
    let candidates = [format!("{module}.rs"), format!("{module}/mod.rs")];
    let path = unique_module(lookup, "rust", &candidates)?;
    ids.get(&(path, name.to_owned())).cloned()
}

fn resolve(
    file: &IndexedFile,
    call: &Call,
    lookup: &ModuleLookup,
    ids: &Definitions,
) -> Option<String> {
    let separator = Language::from_name(file.language).ok()?.scope_separator();
    lexical_target(&file.path, call, ids, separator).or_else(|| {
        if file.language == "python" {
            imported_python_target(file, call, lookup, ids)
        } else if file.language == "rust" {
            explicit_rust_target(call, lookup, ids)
                .or_else(|| imported_rust_target(file, call, lookup, ids))
        } else {
            None
        }
    })
}

fn write_snapshot(
    conn: &mut Connection,
    files: &[IndexedFile],
    crates: &crates::Crates,
) -> Result<(usize, usize)> {
    conn.execute_batch(
        "PRAGMA foreign_keys=ON;
         CREATE TABLE files (
           file_path TEXT PRIMARY KEY, file_hash TEXT NOT NULL, language TEXT NOT NULL, facts_json TEXT NOT NULL, unresolved INTEGER NOT NULL, dynamic INTEGER NOT NULL DEFAULT 0);
         CREATE TABLE nodes (
           qualified_name TEXT PRIMARY KEY, name TEXT NOT NULL, kind TEXT NOT NULL,
           file_path TEXT NOT NULL REFERENCES files(file_path),
           line_start INTEGER NOT NULL, line_end INTEGER NOT NULL,
           signature TEXT, file_hash TEXT NOT NULL, is_test INTEGER NOT NULL);
         CREATE TABLE edges (
           source_qualified TEXT NOT NULL REFERENCES nodes(qualified_name),
           target_qualified TEXT NOT NULL REFERENCES nodes(qualified_name),
           kind TEXT NOT NULL, line INTEGER NOT NULL,
           PRIMARY KEY(source_qualified,target_qualified,kind,line));
         CREATE TABLE index_meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);
         CREATE INDEX nodes_file_path ON nodes(file_path);
         CREATE INDEX edges_source ON edges(source_qualified);
         CREATE INDEX edges_target ON edges(target_qualified);",
    )?;
    let (ids, definitions) = definitions(files);
    let lookup = module_lookup(files);
    let hashes = files
        .iter()
        .map(|file| (file.path.as_str(), file.hash.as_str()))
        .collect::<BTreeMap<_, _>>();
    let tx = conn.transaction()?;
    write_files(&tx, files)?;
    for (path, definition, id) in &definitions {
        let hash = hashes
            .get(path.as_str())
            .context("definition references missing file")?;
        tx.execute(
            "INSERT INTO nodes VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9)",
            params![
                id,
                definition.name,
                definition.kind,
                path,
                definition.line_start as i64,
                definition.line_end as i64,
                definition.signature,
                hash,
                is_test_path(path)
                    || definition.name.starts_with("test_")
                    || definition.kind == "Test"
            ],
        )?;
    }
    let names = repo_names(files);
    let (resolved, unresolved, mut unresolved_files) =
        write_call_edges(&tx, files, &ids, &lookup, &names, crates)?;
    crates.write_edges(&tx, &mut unresolved_files)?;
    for path in &unresolved_files {
        tx.execute("UPDATE files SET unresolved=1 WHERE file_path=?1", [path])?;
    }
    write_metadata(
        &tx,
        files,
        crates,
        (resolved, unresolved),
        &unresolved_files,
    )?;
    tx.commit()?;
    Ok((resolved, unresolved))
}

fn write_files(tx: &rusqlite::Transaction<'_>, files: &[IndexedFile]) -> Result<()> {
    for file in files {
        tx.execute(
            "INSERT INTO files(file_path,file_hash,language,facts_json,unresolved,dynamic) VALUES (?1,?2,?3,?4,0,?5)",
            params![
                file.path,
                file.hash,
                file.language,
                serde_json::to_string(&file.facts)?,
                is_dynamic(file)
            ],
        )?;
        tx.execute(
            "INSERT INTO nodes VALUES (?1,?2,'File',?2,1,1,NULL,?3,?4)",
            params![
                format!("{}::<module>", file.path),
                file.path,
                file.hash,
                is_test_path(&file.path)
            ],
        )?;
    }
    Ok(())
}

fn write_call_edges(
    tx: &rusqlite::Transaction<'_>,
    files: &[IndexedFile],
    ids: &Definitions,
    lookup: &ModuleLookup,
    names: &BTreeSet<String>,
    crates: &crates::Crates,
) -> Result<(usize, usize, BTreeSet<String>)> {
    let mut resolved = 0;
    let mut unresolved = 0;
    let mut distinct = BTreeSet::new();
    let mut unresolved_files = BTreeSet::new();
    for file in files {
        if file.facts.cross_file_incomplete {
            unresolved_files.insert(file.path.clone());
        }
        // A file of a closed crate already reaches every consumer through its root.
        let unlinked_rust = file.language == "rust" && !crates.linked(&file.path);
        for call in &file.facts.calls {
            let source = ids.get(&(file.path.clone(), call.caller.clone()));
            let target = resolve(file, call, lookup, ids);
            if let (Some(source), Some(target)) = (source, target) {
                if distinct.insert((source.clone(), target.clone(), call.line)) {
                    tx.execute(
                        "INSERT INTO edges VALUES (?1,?2,'CALLS',?3)",
                        params![source, target, call.line as i64],
                    )?;
                    resolved += 1;
                }
            } else {
                unresolved += 1;
                if unlinked_rust {
                    unresolved_files.insert(file.path.clone());
                }
            }
        }
        if unlinked_rust && file.facts.dynamic_calls > 0 {
            unresolved_files.insert(file.path.clone());
        }
        if write_import_edges(tx, file, lookup, names, crates)? {
            unresolved_files.insert(file.path.clone());
        }
    }
    Ok((resolved, unresolved, unresolved_files))
}

struct TempDb(PathBuf);

fn is_test_path(path: &str) -> bool {
    path.split('/').any(|part| part == "tests")
        || Path::new(path)
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.starts_with("test_") || name.ends_with("_test.py"))
}

/// Names a static import can resolve to in this repository (repo-root packages and modules,
/// plus `src/` children); a stdlib or third-party name that merely matches a nested directory is not one.
fn repo_names(files: &[IndexedFile]) -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    for file in files.iter().filter(|file| file.language == "python") {
        // Import roots: the repository root, and the children of a `src/` layout.
        let mut parts = file.path.split('/');
        let first = parts.next().unwrap_or_default();
        let root = if first == "src" {
            parts.next().unwrap_or_default()
        } else {
            first
        };
        names.insert(root.strip_suffix(".py").unwrap_or(root).to_owned());
    }
    names
}

/// A file the selector must treat as depending on code it cannot see: it imports by a
/// non-literal name, launches processes, or (tests only) reads files as data.
fn is_dynamic(file: &IndexedFile) -> bool {
    file.facts.dynamic_imports > 0
        || file.facts.process_spawns > 0
        || (file.facts.file_reads > 0 && is_test_path(&file.path))
}

fn insert_import_edge(tx: &rusqlite::Transaction<'_>, source: &str, target: &str) -> Result<()> {
    if target != source {
        tx.execute(
            "INSERT OR IGNORE INTO edges VALUES (?1,?2,'IMPORTS',0)",
            params![format!("{source}::<module>"), format!("{target}::<module>")],
        )?;
    }
    Ok(())
}

fn submodule_name(module: &str, member: &str) -> String {
    if module.bytes().all(|byte| byte == b'.') {
        format!("{module}{member}")
    } else {
        format!("{module}.{member}")
    }
}

/// Write one IMPORTS edge per resolvable import (any scope), per parent package
/// `__init__`, per imported submodule, per string-literal import-by-name, and per
/// repository crate that builds the imported module.
/// Returns true when a static import names a repository module that resolves to no
/// indexed file, the only case where the dependency edges are incomplete.
fn write_import_edges(
    tx: &rusqlite::Transaction<'_>,
    file: &IndexedFile,
    lookup: &ModuleLookup,
    names: &BTreeSet<String>,
    crates: &crates::Crates,
) -> Result<bool> {
    if !matches!(file.language, "python" | "rust") {
        return paths::write_edges(tx, file, lookup);
    }
    let mut unresolved = false;
    let literals = file
        .facts
        .literal_imports
        .iter()
        .map(|module| (module, None));
    let statics = file
        .facts
        .imports
        .iter()
        .map(|import| (&import.module, import.member.as_ref()));
    for (module, member) in statics.chain(literals) {
        let relative = module.starts_with('.');
        let top = module.split('.').next().unwrap_or_default();
        let on_path = |found: Option<String>| {
            found.filter(|target| {
                relative || names.contains(top) || sibling_import(&file.path, target)
            })
        };
        let main = on_path(python_module_file(lookup, &file.path, module));
        let submodule = member.and_then(|member| {
            on_path(python_module_file(
                lookup,
                &file.path,
                &submodule_name(module, member),
            ))
        });
        if !relative {
            let parts: Vec<&str> = module.split('.').collect();
            for end in 1..parts.len() {
                if let Some(parent) =
                    python_module_file(lookup, &file.path, &parts[..end].join("."))
                {
                    insert_import_edge(tx, &file.path, &parent)?;
                }
            }
        }
        for target in main.iter().chain(submodule.iter()) {
            insert_import_edge(tx, &file.path, target)?;
        }
        let full = member.map(|member| submodule_name(module, member));
        let imported: Vec<&str> = [Some(module.as_str()), full.as_deref()]
            .into_iter()
            .flatten()
            .filter(|_| !relative)
            .collect();
        let mut native = false;
        for root in crates.module_roots(&imported) {
            insert_import_edge(tx, &file.path, root)?;
            native = true;
        }
        unresolved |=
            main.is_none() && submodule.is_none() && !native && (relative || names.contains(top));
    }
    Ok(unresolved)
}

fn write_metadata(
    tx: &rusqlite::Transaction<'_>,
    files: &[IndexedFile],
    crates: &crates::Crates,
    (resolved, unresolved): (usize, usize),
    unresolved_files: &BTreeSet<String>,
) -> Result<()> {
    let mut digest = Sha256::new();
    digest.update(cache::PARSER_VERSION);
    for file in files {
        digest.update(&file.path);
        digest.update(&file.hash);
    }
    digest.update(&crates.digest);
    let dynamic: BTreeSet<&str> = files
        .iter()
        .filter(|file| is_dynamic(file))
        .map(|file| file.path.as_str())
        .collect();
    let entries = [
        ("schema_version", "3".to_owned()),
        ("parser_version", cache::PARSER_VERSION.to_owned()),
        ("content_generation", format!("{:x}", digest.finalize())),
        ("crate_manifests_sha256", crates.digest.clone()),
        (
            "coverage_complete",
            (unresolved_files.is_empty() && dynamic.is_empty()).to_string(),
        ),
        ("dynamic_importers_count", dynamic.len().to_string()),
        (
            "dynamic_importers_sha256",
            format!("{:x}", Sha256::digest(serde_json::to_vec(&dynamic)?)),
        ),
        ("unresolved_files_count", unresolved_files.len().to_string()),
        (
            "unresolved_files_sha256",
            format!(
                "{:x}",
                Sha256::digest(serde_json::to_vec(unresolved_files)?)
            ),
        ),
        ("resolved_calls", resolved.to_string()),
        ("unresolved_calls", unresolved.to_string()),
        (
            "dynamic_calls",
            files
                .iter()
                .map(|file| file.facts.dynamic_calls)
                .sum::<usize>()
                .to_string(),
        ),
    ];
    for (key, value) in entries {
        tx.execute("INSERT INTO index_meta VALUES (?1,?2)", params![key, value])?;
    }
    Ok(())
}

fn git_head(host: &Path) -> Result<String> {
    let repository = match git2::Repository::open(host) {
        Ok(repository) => repository,
        Err(error) if error.code() == git2::ErrorCode::NotFound => return Ok(String::new()),
        Err(error) => return Err(error).context("read graph repository"),
    };
    let head = match repository.head() {
        Ok(head) => head,
        Err(error)
            if matches!(
                error.code(),
                git2::ErrorCode::NotFound | git2::ErrorCode::UnbornBranch
            ) =>
        {
            return Ok(String::new())
        }
        Err(error) => return Err(error).context("read graph build revision"),
    };
    let commit = head.peel_to_commit()?;
    Ok(commit.id().to_string())
}

fn existing_counts(db: &Path, head: &str, manifests: &str) -> Result<Option<(usize, usize)>> {
    let conn = Connection::open_with_flags(db, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    let mut statement = conn.prepare("SELECT key,value FROM index_meta")?;
    let metadata = statement
        .query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?
        .collect::<rusqlite::Result<BTreeMap<String, String>>>()?;
    if metadata.get("git_head_sha").map(String::as_str) != Some(head)
        || metadata.get("crate_manifests_sha256").map(String::as_str) != Some(manifests)
    {
        return Ok(None);
    }
    let number = |key: &str| -> Result<usize> {
        metadata
            .get(key)
            .with_context(|| format!("cached graph missing {key}"))?
            .parse()
            .context("invalid cached graph call count")
    };
    Ok(Some((
        number("resolved_calls")?,
        number("unresolved_calls")?,
    )))
}

fn report(
    db: &Path,
    files: &[IndexedFile],
    parsed_files: usize,
    counts: (usize, usize),
    started: std::time::Instant,
) -> IndexReport {
    IndexReport {
        schema_version: 3,
        authority: "forge-native-structural-graph",
        database: db.display().to_string(),
        files: files.len(),
        definitions: files.iter().map(|file| file.facts.definitions.len()).sum(),
        resolved_calls: counts.0,
        unresolved_calls: counts.1,
        dynamic_calls: files.iter().map(|file| file.facts.dynamic_calls).sum(),
        embeddings: "absent",
        parsed_files,
        reused_files: files.len() - parsed_files,
        elapsed_ms: started.elapsed().as_millis(),
    }
}

impl Drop for TempDb {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

pub fn index(host: &Path, explicit_db: Option<&Path>) -> Result<IndexReport> {
    let started = std::time::Instant::now();
    let db = explicit_db
        .map(|path| {
            if path.is_absolute() {
                path.to_path_buf()
            } else {
                host.join(path)
            }
        })
        .unwrap_or_else(|| host.join(DEFAULT_DB));
    let previous = cache::load(&db)?;
    let (files, parsed_files) = scan(host, &previous)?;
    let head = git_head(host)?;
    let crates = crates::Crates::discover(host, &files)?;
    if parsed_files == 0 && files.len() == previous.len() && db.is_file() {
        if let Some(counts) = existing_counts(&db, &head, &crates.digest)? {
            return Ok(report(&db, &files, 0, counts, started));
        }
    }
    let parent = db
        .parent()
        .context("graph database has no parent directory")?;
    fs::create_dir_all(parent)
        .with_context(|| format!("create graph directory: {}", parent.display()))?;
    if explicit_db.is_none() {
        ensure!(
            parent.canonicalize()?.starts_with(host),
            "default graph directory resolves outside host: {}",
            parent.display()
        );
    }
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let sequence = NEXT.fetch_add(1, Ordering::Relaxed);
    let temporary = TempDb(parent.join(format!(".graph-{}-{sequence}.tmp", std::process::id())));
    ensure!(
        !temporary.0.exists(),
        "temporary graph database already exists: {}",
        temporary.0.display()
    );
    let mut conn = Connection::open(&temporary.0)
        .with_context(|| format!("create graph snapshot: {}", temporary.0.display()))?;
    let (resolved_calls, unresolved_calls) = write_snapshot(&mut conn, &files, &crates)?;
    conn.execute("INSERT INTO index_meta VALUES ('git_head_sha',?1)", [head])?;
    conn.close().map_err(|(_, error)| error)?;
    fs::File::open(&temporary.0)?.sync_all()?;
    fs::rename(&temporary.0, &db)
        .with_context(|| format!("publish graph snapshot: {}", db.display()))?;
    fs::File::open(parent)?
        .sync_all()
        .context("graph published, directory sync failed")?;
    Ok(report(
        &db,
        &files,
        parsed_files,
        (resolved_calls, unresolved_calls),
        started,
    ))
}

/// A bare import (`import helper`) reaches a repo file only from the importer's own
/// directory or an ancestor, where pytest and scripts put it on `sys.path`; anywhere
/// else a name that is not a repo root is a stdlib or third-party module.
fn sibling_import(from: &str, target: &str) -> bool {
    let dir = Path::new(target).parent().unwrap_or(Path::new(""));
    Path::new(from)
        .ancestors()
        .skip(1)
        .any(|ancestor| ancestor == dir)
}
