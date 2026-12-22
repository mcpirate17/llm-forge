use super::*;
use std::fs;
use std::path::PathBuf;

fn record(file: &str, name: &str) -> Record {
    Record {
        file: file.into(),
        line_start: 1,
        line_end: 9,
        name: name.into(),
        node_hash: "h".into(),
        tokens: 100,
        source: "same".into(),
    }
}

fn records(sites: &[(&str, &str)]) -> Vec<Record> {
    sites
        .iter()
        .map(|(file, name)| record(file, name))
        .collect()
}

/// (confidence, value, risk, disposition, rationale)
fn judge(
    kind: &'static str,
    tokens: usize,
    sites: &[(&str, &str)],
) -> (f64, i64, &'static str, &'static str, String) {
    let mut cluster = Cluster {
        kind,
        tokens,
        sites: records(sites),
        confidence: 0.0,
        value_score: 0,
        risk: "",
        disposition: "",
        rationale: String::new(),
    };
    evidence(&mut cluster);
    (
        cluster.confidence,
        cluster.value_score,
        cluster.risk,
        cluster.disposition,
        cluster.rationale,
    )
}

type Evidence = (
    &'static str,
    usize,
    [(&'static str, &'static str); 2],
    (f64, i64, &'static str, &'static str, &'static str),
);

const EVIDENCE: [Evidence; 10] = [
    // value = redundant tokens * confidence * locality * risk / sqrt(files)
    (
        "exact",
        100,
        [("p/a.py", "f"), ("p/a.py", "f")],
        (0.99, 99, "low", "auto", "exact, same-file"),
    ),
    (
        "exact",
        100,
        [("p/a.py", "f"), ("p/b.py", "_f")],
        (0.99, 64, "low", "auto", "exact, same-dir"),
    ),
    (
        "near",
        100,
        [("p/a.py", "f"), ("p/b.py", "f")],
        (0.90, 59, "low", "auto", "near, same-dir"),
    ),
    (
        "exact",
        100,
        [("p/a.py", "f"), ("p/b.py", "g")],
        (
            0.91,
            59,
            "low",
            "auto",
            "exact, same-dir, different-symbol-names",
        ),
    ),
    (
        "near",
        100,
        [("p/a.py", "f"), ("p/b.py", "g")],
        (
            0.82,
            53,
            "low",
            "validate",
            "near, same-dir, different-symbol-names",
        ),
    ),
    (
        "exact",
        100,
        [("p/x/a.py", "f"), ("p/y/b.py", "f")],
        (0.99, 33, "medium", "validate", "exact, cross-dir"),
    ),
    (
        "exact",
        1000,
        [("p/a.py", "f"), ("q/b.py", "f")],
        (0.81, 50, "high", "validate", "exact, cross-dir"),
    ),
    (
        "exact",
        100,
        [("p/models/a.py", "f"), ("p/models/b.py", "f")],
        (
            0.71,
            12,
            "high",
            "ignore",
            "exact, same-dir, semantic-family-risk",
        ),
    ),
    (
        "exact",
        100,
        [("p/a.py", "tpl_f"), ("p/a.py", "tpl_f")],
        (
            0.71,
            18,
            "high",
            "ignore",
            "exact, same-file, semantic-family-risk",
        ),
    ),
    // Too uncertain to act on, however much it would save.
    (
        "near",
        1000,
        [("ops/a.py", "f"), ("ops/a.py", "g")],
        (
            0.54,
            135,
            "high",
            "ignore",
            "near, same-file, semantic-family-risk, different-symbol-names",
        ),
    ),
];

#[test]
fn evidence_discounts_distance_renaming_and_risky_folders() {
    for (kind, tokens, sites, expected) in EVIDENCE {
        let expected = (
            expected.0,
            expected.1,
            expected.2,
            expected.3,
            expected.4.to_owned(),
        );
        assert_eq!(judge(kind, tokens, &sites), expected, "{kind} {sites:?}");
    }
}

#[test]
fn evidence_cutoffs_are_inclusive() {
    let same_file = [("p/a.py", "f"), ("p/a.py", "f")];
    for (tokens, value, disposition) in [
        (35, 35, "auto"),
        (34, 34, "validate"),
        (20, 20, "validate"),
        (19, 19, "ignore"),
    ] {
        let found = judge("exact", tokens, &same_file);
        assert_eq!((found.1, found.3), (value, disposition));
    }
}

#[test]
fn files_side_by_side_at_the_top_of_the_repository_are_neighbours() {
    assert_eq!(
        judge("exact", 100, &[("a.py", "f"), ("b.py", "f")]),
        (0.99, 64, "low", "auto", "exact, same-dir".to_owned())
    );
    let home = suggested_home(&records(&[("load_a.py", "f"), ("load_b.py", "f")]));
    assert_eq!(home.as_deref(), Some("_load.py"));
    // The top folder and a package inside it are still different places.
    assert_eq!(
        judge("exact", 100, &[("a.py", "f"), ("p/b.py", "f")]).2,
        "high"
    );
}

#[test]
fn suggested_home_is_named_for_what_the_files_share() {
    for (files, expected) in [
        (vec!["p/a.py", "p/a.py"], Some("p/a.py")),
        (
            vec!["p/left_loader.py", "p/right_loader.py"],
            Some("p/_loader.py"),
        ),
        (
            vec!["p/q/io_csv_loader.py", "p/r/s/_loader_csv.py"],
            Some("p/_csv_loader.py"),
        ),
        (vec!["p/q/ab_x.py", "p/q/ab_y.py"], Some("p/q/_common.py")),
        (vec!["p/ab/one.py", "p/abc/two.py"], Some("p/_common.py")),
        (vec!["p/one.py", "q/two.py"], None),
        (vec!["one.py", "q/two.py"], None),
        (vec!["p/one.py", "q/_base_io.py"], Some("q/_base_io.py")),
        (vec!["p/one.py", "p/base.py"], Some("p/base.py")),
        (vec!["p/one.py", "p/shared_io.py"], Some("p/shared_io.py")),
        // Two existing homes: neither is the obvious one.
        (vec!["p/base.py", "p/shared_io.py"], Some("p/_common.py")),
        (vec![], None),
    ] {
        let sites: Vec<Record> = files.iter().map(|file| record(file, "f")).collect();
        assert_eq!(suggested_home(&sites).as_deref(), expected, "{files:?}");
    }
}

#[test]
fn build_groups_by_hash_and_ranks_by_value_then_size() {
    let make = |hash: &str, file: &str, line: usize, tokens: usize, source: &str| Record {
        node_hash: hash.into(),
        line_start: line,
        tokens,
        source: source.into(),
        ..record(file, "f")
    };
    let clusters = build(vec![
        make("alone", "p/a.py", 1, 500, "x"),
        make("repeat", "p/a.py", 1, 500, "x"),
        make("repeat", "p/a.py", 1, 500, "x"),
        make("small", "p/a.py", 1, 1, "x"),
        make("small", "q/a.py", 1, 1, "x"),
        make("tied", "p/a.py", 1, 2, "x"),
        make("tied", "q/a.py", 1, 2, "x"),
        make("near", "p/a.py", 1, 50, "x"),
        make("near", "p/a.py", 20, 50, "y"),
        make("big", "p/a.py", 1, 60, "x"),
        make("big", "p/a.py", 30, 60, "x"),
    ]);
    let order: Vec<_> = clusters
        .iter()
        .map(|cluster| {
            (
                cluster.sites[0].node_hash.as_str(),
                cluster.kind,
                cluster.value_score,
            )
        })
        .collect();
    assert_eq!(
        order,
        [
            ("big", "exact", 59),
            ("near", "near", 45),
            ("tied", "exact", 0),
            ("small", "exact", 0)
        ]
    );
    assert_eq!(clusters[0].tokens, 60);
    assert_eq!(clusters[0].sites[1].line_start, 30);
}

#[test]
fn batches_join_clusters_that_touch_the_same_files() {
    let auto = |sites: &[(&str, &str)]| ("auto".to_owned(), records(sites));
    let shared = [("p/a.py", "f"), ("p/b.py", "f")];
    let clusters = [
        auto(&shared),
        ("validate".to_owned(), records(&shared)),
        auto(&shared),
        // Same home, but no file in common yet.
        auto(&[("p/c.py", "f"), ("p/d.py", "f")]),
        // Shares a file, but belongs in a different home.
        auto(&[("p/a.py", "f")]),
        auto(&shared),
    ];
    let named = |rows: &[isize]| -> Vec<(String, isize)> {
        (1..)
            .zip(rows)
            .map(|(n, batch)| (format!("C{n:03}"), *batch))
            .collect()
    };
    assert_eq!(assignment(&clusters, 9), named(&[0, -1, 0, 1, 2, 0]));
    assert_eq!(assignment(&clusters, 2), named(&[0, -1, 0, 1, 2, 3]));
}

fn words(prefix: &str, range: std::ops::Range<usize>) -> HashSet<String> {
    range.map(|n| format!("{prefix}{n}")).collect()
}

fn abstraction(structure: HashSet<String>, shape: &str, anchors: &[&str]) -> AbstractionProfile {
    let mut sets: [HashSet<String>; 6] = std::array::from_fn(|_| HashSet::new());
    sets[0] = structure.clone();
    AbstractionProfile {
        features: Profile {
            sets,
            lsh_features: structure,
        },
        shape: shape.into(),
        normalized: format!("{shape}{anchors:?}"),
        semantic: BTreeMap::new(),
        anchors: anchors.iter().map(|anchor| (*anchor).to_owned()).collect(),
        eligible: true,
    }
}

#[test]
fn candidate_pairs_meet_by_shape_anchor_or_structure() {
    let mut profiles = vec![
        abstraction(words("a", 0..20), "s1", &[]),
        abstraction(words("b", 0..5), "s1", &["db"]),
        abstraction(words("c", 0..5), "s2", &["db"]),
        abstraction(words("a", 0..20), "s3", &[]),
        abstraction(words("a", 0..20), "s1", &["db"]),
    ];
    profiles[4].eligible = false;
    let (pairs, coverage) = candidate_pairs(&profiles, 100, 80, false, 0.0);
    assert_eq!(pairs, BTreeSet::from([(0, 1), (0, 3), (1, 2)]));
    // 3 shapes, 1 anchor, and 24 bands for each of the 3 distinct structures.
    assert_eq!(coverage.bucket_count, 3 + 1 + 3 * 24);
    assert_eq!(coverage.oversized_buckets, 0);

    let (pairs, coverage) = candidate_pairs(&profiles, 100, 80, true, 0.0);
    assert_eq!((pairs.len(), coverage.bucket_count), (6, 1));
    // A 5-feature function can be at most 0.25 like a 20-feature one, so the
    // four mixed pairs are dropped unscored.
    let (pairs, coverage) = candidate_pairs(&profiles, 100, 80, true, 0.5);
    assert_eq!(pairs, BTreeSet::from([(0, 3), (1, 2)]));
    assert_eq!(coverage.bound_pruned_pair_attempts, 4);
}

#[test]
fn the_pair_limit_stops_the_search_and_says_so() {
    let profiles: Vec<_> = (0..3)
        .map(|_| abstraction(words("a", 0..9), "s", &[]))
        .collect();
    let (pairs, coverage) = candidate_pairs(&profiles, 3, 80, false, 0.5);
    assert_eq!((pairs.len(), coverage.pair_limit_hit), (3, false));
    assert_eq!(coverage.unprocessed_buckets, 0);
    let (pairs, coverage) = candidate_pairs(&profiles, 2, 80, false, 0.5);
    assert_eq!((pairs.len(), coverage.pair_limit_hit), (2, true));
    assert_eq!(coverage.unprocessed_buckets, 25);
}

#[test]
fn crowded_buckets_split_by_structure_or_are_reported() {
    // Four functions of one shape: two pairs with nothing between them.
    let profiles: Vec<_> = ["a", "a", "b", "b"]
        .iter()
        .map(|prefix| abstraction(words(prefix, 0..20), "s", &[]))
        .collect();
    let (pairs, coverage) = candidate_pairs(&profiles, 100, 2, false, 0.0);
    assert_eq!(pairs, BTreeSet::from([(0, 1), (2, 3)]));
    assert_eq!(
        (
            coverage.oversized_buckets,
            coverage.oversized_pair_upper_bound
        ),
        (1, 6)
    );
    assert_eq!(
        (
            coverage.refined_buckets,
            coverage.unresolved_oversized_buckets
        ),
        (1, 0)
    );

    // Three identical ones can never be split: every bucket stays too big.
    let same: Vec<_> = (0..3)
        .map(|_| abstraction(words("a", 0..20), "s", &[]))
        .collect();
    let (pairs, coverage) = candidate_pairs(&same, 100, 2, false, 0.0);
    assert!(pairs.is_empty());
    assert_eq!(
        (
            coverage.oversized_buckets,
            coverage.unresolved_oversized_buckets
        ),
        (25, 25)
    );
    assert_eq!(coverage.refined_buckets, 25 * 24);

    // With no structure there is nothing to split on.
    let empty: Vec<_> = (0..3)
        .map(|_| abstraction(HashSet::new(), "s", &[]))
        .collect();
    let (_, coverage) = candidate_pairs(&empty, 100, 2, false, 0.0);
    assert_eq!(
        (
            coverage.refined_buckets,
            coverage.unresolved_oversized_buckets
        ),
        (0, 1)
    );
}

#[test]
fn every_band_can_split_a_crowded_bucket() {
    // Two functions whose signatures differ in one place only.
    for place in 0..48 {
        let mut signatures = vec![vec![7; 48]; 2];
        signatures[1][place] = 8;
        let mut coverage = PairCoverage::default();
        let leaves = refine_bucket(&[0, 1], &signatures, 1, &mut coverage);
        assert_eq!(leaves, [[0], [1]], "{place}");
        assert_eq!(coverage.refined_buckets, place / 2 + 1, "{place}");
    }
}

#[test]
fn an_exhaustive_search_ignores_the_bucket_size() {
    let profiles: Vec<_> = (0..4)
        .map(|_| abstraction(words("a", 0..9), "s", &[]))
        .collect();
    let (pairs, coverage) = candidate_pairs(&profiles, 100, 2, true, 0.5);
    assert_eq!((pairs.len(), coverage.oversized_buckets), (6, 0));
}

#[test]
fn a_pair_that_could_just_reach_the_minimum_is_kept() {
    let profiles = [
        abstraction(words("a", 0..5), "s", &[]),
        abstraction(words("a", 0..20), "s", &[]),
    ];
    let count = |minimum| candidate_pairs(&profiles, 9, 80, true, minimum).0.len();
    assert_eq!((count(0.25), count(0.26)), (1, 0));
}

#[test]
fn unprocessed_buckets_count_from_where_the_search_stopped() {
    // Buckets in order: shapes s1, s2 and s3, then 24 bands for each function.
    let profiles: Vec<_> = [
        ("a", "s1"),
        ("b", "s1"),
        ("c", "s2"),
        ("d", "s2"),
        ("e", "s3"),
    ]
    .iter()
    .map(|(prefix, shape)| abstraction(words(prefix, 0..9), shape, &[]))
    .collect();
    let (pairs, coverage) = candidate_pairs(&profiles, 1, 80, false, 0.0);
    assert_eq!(pairs, BTreeSet::from([(0, 1)]));
    assert_eq!(coverage.bucket_count, 3 + 5 * 24);
    assert_eq!(coverage.unprocessed_buckets, 3 + 5 * 24 - 1);
}

#[test]
fn equal_scores_are_ordered_by_what_removing_the_copies_saves() {
    // Both score 4: 8 tokens in four places saves 24, 20 in two places saves 20.
    let group = |hash: &str, tokens, places: usize| {
        (0..places)
            .map(move |place| Record {
                line_start: place * 10 + 1,
                node_hash: hash.to_owned(),
                tokens,
                ..record("p/a.py", "tpl_f")
            })
            .collect::<Vec<_>>()
    };
    let (many, large) = (group("many", 8, 4), group("large", 20, 2));
    for records in [
        [many.clone(), large.clone()].concat(),
        [large, many].concat(),
    ] {
        let found: Vec<_> = build(records)
            .iter()
            .map(|cluster| (cluster.value_score, cluster.tokens))
            .collect();
        assert_eq!(found, [(4, 8), (4, 20)]);
    }
}

#[test]
fn the_minimum_length_counts_lines_wherever_the_function_is() {
    let text = format!("{}def f():\n    a\n    b\n", "\n".repeat(9));
    Repo::new("length", &[("a.py", &text)]).check(
        cr#"
def found(minimum):
    records, _ = audit_consolidation_collect([path("a.py")], repo, minimum)
    return len(records)
assert (found(3), found(4)) == (1, 0)
"#,
    );
}

#[test]
fn scoring_drops_true_clones_and_weak_pairs_and_names_the_differences() {
    let meaning = |value: &str| {
        BTreeMap::from([
            ("raises".to_owned(), BTreeSet::from([value.to_owned()])),
            ("returns".to_owned(), BTreeSet::from(["int".to_owned()])),
        ])
    };
    let mut profiles = vec![
        abstraction(words("a", 0..10), "s", &[]),
        abstraction(words("a", 0..10), "s", &[]),
        abstraction(words("a", 0..10), "s", &[]),
        abstraction(words("a", 0..8), "t", &[]),
    ];
    profiles[0].semantic = meaning("KeyError");
    profiles[1].semantic = meaning("KeyError");
    profiles[2].semantic = meaning("OSError");
    profiles[3].semantic = meaning("KeyError");
    let pairs = BTreeSet::from([(0, 1), (0, 2), (0, 3), (1, 3)]);
    let score = |minimum, shared| {
        let (edges, clones) = score_abstractions(&profiles, &pairs, minimum, shared);
        assert_eq!(clones, 1);
        edges
            .into_iter()
            .map(|e| {
                (
                    e.left,
                    e.right,
                    e.similarity.score,
                    e.shape,
                    e.differences.join(","),
                )
            })
            .collect::<Vec<_>>()
    };
    let same = (0, 2, 1.0, true, "raises".to_owned());
    let other = |left| (left, 3, 0.8, false, "normalized_ast".to_owned());
    assert_eq!(score(0.8, 8), [same.clone(), other(0), other(1)]);
    assert_eq!(score(0.81, 8), std::slice::from_ref(&same));
    assert_eq!(score(0.8, 9), [same]);
}

/// Python source files in a throwaway repository.
pub(crate) struct Repo(PathBuf);

impl Repo {
    pub(crate) fn new(name: &str, files: &[(&str, &str)]) -> Self {
        let root =
            std::env::temp_dir().join(format!("forge-consolidation-{}-{name}", std::process::id()));
        for (file, text) in files {
            let path = root.join(file);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }
        Self(root)
    }

    /// Run Python with the scanner's functions, `repo` and `path(name)` in scope.
    pub(crate) fn check(&self, code: &std::ffi::CStr) {
        Python::initialize();
        Python::attach(|py| {
            let globals = PyDict::new(py);
            for function in [
                wrap_pyfunction!(audit_consolidation_normalize, py),
                wrap_pyfunction!(audit_consolidation_collect, py),
                wrap_pyfunction!(audit_consolidation_collect_profiles, py),
                wrap_pyfunction!(audit_consolidation_build, py),
                wrap_pyfunction!(audit_consolidation_assign, py),
                wrap_pyfunction!(audit_consolidation_evidence, py),
                wrap_pyfunction!(audit_consolidation_suggested_home, py),
                wrap_pyfunction!(audit_abstraction_pairs, py),
                wrap_pyfunction!(crate::file_profiles::audit_file_family_profiles, py),
                wrap_pyfunction!(crate::repository_scan::audit_repository_scan, py),
                wrap_pyfunction!(crate::style_scan::style_scan_files, py),
                wrap_pyfunction!(crate::hot_loop_scan::hot_loop_scan_files, py),
                wrap_pyfunction!(crate::verbosity_scan::verbosity_scan_files, py),
                wrap_pyfunction!(crate::test_value_scan::test_value_scan_files, py),
                wrap_pyfunction!(crate::rust_scan::rust_scan_files, py),
                wrap_pyfunction!(crate::detector_scan::fallback_scan_files, py),
                wrap_pyfunction!(crate::detector_scan::audit_detector_scan, py),
            ] {
                let function = function.unwrap();
                let name = function.getattr("__name__").unwrap();
                globals.set_item(name, function).unwrap();
            }
            globals.set_item("repo", self.0.to_str().unwrap()).unwrap();
            py.run(
                    c"import ast, os.path\nfrom types import SimpleNamespace as NS\npath = lambda name: os.path.join(repo, name)",
                    Some(&globals),
                    None,
                )
                .unwrap();
            if let Err(error) = py.run(code, Some(&globals), None) {
                let trace = error.traceback(py).map(|trace| trace.format().unwrap());
                panic!("{error}\n{}", trace.unwrap_or_default());
            }
        });
    }
}

impl Drop for Repo {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn collecting_records_every_function_with_its_place_and_source() {
    let repo = Repo::new(
            "collect",
            &[
                ("p/a.py", "@wraps\ndef one():\n    return 'é'; x = 1\n\nclass Box:\n    async def put(self):\n        def inner():\n            pass\n        return inner\n"),
                ("p/crlf.py", "def one():\r\n    return 'é'; x = 1\r\n"),
                ("p/bad.py", "def broken(:\n"),
                ("p/empty.py", ""),
            ],
        );
    repo.check(
        cr#"
files = [path(f"p/{n}.py") for n in ("a", "crlf", "bad", "empty", "missing")]
rows, bad = audit_consolidation_collect(files, repo, 2)
assert bad == 2, bad
assert [(r["file"], r["name"], r["line_start"], r["line_end"]) for r in rows] == [
    ("p/a.py", "one", 2, 3), ("p/a.py", "put", 6, 9), ("p/a.py", "inner", 7, 8),
    ("p/crlf.py", "one", 1, 2)], rows
assert rows[0]["source"] == "def one():\n    return 'é'; x = 1"
assert rows[2]["source"] == "def inner():\n            pass"
assert rows[3]["source"] == rows[0]["source"] and rows[3]["node_hash"] == rows[0]["node_hash"]
assert rows[0]["node_hash"] != rows[1]["node_hash"]
assert len(audit_consolidation_collect(files, repo, 3)[0]) == 1

again, profiles, bad = audit_consolidation_collect_profiles(files, repo, 2)
assert again == rows and bad == 2
assert [p["qualified_name"] for p in profiles] == ["one", "Box.put", "Box.put.inner", "one"]
for row, profile in zip(rows, profiles):
    for key in ("file", "name", "line_start", "line_end", "node_hash"):
        assert profile[key] == row[key]
try:
    audit_consolidation_collect([path("p/a.py")], repo + "/other", 1)
    raise SystemExit("accepted a file outside the repository")
except ValueError as error:
    assert "outside repository" in str(error)
"#,
    );
}

#[test]
fn a_byte_order_mark_does_not_hide_a_file() {
    let repo = Repo::new("bom", &[("a.py", "\u{feff}def f():\n    return 1\n")]);
    repo.check(
        cr#"
rows, bad = audit_consolidation_collect([path("a.py")], repo, 1)
assert (len(rows), bad) == (1, 0), (rows, bad)
assert rows[0]["source"] == "def f():\n    return 1"
families, bad = audit_file_family_profiles([path("a.py")], repo)
assert (len(families), bad) == (1, 0)
"#,
    );
}

#[test]
fn one_absurdly_nested_file_does_not_stop_the_scan() {
    // The first is too deep for Python's parser, the second only for the analysis.
    for terms in [50_000, 1_000] {
        let deep = format!(
            "def ok():\n    pass\ndef f():\n    return {}\n",
            vec!["a"; terms].join("+")
        );
        let repo = Repo::new(
            &format!("deep{terms}"),
            &[("deep.py", &deep), ("ok.py", "def g():\n    return 1\n")],
        );
        repo.check(
            cr#"
files = [path("deep.py"), path("ok.py")]
rows, bad = audit_consolidation_collect(files, repo, 1)
assert ([r["name"] for r in rows], bad) == (["g"], 1)
families, bad = audit_file_family_profiles(files, repo)
assert ([f["file"] for f in families], bad) == (["ok.py"], 1)
rows, profiles, bad = audit_consolidation_collect_profiles(files, repo, 1)
assert [r["name"] for r in rows] == [p["name"] for p in profiles] == ["g"] and bad == 1
"#,
        );
    }
}

#[test]
fn token_counts_skip_docstrings_only() {
    Repo::new("count", &[]).check(
        cr#"
def count(source):
    return audit_consolidation_normalize(ast.parse(source).body[0])[1]
# The function itself, then Return, Name, Load.
assert count("def f(a):\n    return a") == 4
assert count("def f(a):\n    'doc'\n    return a") == 4
assert count("def f(a):\n    1\n    return a") == 6
assert count("def f(a):\n    x\n    return a") == 7
# FunctionDef, arguments, Pass; a nested docstring is skipped as well.
assert count("def f():\n    def g():\n        'doc'\n        pass") == 4
# If, Name, Load, Expr, Constant: a string there is not a docstring.
assert count("def f():\n    if a:\n        'text'") == 6
same = [audit_consolidation_normalize(ast.parse(s).body[0])[0]
        for s in ("def f(a): return a", "def g(b): return b", "def f(a): return -a")]
assert same[0] != same[2]
"#,
    );
}

#[test]
fn python_wrappers_pass_everything_through() {
    Repo::new("wrappers", &[]).check(
        cr#"
def rec(file, line=1, source="s", tokens=100):
    return dict(file=file, line_start=line, line_end=line + 5, name="f", node_hash="h",
                tokens=tokens, source=source)
raw = [rec("p/load_a.py"), rec("p/load_b.py")]
sites = [NS(**r) for r in raw]
[cluster] = audit_consolidation_build(sites)
assert cluster == dict(kind="exact", tokens=100, confidence=0.99, value_score=64, risk="low",
                       disposition="auto", rationale="exact, same-dir", sites=raw), cluster
assert audit_consolidation_suggested_home(sites) == "p/_load.py"
assert audit_consolidation_suggested_home([]) is None
auto = NS(disposition="auto", sites=sites)
assert audit_consolidation_assign([auto, NS(disposition="ignore", sites=[]), auto], 5) == [
    ("C001", 0), ("C002", -1), ("C003", 0)]
for kind, confidence in (("exact", 0.99), ("near", 0.9), ("token", 0.9), ("jscpd", 0.9)):
    found = audit_consolidation_evidence(kind, 100, sites)
    shown = kind if kind != "jscpd" else "token"
    assert found == (confidence, 64 if kind == "exact" else 59, "low", "auto",
                     f"{shown}, same-dir"), found
"#,
    );
}

#[test]
fn abstraction_report_explains_its_coverage() {
    Repo::new("report", &[]).check(
        cr#"
def profile(n, node_hash, operations=2, statements=2):
    return dict(structure=[f"s{i}" for i in range(n)], api=["a"], fields=[], calls=["c"],
                control=[], imports=["i"], schemas=["k"], coarse_shape_hash="shape",
                node_hash=node_hash, semantic={"returns": ["int"]},
                meaningful_operations=operations, body_statements=statements)
rows = [profile(10, "x"), profile(10, "x"), profile(9, "y"),
        profile(10, "z", operations=1), profile(10, "z", statements=1)]
def run(**options):
    out = audit_abstraction_pairs(rows, **options)
    return out["edges"], out["coverage"]
edges, cover = run()
assert [(e["left"], e["right"]) for e in edges] == [(0, 2), (1, 2)], edges
edge = edges[0]
assert edge["evidence_kind"] == "shape" and edge["differences"] == ["normalized_ast"]
assert edge["shared_features"] == 11 and edge["containment"] == 1.0
assert edge["components"]["structure"] == 0.9 and edge["review_only"] is True
want = dict(input_profiles=5, eligible_profiles=3, ineligible_profiles=2, possible_pairs=3,
            candidate_pairs=3, scored_pairs=2, normalized_clone_pairs_excluded=1,
            reported_edges=2, pair_limit_hit=False, candidate_generation_complete=True,
            complete=False, exhaustive=False, recall="unknown", min_similarity=0.8,
            oversized_buckets=0, max_bucket_size=80)
assert {k: cover[k] for k in want} == want, cover
_, cover = run(exhaustive=True)
assert (cover["complete"], cover["recall"]) == (True, "exhaustive_for_eligible_profiles")
_, cover = run(exhaustive=True, max_pairs=1)
assert (cover["complete"], cover["recall"], cover["candidate_generation_complete"]) == (
    False, "unknown", False)
rows = [profile(10, "x")] * 3
_, cover = run(max_bucket_size=2)
assert cover["oversized_buckets"] > 0 and cover["unresolved_oversized_buckets"] > 0
assert not cover["candidate_generation_complete"]
for bad in (dict(min_similarity=1.1), dict(min_similarity=-0.1), dict(min_similarity=float("nan")),
            dict(min_shared_features=0), dict(max_pairs=0), dict(max_bucket_size=1)):
    try:
        run(**bad)
    except ValueError:
        continue
    raise AssertionError(bad)
run(min_similarity=0.0, min_shared_features=1, max_pairs=1)
run(min_similarity=1.0)
try:
    audit_abstraction_pairs([{}])
    raise SystemExit("accepted an empty profile")
except ValueError as error:
    assert "profile missing structure" in str(error)
"#,
    );
}
