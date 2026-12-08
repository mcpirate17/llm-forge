//! Bounded source planning and ordered, batched embedding refresh.
use super::{
    build::{build_reusing_checked, BuildHeader, EmbeddingRow},
    reuse::Reuse,
    Manifest, Store, MAX_CHUNK_BYTES,
};
use crate::{
    embedding,
    source_file::{Snapshot, SourceRoot},
};
use anyhow::{ensure, Context, Result};
use conductor_native::{
    syntax::{self, Language},
    vector_index::{Config, MAX_ROWS, MAX_VECTOR_BYTES},
};
use serde::{Deserialize, Serialize};
use std::cell::{Cell, RefCell};
use std::collections::{BTreeSet, VecDeque};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant};

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Options {
    pub paths: Vec<String>,
    pub chunk_bytes: usize,
    pub max_source_bytes: usize,
    #[serde(default)]
    pub allow_syntax_errors: bool,
}
/// Operator limits within the embedding client's fixed request admission bounds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct BatchPolicy {
    pub max_inputs: usize,
    /// Sum of UTF-8 input bytes, excluding JSON framing.
    pub max_bytes: usize,
}
impl Default for BatchPolicy {
    fn default() -> Self {
        Self {
            max_inputs: 32,
            max_bytes: 65536,
        }
    }
}
impl BatchPolicy {
    /// Admit every possible planned chunk before source reads or HTTP requests.
    pub fn validate(&self, chunk_bytes: usize) -> Result<()> {
        ensure!(
            (1..=32).contains(&self.max_inputs)
                && (128..=MAX_CHUNK_BYTES).contains(&chunk_bytes)
                && (chunk_bytes..=65536).contains(&self.max_bytes),
            "invalid embedding batch limits: require 1..32 inputs and chunk_bytes <= max_bytes <= 65536"
        );
        Ok(())
    }
}
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Refresh {
    pub sources: Options,
    #[serde(default)]
    pub batch: BatchPolicy,
    pub embedding: embedding::Config,
    #[serde(default)]
    pub graph: Config,
    pub deadline_seconds: u64,
    /// Recompute every row even when an exact previous embedding exists.
    #[serde(default)]
    pub force_reembed: bool,
}
#[derive(Debug, Serialize)]
pub struct Plan {
    pub source_root: PathBuf,
    pub source_bytes: usize,
    pub rows: usize,
    pub files: Vec<PlannedFile>,
}
#[derive(Debug, Serialize)]
pub struct PlannedFile {
    pub path: String,
    pub source_sha256: String,
    pub spans: Vec<[usize; 2]>,
    pub syntax_error: Option<String>,
}
/// Completed reused and newly embedded rows; tokens are model-reported for new batches only.
#[derive(Debug, Clone, Copy, Serialize)]
pub struct RefreshProgress {
    pub batch: BatchPolicy,
    pub rows: u64,
    pub reused_rows: u64,
    pub new_rows: u64,
    pub batches: u64,
    pub input_tokens_total: u64,
}
#[derive(Debug, Serialize)]
pub struct RefreshReport {
    pub batch: BatchPolicy,
    pub manifest: Manifest,
    pub source_bytes: usize,
    pub diagnostics: Vec<(String, String)>,
    pub reused_rows: u64,
    pub new_rows: u64,
    pub batches: u64,
    pub input_tokens_total: u64,
}

