use super::*;

/// One interpreter serves every test, and these change its modules: take turns.
fn turn() -> impl Drop {
    static TURN: Mutex<()> = Mutex::new(());
    TURN.lock().unwrap_or_else(PoisonError::into_inner)
}

#[test]
fn numbers_that_are_not_comparable_differ_and_equal_ones_do_not() {
    let _turn = turn();
    Python::initialize();
    Python::attach(|py| {
        let value = |text: &std::ffi::CStr| py.eval(text, None, None).unwrap();
        for (a, b, expected) in [
            (c"1.0", c"float('nan')", f64::INFINITY),
            (c"float('nan')", c"1.0", f64::INFINITY),
            (c"float('nan')", c"float('nan')", 0.0),
            (c"float('inf')", c"float('inf')", 0.0),
            (c"float('inf')", c"float('-inf')", f64::INFINITY),
            (c"[1.0, 2]", c"(1.0, 5)", 3.0),
            (c"[1.0, 2.0]", c"[float('nan'), 2.0]", f64::INFINITY),
            (c"{'a': 1.0}", c"{'a': float('nan')}", f64::INFINITY),
        ] {
            assert_eq!(
                difference(&value(a), &value(b)).unwrap(),
                expected,
                "{a:?} {b:?}"
            );
        }
        for (a, expected) in [
            (c"-3", 3.0),
            (c"[1.0, float('inf'), -2.0]", 2.0),
            (c"{'a': float('nan'), 'b': 4}", 4.0),
        ] {
            assert_eq!(magnitude(&value(a)).unwrap(), expected, "{a:?}");
        }
    });
}

fn run<'py>(py: Python<'py>, code: &std::ffi::CStr) -> Bound<'py, PyDict> {
    let globals = PyDict::new(py);
    py.run(code, Some(&globals), None).unwrap();
    globals
}

#[test]
fn results_of_different_shapes_kinds_or_keys_differ() {
    let _turn = turn();
    Python::initialize();
    Python::attach(|py| {
        let value = |text: &std::ffi::CStr| py.eval(text, None, None).unwrap();
        for (a, b, expected) in [
            (c"[1]", c"[1, 2]", f64::INFINITY),
            (c"[1, 9]", c"[3, 9]", 2.0),
            (c"[1]", c"1", f64::INFINITY),
            (c"1", c"[1]", f64::INFINITY),
            (c"1", c"'1'", f64::INFINITY),
            (c"'a'", c"1", f64::INFINITY),
            (c"'a'", c"'a'", 0.0),
            (c"'a'", c"'b'", f64::INFINITY),
            (c"{'a': 1, 'b': 2}", c"{'b': 5, 'a': 1}", 3.0),
            (c"{'a': 1}", c"{'b': 1}", f64::INFINITY),
        ] {
            let (a, b) = (value(a), value(b));
            assert_eq!(difference(&a, &b).unwrap(), expected, "{a:?} {b:?}");
        }
        // A share of the first result's size; a flag or a name has no size.
        assert_eq!(
            relative(&value(c"[4.0, 1]"), &value(c"[2.0, 1]")).unwrap(),
            0.5
        );
        for sizeless in [c"True", c"'abc'", c"None"] {
            assert_eq!(magnitude(&value(sizeless)).unwrap(), 0.0);
        }
    });
}

#[test]
fn what_a_call_did_to_its_arguments_is_compared() {
    let _turn = turn();
    Python::initialize();
    Python::attach(|py| {
        let scope = run(
            py,
            c"
import copy
class Box:
    def __init__(self):
        self.size = 4.0
        self.name = 'a'
        self.items = [1, {'k': 2.0}]
        self.me = self
        self.by_box = {object(): 1.0}
class Slot:
    __slots__ = ()
def pair(change):
    a = Box()
    b = copy.deepcopy(a)
    exec(change, {'b': b})
    return a, b
",
        );
        let pair = scope.get_item("pair").unwrap().unwrap();
        let measure =
            |a: &Bound<'_, PyAny>, b: &Bound<'_, PyAny>| effect(a, b, &mut HashSet::new()).unwrap();
        for (change, expected) in [
            ("pass", 0.0),
            ("b.size = 3.0", 0.25),
            ("b.name = 'b'", f64::INFINITY),
            ("b.name = b'a'", f64::INFINITY),
            ("b.items[1]['k'] = 1.0", 0.5),
            ("b.items.append(1)", f64::INFINITY),
            ("b.new = 1", f64::INFINITY),
            ("b.size = None", f64::INFINITY),
        ] {
            let both = pair.call1((change,)).unwrap();
            let (a, b) = (both.get_item(0).unwrap(), both.get_item(1).unwrap());
            assert_eq!(measure(&a, &b), expected, "{change}");
        }
        let slot = scope.get_item("Slot").unwrap().unwrap();
        assert_eq!(measure(&slot.call0().unwrap(), &slot.call0().unwrap()), 0.0);
    });
}

