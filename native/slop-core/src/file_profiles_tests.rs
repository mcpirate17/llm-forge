use super::*;
use crate::consolidation::tests::Repo;

#[test]
fn normalized_dump_matches_python_spelling() {
    Python::initialize();
    Python::attach(|py| {
        let ast = py.import("ast").unwrap();
        let tree = ast
            .call_method1("parse", ("value = call(name, enabled=True)\n",))
            .unwrap();
        let mut body = list_items(&tree.getattr("body").unwrap()).unwrap();
        let actual = dump_shape(&body.remove(0)).unwrap();
        assert_eq!(
                actual,
                "Assign([Name('_name', Store())], Call(Name('_name', Load()), [Name('_name', Load())], [keyword('enabled', Constant('<const:bool>'))]))"
            );
    });
}

#[test]
fn shape_dumps_hide_argument_names_but_keep_their_types() {
    Python::initialize();
    Python::attach(|py| {
        let ast = py.import("ast").unwrap();
        let tree = ast.call_method1("parse", ("lambda x: 1",)).unwrap();
        let body = list_items(&tree.getattr("body").unwrap()).unwrap();
        let shape = dump_shape(&body[0]).unwrap();
        assert!(shape.contains("arg('_arg')"), "{shape}");
    });
}

#[test]
fn a_file_profile_lists_what_the_file_defines_and_uses() {
    let source = r#"import os.path, json as j
from a.b import c
from . import local
class Box(Base):
    size = 1
    def get(self, a, /, b, *rest, key, **more):
        self.seen = cls.other + a.plain
        return make(a)(b).run(self.seen)
    async def wait(self): pass
def outer():
    def inner(): pass
    if a: pass
    if b: pass
    for x in y:
        while x: pass
row = {"b": 1, "a": 2, "c": 3, 4: 5, a: 6, **a}
two = {"b": 1, "a": 2}
Point(y=1, x=2, **rest)
Point(x=1)
get()(q=1, p=2)
"#;
    Repo::new("profile", &[("p/a.py", source)]).check(
        cr#"
[p], bad = audit_file_family_profiles([path("p/a.py")], repo)
assert bad == 0
structure = p.pop("structure")
hashes = p.pop("method_hashes")
assert set(hashes) == {"get", "wait"} and all(len(h) == 1 for h in hashes.values())
want = dict(
    file="p/a.py", loc=21, literal_data_only=False,
    classes={"Box"}, function_names={"outer", "inner"}, method_names={"get", "wait"},
    api={"class:Box",
         "method:api-name:get:p3:k1:v1:kw1:a0", "method:api-shape:p3:k1:v1:kw1:a0",
         "method:api-name:wait:p1:k0:v0:kw0:a1", "method:api-shape:p1:k0:v0:kw0:a1",
         "function:api-name:outer:p0:k0:v0:kw0:a0", "function:api-name:inner:p0:k0:v0:kw0:a0",
         "function:api-shape:p0:k0:v0:kw0:a0"},
    fields={"field:seen", "field:other"},
    calls={"call:make", "call:run", "call:Point", "call:get"},
    control={"control:If:1", "control:If:2", "control:For:1", "control:While:1"},
    imports={"import:os", "import:json", "import:a"},
    schemas={"dict:a,b,c", "ctor:Point:x,y", "ctor:?:p,q"},
)
for key, value in want.items():
    assert p.pop(key) == value, key
assert p == {}, p
"#,
    );
}