/// Read-only planning: no embedding requests or index mutations.
pub fn plan(source: &Path, options: &Options) -> Result<Plan> {
    plan_checked(source, options, || Ok(())).map(|(plan, _)| plan)
}
fn plan_checked(
    source: &Path,
    options: &Options,
    mut checkpoint: impl FnMut() -> Result<()>,
) -> Result<(Plan, (u64, u64))> {
    ensure!(
        (128..=MAX_CHUNK_BYTES).contains(&options.chunk_bytes)
            && options.paths.len() <= 100000
            && options.paths.iter().all(|p| p.len() <= 4096)
            && (1..=1024 * 1024 * 1024).contains(&options.max_source_bytes),
        "invalid source extraction limits"
    );
    let mut paths = options.paths.clone();
    paths.sort();
    ensure!(
        !paths.windows(2).any(|p| p[0] == p[1]),
        "duplicate source path in plan"
    );
    let source_root = source.canonicalize()?;
    let root = SourceRoot::open(&source_root)?;
    let root_identity = root.identity()?;
    let mut plan = Plan {
        source_root,
        source_bytes: 0,
        rows: 0,
        files: Vec::with_capacity(paths.len()),
    };
    for path in paths {
        checkpoint()?;
        crate::harness::policy::source_path(Path::new(&path))?;
        ensure!(
            path.split('/')
                .all(|p| !p.is_empty() && p != "." && p != ".."),
            "source paths must be normalized"
        );
        let source = root.read(Path::new(&path))?;
        plan.source_bytes += source.content().len();
        ensure!(
            plan.source_bytes <= options.max_source_bytes,
            "source plan exceeds aggregate byte limit"
        );
        let (ends, error) = boundaries(
            source.content(),
            Path::new(&path),
            options.allow_syntax_errors,
        )?;
        let spans = split(source.content(), options.chunk_bytes, &ends);
        plan.rows += spans.len();
        ensure!(
            plan.rows <= MAX_ROWS,
            "source plan exceeds chunk count limit"
        );
        plan.files.push(PlannedFile {
            path,
            source_sha256: source.sha256().to_owned(),
            spans,
            syntax_error: error,
        });
    }
    Ok((plan, root_identity))
}
fn boundaries(
    source: &str,
    path: &Path,
    allow_errors: bool,
) -> Result<(BTreeSet<usize>, Option<String>)> {
    let Some(language) = Language::from_path(path) else {
        return Ok((BTreeSet::new(), None));
    };
    match syntax::inspect(source, language) {
        Ok(ast) => Ok((
            ast.symbols
                .iter()
                .flat_map(|symbol| [symbol.byte_start, symbol.byte_end])
                .collect(),
            None,
        )),
        Err(error) if allow_errors => Ok((BTreeSet::new(), Some(format!("{error:#}")))),
        Err(error) => Err(error).with_context(|| {
            format!(
                "cannot plan {} without explicit allow_syntax_errors",
                path.display()
            )
        }),
    }
}
fn split(source: &str, maximum: usize, ends: &BTreeSet<usize>) -> Vec<[usize; 2]> {
    let mut spans = Vec::new();
    let mut start = 0;
    while start < source.len() {
        let mut end = source.len().min(start + maximum);
        while !source.is_char_boundary(end) {
            end -= 1;
        }
        if end < source.len() {
            let minimum = start + maximum / 2;
            if let Some(&boundary) = ends.range(minimum..=end).next_back() {
                end = boundary;
            } else if let Some(newline) = source[start..end].rfind('\n') {
                if start + newline + 1 >= minimum {
                    end = start + newline + 1;
                }
            }
        }
        spans.push([start, end]);
        start = end;
    }
    spans
}