#[test]
fn a_copy_is_independent_at_every_level() {
    let _turn = turn();
    Python::initialize();
    Python::attach(|py| {
        let scope = run(
            py,
            c"
inner = [1]
value = [(inner, 2), {'k': inner}]
def same(a, b):
    return a == b and type(a[0]) is tuple and a[0][0] is not b[0][0] and a[1]['k'] is not b[1]['k']
",
        );
        let value = scope.get_item("value").unwrap().unwrap();
        let same = scope.get_item("same").unwrap().unwrap();
        let copy = clone_value(&value).unwrap();
        assert!(same.call1((copy, value)).unwrap().is_truthy().unwrap());
    });
}

#[test]
fn a_function_is_compiled_by_its_full_name_with_or_without_its_decorator() {
    let _turn = turn();
    Python::initialize();
    Python::attach(|py| {
        let module = PyModule::new(py, "compiled").unwrap();
        module.setattr("__file__", "compiled.py").unwrap();
        module
            .setattr(
                "double",
                py.eval(c"lambda f: lambda: 2 * f()", None, None).unwrap(),
            )
            .unwrap();
        let source =
            "def f():\n    return 1\nclass A:\n    @double\n    def f():\n        return 5\n";
        let call = |name: &str, decorated: bool| {
            compile(py, module.as_any(), source, name, decorated)
                .map(|f| f.call0().unwrap().extract::<i64>().unwrap())
        };
        assert_eq!(call("f", true).unwrap(), 1);
        assert_eq!(call("A.f", true).unwrap(), 10);
        assert_eq!(call("A.f", false).unwrap(), 5);
        for (missing, why) in [
            ("A", "not a function"),
            ("A.g", "not found"),
            ("g", "not found"),
        ] {
            let error = call(missing, false).unwrap_err().to_string();
            assert!(error.contains(why), "{error}");
        }
    });
}

#[test]
fn a_function_that_raises_is_an_outcome_but_an_interrupt_is_not() {
    let _turn = turn();
    Python::initialize();
    Python::attach(|py| {
        let scope = run(py, c"def f(e):\n    raise e\n");
        let f = scope.get_item("f").unwrap().unwrap();
        let call = |text: &std::ffi::CStr| {
            let args = PyTuple::new(py, [py.eval(text, None, None).unwrap()]).unwrap();
            invoke(py, &f, args.as_any(), PyDict::new(py).as_any())
        };
        for caught in [c"ValueError()", c"SystemExit()"] {
            assert!(matches!(call(caught).unwrap().outcome, Outcome::Raised(_)));
        }
        assert!(call(c"KeyboardInterrupt()").is_err());
    });
}

#[test]
fn a_recorder_keeps_24_calls_counting_the_ones_it_could_not_copy() {
    let _turn = turn();
    Python::initialize();
    Python::attach(|py| {
        let scope = run(py, c"def f(x, y=0):\n    return y\n");
        let recording = Shared::default();
        let target = scope.get_item("f").unwrap().unwrap().unbind();
        let recorder = Recorder {
            target,
            recording: recording.clone(),
        };
        let recorder = Py::new(py, recorder).unwrap().into_bound(py);
        assert!(recorder
            .getattr("__equivalence_recorder__")
            .unwrap()
            .is_truthy()
            .unwrap());
        let uncopyable = py.eval(c"(i for i in ())", None, None).unwrap();
        let kwargs = PyDict::new(py);
        kwargs.set_item("y", 7).unwrap();
        for call in 0..30 {
            let result = if call < 3 {
                recorder.call((&uncopyable,), Some(&kwargs))
            } else {
                recorder.call((call,), Some(&kwargs))
            };
            assert_eq!(result.unwrap().extract::<i64>().unwrap(), 7);
        }
        let scope = run(
            py,
            c"
import threading
def on_a_thread(f):
    out = []
    thread = threading.Thread(target=lambda: out.append(f(1, y=7)))
    thread.start(); thread.join()
    return out
",
        );
        let elsewhere = scope.get_item("on_a_thread").unwrap().unwrap();
        let result = elsewhere.call1((&recorder,)).unwrap();
        assert_eq!(result.extract::<Vec<i64>>().unwrap(), [7]);
        let recording = lock(&recording);
        assert_eq!((recording.dropped.len(), recording.calls.len()), (3, 21));
        assert!(recording.calls[0].1.bind(py).eq(kwargs).unwrap());
    });
}