#[test]
fn structure_counts_paths_and_statement_shapes_up_to_a_cap() {
    Repo::new(
        "structure",
        &[
            ("a.py", "a = 1\nb = 2\nc = 'x'\n"),
            ("b.py", &"a = 1\n".repeat(9)),
        ],
    )
    .check(
        cr#"
import hashlib
[a, b], _ = audit_file_family_profiles([path("a.py"), path("b.py")], repo)
def shape(kind):
    text = f"Assign([Name('_name', Store())], Constant('<const:{kind}>'))"
    return "stmt:" + hashlib.sha1(text.encode()).hexdigest()[:16]
def numbered(name, count):
    return {f"{name}:{i}" for i in range(1, count + 1)}
paths = ["Module>Assign", "Assign>Name", "Assign>Constant", "Name>Store",
         "Module>Assign>Name", "Module>Assign>Constant", "Assign>Name>Store"]
def want(count, statements):
    return set().union(*(numbered("path:" + p, count) for p in paths), *statements)
assert a["structure"] == want(3, [numbered(shape("int"), 2), numbered(shape("str"), 1)])
assert b["structure"] == want(6, [numbered(shape("int"), 4)])
"#,
    );
}

#[test]
fn only_plain_data_files_count_as_literal_data() {
    Repo::new("literal", &[]).check(
            cr#"
def literal(source):
    with open(path_to, "w") as out:
        out.write(source)
    [p], _ = audit_file_family_profiles([path_to], repo)
    return p["literal_data_only"]
import os
os.makedirs(repo, exist_ok=True)
path_to = path("a.py")
for source in ("", "'doc'\nimport a\nfrom b import c\nX = 1\n", "X = Y = [1, (2, {3}), {'a': None}]\n"):
    assert literal(source), source
for source in ("X = a\n", "X = [1, a]\n", "X = f()\n", "a.b = 1\n", "X, Y = 1, 2\n", "1\n",
               "X: int = 1\n", "def f(): pass\n", "X = -1\n"):
    assert not literal(source), source
"#,
        );
}

#[test]
fn method_hashes_ignore_local_names_and_docstrings_only() {
    Repo::new("hashes", &[]).check(
            cr#"
def h(source):
    return audit_consolidation_normalize(ast.parse(source).body[0])[0]
def same(*sources):
    assert len({h(s) for s in sources}) == 1, sources
def differ(*sources):
    assert len({h(s) for s in sources}) == len(sources), sources
same("def f(a, *b, c, **d):\n 'doc'\n return a, b, c, d", "def g(w, *x, y, **z):\n return w, x, y, z")
same("def f():\n for a in x: del a", "def f():\n for b in x: del b")
same("def f():\n try: x()\n except E as a:\n  b = 1\n  a, b", "def f():\n try: x()\n except E as a:\n  c = 1\n  a, c")
same("def f():\n def g():\n  'doc'\n  pass", "def f():\n def g(): pass")
same("def f():\n def a(): pass\n a()", "def f():\n def b(): pass\n b()")
# Which argument is used, outside names, constants, attributes and annotations all matter.
differ("def f(a, b): return a", "def f(a, b): return b", "def f(a, b): return c",
       "def f(a, b): return 1", "def f(a, b): return a.x", "def f(a, b) -> int: return a",
       "async def f(a, b): return a")
# What an imported name refers to must survive, whatever it is called locally.
differ("def f():\n import json\n json.x()", "def f():\n import yaml\n yaml.x()")
# Names written out in one place are written out everywhere, so mixing them up shows.
for a, b in [
    ("def f():\n import a, b.c\n a.x()", "def f():\n import a, b.c\n b.x()"),
    ("def f(v):\n from m import p, q as r\n p(v)", "def f(v):\n from m import p, q as r\n r(v)"),
    ("def f():\n global a, b\n a = 1", "def f():\n global a, b\n b = 1"),
    ("def f():\n try: x()\n except E as a:\n  try: y()\n  except F as b: a = 1",
     "def f():\n try: x()\n except E as a:\n  try: y()\n  except F as b: b = 1"),
    ("def f(a, b): return lambda: a - b", "def f(b, a): return lambda: a - b"),
    ("def f(a, b):\n def g(): return a - b", "def f(b, a):\n def g(): return a - b"),
    ("def f(a, b):\n class C: x = a - b", "def f(b, a):\n class C: x = a - b"),
    # A lambda's parameters are not locals of the function around it.
    ("def f(): return [a, lambda a: 1, lambda b: 1]", "def f(): return [b, lambda a: 1, lambda b: 1]"),
    ("def f(a) -> a: return a", "def f(b) -> a: return b"),
    # Class attributes, inner parameters and methods can be reached by name from outside.
    ("def f(a):\n class C: a = 1\n return C", "def f(b):\n class C: b = 1\n return C"),
    ("def f(a):\n def g(a): pass\n return g", "def f(b):\n def g(b): pass\n return g"),
    ("def f(a):\n class C:\n  def a(): pass\n return C", "def f(b):\n class C:\n  def b(): pass\n return C"),
    ("def f(a): return a, lambda a: 1", "def f(b): return b, lambda a: 1"),
    # Only a docstring may be dropped, not a string opening some other block.
    ("def f():\n if a:\n  'x'\n  b()", "def f():\n if a:\n  b()"),
    ("def f():\n @'x'\n def g(): pass", "def f():\n def g(): pass"),
    # Neither a string that happens to match a local nor a nested annotation is renamed.
    ("def f(a, b): return x(a=1)", "def f(a, b): return x(b=1)"),
]:
    differ(a, b)
# A lambda's own names are left as written.
differ("def f(): return lambda a: a", "def f(): return lambda b: b")
"#,
        );
}