fn verify_plan_sources(
    plan: &Plan,
    source: &Path,
    identity: (u64, u64),
    deadline: Instant,
) -> Result<()> {
    use std::os::unix::fs::MetadataExt;
    ensure!(
        source.canonicalize()? == plan.source_root,
        "named source root changed"
    );
    let root = SourceRoot::open(source)?;
    ensure!(
        root.identity()? == identity,
        "named source root identity changed"
    );
    for file in &plan.files {
        ensure!(Instant::now() < deadline, "source refresh deadline expired");
        ensure!(
            root.read(Path::new(&file.path))?.sha256() == file.source_sha256,
            "source changed before index publication: {}",
            file.path
        );
    }
    let current = std::fs::metadata(source)?;
    ensure!(
        source.canonicalize()? == plan.source_root
            && (current.dev(), current.ino()) == identity
            && root.identity()? == identity,
        "named source root changed during final check"
    );
    ensure!(Instant::now() < deadline, "source refresh deadline expired");
    Ok(())
}
pub fn refresh(store: &Store, source: &Path, settings: Refresh) -> Result<RefreshReport> {
    refresh_with_progress(store, source, settings, |_| Ok(()))
}
/// Observe completed work. Observer errors abort without publishing an index.
pub fn refresh_with_progress(
    store: &Store,
    source: &Path,
    settings: Refresh,
    mut observer: impl FnMut(RefreshProgress) -> Result<()>,
) -> Result<RefreshReport> {
    ensure!(
        (1..=3600).contains(&settings.deadline_seconds),
        "refresh deadline must be 1..3600 seconds"
    );
    let deadline = Instant::now() + Duration::from_secs(settings.deadline_seconds);
    let mut checkpoint = || {
        ensure!(Instant::now() < deadline, "source refresh deadline expired");
        Ok(())
    };
    settings.batch.validate(settings.sources.chunk_bytes)?;
    settings.graph.validate()?;
    let client = embedding::Client::new(settings.embedding)?;
    let (plan, source_identity) = plan_checked(source, &settings.sources, &mut checkpoint)?;
    let plan = Rc::new(plan);
    let source_bytes = plan.source_bytes;
    let diagnostics: Vec<_> = plan
        .files
        .iter()
        .filter_map(|file| {
            file.syntax_error
                .as_ref()
                .map(|error| (file.path.clone(), error.clone()))
        })
        .collect();
    ensure!(
        serde_json::to_vec(&diagnostics)?.len() <= 65536,
        "syntax diagnostics exceed report budget; fix sources or narrow scope"
    );
    ensure!(
        (plan.rows as u64) * client.space().dimension as u64 * 4 <= MAX_VECTOR_BYTES,
        "planned embeddings exceed 4 GiB"
    );
    let rows = plan.rows;
    let reuse = Reuse::open(
        store,
        source,
        client.space(),
        settings.force_reembed,
        &mut checkpoint,
    )?;
    let reuse_mask = RefCell::new(Vec::new());
    let metrics = Cell::new(RefreshProgress {
        batch: settings.batch,
        rows: 0,
        reused_rows: 0,
        new_rows: 0,
        batches: 0,
        input_tokens_total: 0,
    });
    observer(metrics.get())?;
    let stream = EmbeddedRows {
        batch: settings.batch,
        client,
        reuse,
        reuse_mask: &reuse_mask,
        plan: Rc::clone(&plan),
        root: SourceRoot::open(source)?,
        file: 0,
        span: 0,
        cached_source: None,
        pending: VecDeque::new(),
        failed: false,
        deadline,
        metrics: &metrics,
        observer: &mut observer,
    };
    let header = BuildHeader {
        version: 1,
        rows,
        space: stream.client.space().clone(),
        config: settings.graph,
    };
    let final_check = || verify_plan_sources(&plan, source, source_identity, deadline);
    let manifest = build_reusing_checked(
        store,
        source,
        header,
        stream,
        &reuse_mask,
        final_check,
        checkpoint,
    )?;
    let progress = metrics.get();
    Ok(RefreshReport {
        batch: settings.batch,
        manifest,
        source_bytes,
        diagnostics,
        reused_rows: progress.reused_rows,
        new_rows: progress.new_rows,
        batches: progress.batches,
        input_tokens_total: progress.input_tokens_total,
    })
}

/// Upper bound on total buffered rows (reused + fresh) per `fill()` call so
/// heavily reused plans stay bounded in memory while still packing full fresh
/// embedding batches up to `batch.max_inputs`.
const MAX_FILL_ITEMS: usize = 4096;