#[test]
fn every_kind_of_function_records_inside_its_wrapper_and_is_put_back() {
    let _turn = turn();
    Python::initialize();
    Python::attach(|py| {
        let scope = run(
            py,
            c"
import copy, functools, sys, types
class A:
    def plain(self, x): return x
    @staticmethod
    def static(x): return x
    @classmethod
    def of_class(cls, x): return (cls, x)
    @property
    def size(self): return 3
    @functools.cached_property
    def cached(self): return 4
def free(x): return x
kinds = types.ModuleType('slop_kinds'); kinds.A = A; kinds.free = free
alias = types.ModuleType('slop_alias'); alias.free = free
other = types.ModuleType('slop_other'); other.free = lambda x: -x
for m in (alias, other): sys.modules[m.__name__] = m
def use():
    a = A()
    assert a.plain(1) == 1 and a.static(1) == 1 and A.static(1) == 1
    assert a.of_class(1) == (A, 1) and A.of_class(1) == (A, 1)
    assert a.size == 3 and a.cached == 4
    assert kinds.free(1) == 1 and alias.free(2) == 2 and other.free(3) == -3
copy.copy(A())  # leaves a __slotnames__ on the class, as recording a call will
def state():
    return [dict(vars(A)), kinds.free, alias.free, other.free]
",
        );
        let get = |name: &str| scope.get_item(name).unwrap().unwrap();
        let module = get("kinds");
        let before = get("state").call0().unwrap();
        for (name, calls) in [
            ("A.plain", 1),
            ("A.static", 2),
            ("A.of_class", 2),
            ("A.size", 1),
            ("free", 2),
        ] {
            let (restores, recording) = install(py, &module, name).unwrap();
            get("use")
                .call0()
                .unwrap_or_else(|error| panic!("{name}: {error}"));
            assert_eq!(lock(&recording).calls.len(), calls, "{name}");
            restore_all(py, restores).unwrap();
            let after = get("state").call0().unwrap();
            assert!(after.eq(&before).unwrap(), "{name}: {before} {after}");
        }
        // A second recorder also replaces a first one left in another module.
        let (first, _) = install(py, &module, "free").unwrap();
        let free = get("free");
        module.setattr("free", &free).unwrap();
        let (second, recording) = install(py, &module, "free").unwrap();
        get("use").call0().unwrap();
        assert_eq!(lock(&recording).calls.len(), 2);
        restore_all(py, second).unwrap();
        restore_all(py, first).unwrap();
        assert!(install(py, &module, "A.cached").is_err());
        assert!(get("state").call0().unwrap().eq(&before).unwrap());
        get("use").call0().unwrap();
    });
}

fn cli(py: Python<'_>, arguments: &[&str]) -> PyResult<()> {
    let argv = [&["probe"], arguments].concat();
    py.import("sys")?.setattr("argv", argv)?;
    equivalence_probe_guest_cli(py)
}

#[test]
fn guest_records_nothing_until_the_command_line_makes_sense() {
    let _turn = turn();
    Python::initialize();
    Python::attach(|py| {
        for (arguments, why) in [
            (&[][..], "missing module"),
            (&["m.py", "t.py", "--function"], "missing option value"),
            (&["m.py", "t.py", "--wrong", "x"], "unknown option --wrong"),
            (
                &["m.py", "--function", "f", "--json", "r"],
                "missing tests or function",
            ),
            (
                &["m.py", "t.py", "--json", "r"],
                "missing tests or function",
            ),
            (
                &["m", "t.py", "--function", "f", "--json", "r"],
                "must end in .py",
            ),
            (&["m.py", "t.py", "--function", "f"], "missing report"),
        ] {
            let error = cli(py, arguments).unwrap_err().to_string();
            assert!(error.contains(why), "{arguments:?}: {error}");
        }
        let sys_path = py.import("sys").unwrap().getattr("path").unwrap();
        sys_path
            .call_method1("insert", (0, env!("CARGO_MANIFEST_DIR")))
            .unwrap();
        let folder = "tests/fixtures/equivalence_guest";
        let report = std::env::temp_dir().join(format!("slop-cli-{}.json", std::process::id()));
        cli(
            py,
            &[
                &format!("{folder}/equivalence_guest_fixture.py"),
                "--json",
                report.to_str().unwrap(),
                // A file without tests: pytest runs, and nothing is called.
                &format!("{folder}/equivalence_guest_fixture.py"),
                "--function",
                "inert",
                "--function",
                "hidden",
            ],
        )
        .unwrap();
        let text = std::fs::read_to_string(&report).unwrap();
        std::fs::remove_file(report).unwrap();
        let rows: Vec<serde_json::Value> = serde_json::from_str(&text).unwrap();
        // `hidden` is no longer in its module, which is not a reason to stop.
        for name in ["inert", "hidden"] {
            assert!(rows.iter().any(|r| r["qualname"] == name));
        }
        assert!(rows.iter().all(|r| r["verdict"] == "NOT_EXERCISED"
            && (r["qualname"] == "inert" || r["qualname"] == "hidden")));
    });
}