#[test]
fn function_profiles_say_what_each_name_refers_to() {
    let source = r#"import os.path
import json as j
from a import b as c, d
LIMIT = 1
LIMIT = 2
if d:
    late: int = 3
def helper(): pass
@c
def f(x, y=LIMIT, *, z=None) -> int:
    global counter
    import re
    counter = late
    x.done = helper(x + 1)
    try:
        return unknown
    finally:
        x[0] = not y
"#;
    Repo::new("semantic", &[("a.py", source)]).check(
        cr#"
import hashlib
out = audit_consolidation_collect_profiles([path("a.py")], repo, 5)
[p] = [p for p in out[1]]
tree = ast.parse(open(path("a.py")).read())
sha = lambda node: hashlib.sha1(ast.dump(node).encode()).hexdigest()
body = tree.body
s = p["semantic"]
f = body[-1]
assert s["signature"] == [ast.dump(f.args)]
assert s["returns"] == [ast.dump(f.returns)]
assert s["decorators"] == ["[" + ast.dump(f.decorator_list[0]) + "]"]
assert s["defaults"] == sorted(["[" + ast.dump(f.args.defaults[0]) + "]",
                                "[" + ast.dump(f.args.kw_defaults[0]) + "]"])
assert s["callees"] == [ast.dump(ast.parse("helper").body[0].value)]
assert s["literals"] == sorted(ast.dump(ast.Constant(v)) for v in (None, 1, 0))
assert s["import_bindings"] == [ast.dump(f.body[1])]
assert s["operators"] == ["Add", "Not"]
assert s["effects"] == ["Global", "Try", "write:Attribute", "write:Subscript"]
assert s["globals"] == ["LIMIT", "c", "helper", "int", "late", "unknown"]
assert s["global_bindings"] == sorted([
    "LIMIT:" + sha(body[3]), "LIMIT:" + sha(body[4]), "c:" + ast.dump(body[2]),
    "helper:" + sha(body[6]), "int:unresolved", "late:" + sha(body[5].body[0]),
    "unknown:unresolved"])
assert set(s) == {"signature", "returns", "decorators", "defaults", "callees", "literals",
                  "import_bindings", "operators", "effects", "globals", "global_bindings"}
assert p["api"] == ["api-shape:p2:k1:v0:kw0:a0"]
# global, import, two assignments, try; one call, one +, one try.
assert (p["body_statements"], p["meaningful_operations"]) == (5, 3)
"#,
    );
}