struct EmbeddedRows<'a> {
    batch: BatchPolicy,
    client: embedding::Client,
    reuse: Option<Reuse>,
    reuse_mask: &'a RefCell<Vec<bool>>,
    plan: Rc<Plan>,
    root: SourceRoot,
    file: usize,
    span: usize,
    cached_source: Option<(usize, Snapshot)>,
    pending: VecDeque<(EmbeddingRow, bool)>,
    failed: bool,
    deadline: Instant,
    metrics: &'a Cell<RefreshProgress>,
    observer: &'a mut dyn FnMut(RefreshProgress) -> Result<()>,
}
impl EmbeddedRows<'_> {
    fn current_source(&mut self) -> Result<&Snapshot> {
        let index = self.file;
        let needs_load = self
            .cached_source
            .as_ref()
            .is_none_or(|(cached, _)| *cached != index);
        if needs_load {
            let planned = &self.plan.files[index];
            let source = self.root.read(Path::new(&planned.path))?;
            ensure!(
                source.sha256() == planned.source_sha256,
                "source changed after planning: {}",
                planned.path
            );
            self.cached_source = Some((index, source));
        }
        Ok(&self.cached_source.as_ref().expect("source loaded above").1)
    }

    fn fill(&mut self) -> Result<()> {
        let mut items = Vec::new();
        let mut texts = Vec::new();
        let mut misses = Vec::new();
        let mut bytes = 0;
        while self.file < self.plan.files.len()
            && texts.len() < self.batch.max_inputs
            && items.len() < MAX_FILL_ITEMS
        {
            if self.span == self.plan.files[self.file].spans.len() {
                self.file += 1;
                self.span = 0;
                self.cached_source = None;
                continue;
            }
            let _ = self.current_source()?;
            let source_content = self
                .cached_source
                .as_ref()
                .expect("source loaded above")
                .1
                .content();
            let planned = &self.plan.files[self.file];
            while self.span < planned.spans.len()
                && texts.len() < self.batch.max_inputs
                && items.len() < MAX_FILL_ITEMS
            {
                let [start, end] = planned.spans[self.span];
                let text = &source_content[start..end];
                ensure!(
                    !text.is_empty() && text.len() <= MAX_CHUNK_BYTES && !text.contains('\0'),
                    "embedding input is empty, oversized, or contains NUL"
                );
                let reused = match &self.reuse {
                    Some(reuse) => {
                        reuse.get(&planned.path, &planned.source_sha256, start, end, text)?
                    }
                    None => None,
                };
                if reused.is_none() && bytes + text.len() > self.batch.max_bytes {
                    break;
                }
                let flag = reused.is_some();
                let vector = reused.unwrap_or_default();
                if !flag {
                    bytes += text.len();
                    texts.push(text.to_owned());
                    misses.push(items.len());
                }
                items.push((
                    EmbeddingRow {
                        path: planned.path.clone(),
                        source_sha256: planned.source_sha256.clone(),
                        start_byte: start,
                        end_byte: end,
                        vector,
                    },
                    flag,
                ));
                self.span += 1;
            }
            if self.span < planned.spans.len() {
                break;
            }
        }
        if items.is_empty() {
            ensure!(
                self.file == self.plan.files.len(),
                "embedding batching stalled before completing source plan"
            );
            return Ok(());
        }
        let mut progress = self.metrics.get();
        if !texts.is_empty() {
            let inputs: Vec<_> = texts.iter().map(String::as_str).collect();
            let batch = self.client.embed_batch(&inputs, self.deadline)?;
            ensure!(
                batch.vectors.len() == misses.len(),
                "embedding batch lost row identity"
            );
            for (index, vector) in misses.iter().copied().zip(batch.vectors) {
                items[index].0.vector = vector;
            }
            progress.batches += 1;
            progress.input_tokens_total = progress
                .input_tokens_total
                .checked_add(batch.input_tokens_total)
                .context("completed refresh input token total overflow")?;
        }
        progress.rows += items.len() as u64;
        progress.new_rows += misses.len() as u64;
        progress.reused_rows += (items.len() - misses.len()) as u64;
        self.metrics.set(progress);
        (self.observer)(progress)?;
        self.pending.extend(items);
        Ok(())
    }
}
impl Iterator for EmbeddedRows<'_> {
    type Item = Result<EmbeddingRow>;
    fn next(&mut self) -> Option<Self::Item> {
        if self.failed {
            return None;
        }
        if self.pending.is_empty() {
            if let Err(error) = self.fill() {
                self.failed = true;
                return Some(Err(error));
            }
        }
        self.pending.pop_front().map(|(row, reused)| {
            self.reuse_mask.borrow_mut().push(reused);
            Ok(row)
        })
    }
}