#[test]
fn guest_records_and_compares_tensors_by_shape_kind_and_value() {
    let _turn = turn();
    Python::initialize();
    Python::attach(|py| {
        let scope = run(
            py,
            c"import torch\nt = torch.tensor\nw = torch.ones(1, requires_grad=True)",
        );
        let value = |text: &std::ffi::CStr| py.eval(text, Some(&scope), None).unwrap();
        for (a, b, expected) in [
            (c"t([4.0, 1.0])", c"t([2.0, 1.0])", 0.5),
            (c"t([1.0])", c"t([1.0, 1.0])", f64::INFINITY),
            (c"t([1.0])", c"t([1.0], dtype=torch.float64)", f64::INFINITY),
            (c"t([])", c"t([])", 0.0),
            (c"t([1])", c"t([2])", f64::INFINITY),
            (c"t([1])", c"t([1])", 0.0),
            (c"t([1.0])", c"[1.0]", f64::INFINITY),
        ] {
            assert_eq!(
                relative(&value(a), &value(b)).unwrap(),
                expected,
                "{a:?} {b:?}"
            );
        }
        // A plain deepcopy refuses a tensor that a calculation produced.
        for nested in [c"[w * 2]", c"(w * 2,)", c"{'a': w * 2}"] {
            assert_eq!(
                relative(&clone_value(&value(nested)).unwrap(), &value(nested)).unwrap(),
                0.0
            );
        }
    });
}

/// Runs the probe over a copy of the fixture module and its tests.
fn probe_fixtures(py: Python<'_>, root: &std::path::Path) -> Vec<serde_json::Value> {
    let fixtures =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/equivalence_guest");
    for name in [
        "equivalence_guest_fixture.py",
        "test_equivalence_guest_fixture.py",
    ] {
        std::fs::copy(fixtures.join(name), root.join(name)).unwrap();
    }
    let sys = py.import("sys").unwrap();
    sys.getattr("path")
        .unwrap()
        .call_method1("insert", (0, root.to_str().unwrap()))
        .unwrap();
    let module = root.join("equivalence_guest_fixture.py");
    let test = root.join("test_equivalence_guest_fixture.py");
    let text = equivalence_probe_guest(
        py,
        module.to_str().unwrap(),
        "equivalence_guest_fixture",
        vec![test.to_str().unwrap().to_string()],
        [
            "load_bearing",
            "inert",
            "Lane.forward",
            "root",
            "share",
            "beside_infinity",
            "Lane.fixed",
            "Lane.made",
            "Lane.floor",
            "Lane.keep",
            "zero_negatives",
            "whole",
            "largest",
            "listed",
            "Scale.forward",
            "consume",
            "refuse",
            "refuse_by_sign",
        ]
        .map(String::from)
        .to_vec(),
        1e-6,
        30.0,
        None,
    )
    .unwrap();
    serde_json::from_str(&text).unwrap()
}