#[test]
fn imported_names_resolve_and_reading_is_not_an_effect() {
    let source = "import os.path\ndef f(x):\n    import re, a.b\n    return re, a, x.y, x[0], os\n";
    Repo::new("reads", &[("a.py", source)]).check(
        cr#"
[p] = audit_consolidation_collect_profiles([path("a.py")], repo, 1)[1]
assert p["semantic"].get("effects", []) == []
assert p["semantic"]["globals"] == ["os"]
[binding] = p["semantic"]["global_bindings"]
assert binding.startswith("os:Import("), binding
"#,
    );
}

#[test]
fn long_evidence_is_shortened_but_stays_distinct() {
    let short = "é".repeat(160);
    assert_eq!(compact_evidence(short.clone()), short);
    let long = "é".repeat(161);
    let expected = format!("{}… [sha1:{}]", "é".repeat(120), sha1_hex(&long));
    assert_eq!(compact_evidence(long), expected);
}

#[test]
fn registrations_are_recognised_only_when_unambiguous() {
    Repo::new("register", &[]).check(
            cr#"
import os
os.makedirs(repo, exist_ok=True)
def candidate(source):
    with open(path("r.py"), "w") as out:
        out.write(source)
    found = []
    audit_file_family_profiles([path("r.py")], repo, found)
    assert len(found) < 2
    return found[0] if found else None
source = "'doc'\nimport pkg.sub\nimport lib as l\nfrom m.n import make_x, D as E\ntool = make_x(\n    'a', E.k, name=[-1, l.z])\n"
got = candidate(source)
tree = ast.parse(source)
assign = tree.body[-1]
call = assign.value
assert got == dict(
    file="r.py", name="tool", line_start=5, line_end=6, factory="m.n.make_x",
    factory_expression=ast.dump(call.func),
    import_bindings={"pkg": "pkg", "l": "lib", "make_x": "m.n.make_x", "E": "m.n.D"},
    arguments=[ast.dump(a) for a in call.args],
    keywords=[dict(name="name", value=ast.dump(call.keywords[0].value))],
    assignment=ast.dump(assign), has_deferred_implementation=False,
    binding_resolution="unambiguous_absolute_import_syntax",
    callable_return="unknown", side_effects="unknown"), got
head = "from m import make_x, y\nimport k\n"
for tail, deferred in (
    ("t = make_x()", False), ("t = k.create_it(1)", False), ("t = k.sub.build_it(+1)", False),
    ("t = make_x(lambda a, b=1, *, c, d=y: a())", True), ("t = make_x(z=[lambda: 1])", True),
    ("t = make_x({'a': (1, {y})})", False), ("t = make_x()\n'note'", False),
    ("'note'\nt = make_x()", False),
):
    got = candidate(head + tail)
    assert got and got["has_deferred_implementation"] is deferred, tail
for source in (
    head, head + "t = make_x(\n", head + "_t = make_x()", head + "y = make_x()",
    head + "t = u = make_x()", head + "t.a = make_x()", head + "t = make_x", head + "t = y()",
    head + "t = make_other()", head + "t = make_x()()", head + "t = make_x(other)",
    head + "t = make_x(y())", head + "t = make_x(~1)", head + "t = make_x(-y)",
    head + "t = make_x(*y)", head + "t = make_x(**y)", head + "t = make_x(a=other)",
    head + "t = make_x({**y})", head + "t = make_x([y()])",
    head + "t = make_x(lambda a=other: 1)", head + "t = make_x(lambda *, a=other: 1)",
    head + "t = make_x()\nu = make_x()", head + "f()\nt = make_x()", head + "t = make_x()\nimport z",
    head + "def f(): pass\nt = make_x()", head + "from n import y\nt = make_x()",
    head + "from n import *\nt = make_x()", "from . import make_x\nt = make_x()",
    "from .m import make_x\nt = make_x()",
):
    assert candidate(source) is None, source
"#,
        );
}