#[test]
fn guest_records_pytest_tensors_and_measures_real_ablations() {
    let _turn = turn();
    Python::initialize();
    let root = std::env::temp_dir().join(format!("forge-equivalence-guest-{}", std::process::id()));
    std::fs::create_dir_all(&root).unwrap();
    Python::attach(|py| {
        let rows = probe_fixtures(py, &root);
        // Without its clamp `root` and `share` give NaN, and `beside_infinity` changes
        // a number that sits next to an infinite one.
        for guarded in [
            "root",
            "share",
            "beside_infinity",
            "Lane.fixed",
            "Lane.made",
            "Lane.floor",
            "Lane.keep",
            "zero_negatives",
            "whole",
        ] {
            assert!(
                rows.iter().any(|r| r["qualname"] == guarded
                    && r["rule"] == "drop_clamp_min"
                    && r["verdict"] == "LIVE"),
                "{guarded}: {rows:?}"
            );
        }
        let verdict = |name: &str, rule: &str| {
            rows.iter()
                .find(|r| r["qualname"] == name && r["rule"] == rule)
                .unwrap_or_else(|| panic!("{name} {rule}: {rows:?}"))
        };
        // Only positive numbers reached these, inside a list, or by keyword; the
        // opposite sign shows the clamp matters.
        for untested in ["largest", "listed"] {
            let row = verdict(untested, "drop_clamp_min");
            assert_eq!(row["verdict"], "REACHABLE_BUT_UNTESTED", "{row}");
        }
        // Whole-number inputs are never scaled, which leaves the module's parameters.
        let row = verdict("Scale.forward", "drop_clamp_max");
        assert_eq!(row["verdict"], "REACHABLE_BUT_UNTESTED", "{row}");
        assert_eq!(row["amplifier"], "params_x1e3", "{row}");
        // The same error both times is no measurement; another error is a difference.
        let row = verdict("refuse", "drop_clamp_min");
        assert_eq!(row["verdict"], "BASELINE_UNUSABLE", "{row}");
        let row = verdict("refuse_by_sign", "drop_clamp_min");
        assert_eq!(row["verdict"], "LIVE", "{row}");
        let row = verdict("consume", "ablate_function_to_none");
        assert_eq!(
            (&row["calls_seen"], &row["verdict"]),
            (&0.into(), &"ARGUMENTS_UNCOPYABLE".into())
        );
        assert!(
            row["detail"].as_str().unwrap().contains("uncopyable"),
            "{row}"
        );
        assert!(rows.iter().any(|r| r["qualname"] == "Lane.forward"
            && r["rule"] == "drop_clamp_min"
            && r["verdict"] == "LIVE"));
        assert!(rows.iter().any(|r| r["qualname"] == "load_bearing"
            && r["rule"] == "drop_clamp_min"
            && r["verdict"] == "LIVE"));
        assert!(rows.iter().any(|r| r["qualname"] == "inert"
            && r["rule"] == "drop_clamp_min"
            && r["verdict"] == "NO_DIFFERENCE_OBSERVED"));
    });
    std::fs::remove_dir_all(root).unwrap();
}

/// Probes a one-function module with `driver` as its only test file.
fn probe_with_driver(py: Python<'_>, name: &str, driver: &str) -> PyResult<String> {
    let root = std::env::temp_dir().join(format!("forge-driver-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&root).unwrap();
    let module = root.join(format!("{name}.py"));
    let test = root.join(format!("test_{name}.py"));
    std::fs::write(&module, "def plain(x):\n    return x + 1\n").unwrap();
    std::fs::write(&test, driver).unwrap();
    let path = py.import("sys").unwrap().getattr("path").unwrap();
    path.call_method1("insert", (0, root.to_str().unwrap()))
        .unwrap();
    let result = equivalence_probe_guest(
        py,
        module.to_str().unwrap(),
        name,
        vec![test.to_str().unwrap().to_owned()],
        vec!["plain".to_owned()],
        1e-6,
        30.0,
        None,
    );
    std::fs::remove_dir_all(root).unwrap();
    result
}

#[test]
fn drivers_that_never_ran_are_an_error_and_a_failing_test_is_not() {
    let _turn = turn();
    Python::initialize();
    Python::attach(|py| {
        let error = probe_with_driver(
            py,
            "driver_import_error",
            "import no_such_module_for_this_test\n\ndef test_it():\n    pass\n",
        )
        .unwrap_err()
        .to_string();
        assert!(
            error.contains("exit code 2") && error.contains("test_driver_import_error.py"),
            "{error}"
        );
        // The assertion fails, but the call before it was recorded.
        let rows = probe_with_driver(
            py,
            "driver_failing_test",
            "from driver_failing_test import plain\n\ndef test_it():\n    assert plain(1) == 0\n",
        )
        .unwrap();
        let rows: Vec<serde_json::Value> = serde_json::from_str(&rows).unwrap();
        assert!(
            !rows.is_empty() && rows.iter().all(|row| row["calls_seen"] == 1),
            "{rows:?}"
        );
    });
}
