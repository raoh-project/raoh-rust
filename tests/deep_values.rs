//! A `Node` nests arrays and objects at most 128 deep, as deeply as `from_str` reads them, and a
//! `MetaValue` nests lists, records and issues at most 256 deep. Building a deeper one fails, so
//! that every operation on one fits a bounded stack, on every target: these tests run each on the
//! deepest values, on a thread with a small stack, and the derived implementations go down them
//! with a call for each level.

use raoh::json::prelude::*;
use raoh::json::{BuildError, JsonArray, JsonObject, Node};
use raoh::{BoxDecoder, DecodeError, Issue, Issues, Limit, MetaValue, lazy};
use std::collections::BTreeMap;
use std::hash::{BuildHasher, RandomState};
use std::panic::{AssertUnwindSafe, catch_unwind};

/// How deeply a node nests.
const NODE: usize = 128;

/// How deeply metadata nests.
const META: usize = 256;

fn on_a_stack_of(kib: usize, test: impl FnOnce() + Send + 'static) {
    std::thread::Builder::new()
        .stack_size(kib * 1024)
        .spawn(test)
        .unwrap()
        .join()
        .unwrap();
}

fn array(elements: Vec<Node>) -> Node {
    Node::Array(JsonArray::new(elements).unwrap())
}

fn object(members: Vec<(&str, Node)>) -> Node {
    let members = members
        .into_iter()
        .map(|(n, v)| (n.to_owned(), v))
        .collect();
    Node::Object(JsonObject::new(members).unwrap())
}

fn number(text: &str) -> Node {
    text.parse().unwrap()
}

/// `levels` containers, each holding the next and what `around` puts beside it, with `null` at the
/// bottom. `around(level, inner)` wraps `inner` in the container of that level.
fn nested(levels: usize, around: impl Fn(usize, Node) -> Node) -> Node {
    (0..levels).fold(Node::Null, |inner, level| around(levels - 1 - level, inner))
}

/// Nodes `levels` deep: arrays, objects, the two in turn, arrays with scalars beside the next
/// level, and objects with containers on both sides of it, three deep at the bottom.
fn nodes(levels: usize) -> [Node; 5] {
    [
        nested(levels, |_, inner| array(vec![inner])),
        nested(levels, |_, inner| object(vec![("a", inner)])),
        nested(levels, |level, inner| {
            if level % 2 == 0 {
                array(vec![inner])
            } else {
                object(vec![("a", inner)])
            }
        }),
        nested(levels, |level, inner| {
            array(vec![
                number(&level.to_string()),
                inner,
                Node::String("s".into()),
            ])
        }),
        nested(levels - 3, |level, inner| {
            let n = || number(&level.to_string());
            object(vec![
                (
                    "left",
                    array(vec![n(), object(vec![("k", array(vec![n()]))])]),
                ),
                ("next", inner),
                (
                    "right",
                    object(vec![("e", array(vec![])), ("o", object(vec![]))]),
                ),
            ])
        }),
    ]
}

/// Whether `a` and `b` are the same value: of the same kind, with the same lexemes and text, the
/// same elements, and the same members in the same order, each of which `get` finds by its name.
fn same(a: &Node, b: &Node) -> Result<(), String> {
    let mut pairs = vec![(a, b, 0)];
    while let Some((a, b, depth)) = pairs.pop() {
        match (a, b) {
            (Node::Null, Node::Null) => {}
            (Node::Bool(x), Node::Bool(y)) if x == y => {}
            (Node::Number(x), Node::Number(y)) if x.as_str() == y.as_str() => {}
            (Node::String(x), Node::String(y)) if x == y => {}
            (Node::Array(x), Node::Array(y)) if x.len() == y.len() => {
                pairs.extend(x.iter().zip(y.iter()).map(|(x, y)| (x, y, depth + 1)));
            }
            (Node::Object(x), Node::Object(y)) if x.len() == y.len() => {
                for ((name, x), (other, y)) in x.iter().zip(y.iter()) {
                    if name != other || !std::ptr::eq(y_get(y_object(b), name), y) {
                        return Err(format!(
                            "{depth} levels down: member {name} against {other}"
                        ));
                    }
                    pairs.push((x, y, depth + 1));
                }
            }
            _ => return Err(format!("{depth} levels down: {a:?} against {b:?}")),
        }
    }
    Ok(())
}

fn y_object(node: &Node) -> &JsonObject {
    let Node::Object(object) = node else {
        unreachable!()
    };
    object
}

fn y_get<'a>(object: &'a JsonObject, name: &str) -> &'a Node {
    object.get(name).expect("a member get finds")
}

#[test]
fn a_node_is_nested_at_most_as_deep_as_from_str_reads() {
    for deepest in nodes(NODE) {
        assert_eq!(deepest.depth(), NODE);
        let refused = match deepest {
            node @ Node::Array(_) => JsonArray::new(vec![node]).err(),
            node => JsonObject::new(vec![("a".to_owned(), node)]).err(),
        };
        assert_eq!(refused, Some(BuildError::TooDeep));
    }
    // An empty array or object is a level too.
    let empty = (1..NODE).fold(Node::Array(JsonArray::default()), |inner, _| {
        array(vec![inner])
    });
    assert_eq!(empty.depth(), NODE);
    assert!(JsonArray::new(vec![empty]).is_err());
    assert!(JsonArray::try_from(vec![Node::Object(JsonObject::default())]).is_ok());

    let read: Node = ("[".repeat(NODE) + &"]".repeat(NODE)).parse().unwrap();
    assert_eq!(read.depth(), NODE);
    assert_eq!(number("1").depth(), 0);
}

#[test]
fn an_object_is_refused_for_a_name_given_twice() {
    let members = vec![("a".to_owned(), Node::Null), ("a".to_owned(), Node::Null)];
    assert_eq!(
        JsonObject::new(members).unwrap_err(),
        BuildError::NameTwice("a".to_owned())
    );
}

#[test]
fn every_operation_on_the_deepest_node_fits_a_small_stack() {
    on_a_stack_of(256, || {
        for node in nodes(NODE) {
            let copy = node.clone();
            same(&node, &copy).unwrap();
            assert!(format!("{node:?}").len() > NODE);
            assert!(format!("{node:#?}").len() > NODE);
            drop(node);
            drop(copy);
        }
    });
}

#[test]
fn debug_writes_the_shape_the_derived_one_wrote() {
    let node: Node = r#"[1.50, "s", true, null, {"a": [], "b": {}}]"#.parse().unwrap();
    assert_eq!(
        format!("{node:?}"),
        r#"Array([Number(1.50), String("s"), Bool(true), Null, Object(JsonObject { members: [("a", Array([])), ("b", Object(JsonObject { members: [], by_name: [] }))], by_name: [] })])"#
    );
    let pretty = format!("{node:#?}");
    assert!(pretty.starts_with("Array(\n    [\n        Number(\n            1.50,\n        ),\n"));
    assert!(pretty.contains("                    (\n                        \"a\",\n"));
}

#[test]
fn an_array_reads_as_its_elements() {
    let array = JsonArray::new(vec![number("1"), number("2")]).unwrap();
    let decoded = i64().list().decode(&Node::Array(array.clone()));
    assert_eq!(decoded, Ok(vec![1, 2]));
    assert_eq!(array.len(), 2);
    assert_eq!(array.into_iter().count(), 2);
    assert!(JsonArray::default().is_empty());
}

/// `get` on an array is the slice's, and gives a node, whether or not `Elements`, whose
/// `element` gives a `Json`, is in scope.
mod with_elements_in_scope {
    use raoh::json::{Elements, JsonArray, Node};

    #[test]
    fn get_on_an_array_gives_a_node() {
        let array = JsonArray::new(vec![Node::Null, Node::Bool(true)]).unwrap();
        let element: Option<&Node> = array.get(1);
        assert!(matches!(element, Some(Node::Bool(true))));
        assert_eq!(array.len(), Elements::len(&array));
        assert!(array.element(1).is_some());
        assert!(array.element(2).is_none());
    }
}

fn list(inner: MetaValue) -> MetaValue {
    MetaValue::List(vec![inner, MetaValue::Bool(true)].into())
}

fn record(inner: MetaValue) -> MetaValue {
    let fields = [("next".to_owned(), inner), ("n".to_owned(), 1.into())];
    MetaValue::Record(BTreeMap::from(fields).into())
}

fn issues(inner: MetaValue) -> MetaValue {
    MetaValue::Issues(Issue::new("deep").with_meta("next", inner).into())
}

/// Issues whose message writes `inner`.
fn written(inner: MetaValue) -> MetaValue {
    MetaValue::Issues(
        Issue::new(raoh::codes::TOO_SHORT)
            .with_meta("min", inner)
            .into(),
    )
}

/// Values `levels` deep, with `bottom` at the bottom: lists alone, records alone, issues alone,
/// issues whose messages write the issues below them, and lists, records and issues in turn.
fn metas(levels: usize, bottom: i64) -> [MetaValue; 5] {
    let nested = |around: &dyn Fn(usize, MetaValue) -> MetaValue| {
        (0..levels).fold(MetaValue::Int(bottom), |inner, level| around(level, inner))
    };
    [
        nested(&|_, inner| list(inner)),
        nested(&|_, inner| record(inner)),
        nested(&|_, inner| issues(inner)),
        nested(&|_, inner| written(inner)),
        nested(&|level, inner| match level % 3 {
            0 => list(inner),
            1 => record(inner),
            _ => issues(inner),
        }),
    ]
}

fn panics(build: impl FnOnce() -> MetaValue) -> bool {
    catch_unwind(AssertUnwindSafe(build)).is_err()
}

#[test]
fn metadata_is_nested_at_most_256_deep() {
    for deepest in metas(META, 0) {
        assert_eq!(deepest.depth(), META);
        let again = deepest.clone();
        assert!(panics(|| list(again)));
        let again = deepest.clone();
        assert!(panics(|| record(again)));
        assert!(panics(|| issues(deepest)));
    }
    let empty = MetaValue::Issues(Issues::new());
    assert_eq!(empty.depth(), 1);
    assert_eq!(MetaValue::Int(1).depth(), 0);
}

/// The stack a thread is spawned with when it says none, which a debug build needs at this depth.
const SPAWNED: usize = 2048;

#[test]
fn every_operation_on_the_deepest_metadata_fits_the_stack_of_a_spawned_thread() {
    on_a_stack_of(SPAWNED, || {
        let hashes = RandomState::new();
        for (value, other) in metas(META, 0).into_iter().zip(metas(META, 1)) {
            let copy = value.clone();
            assert!(copy == value);
            assert!(other != value);
            assert_eq!(hashes.hash_one(&copy), hashes.hash_one(&value));
            assert!(!value.to_string().is_empty());
            assert!(format!("{value:?}").len() > META);
            assert!(format!("{value:#?}").len() > META);
            drop((value, copy, other));
        }
        // An issue holds metadata one level less deep than issues do.
        for value in metas(META - 1, 0) {
            let held = Issues::from(Issue::new("top").with_meta("next", value));
            let text = serde_json::to_string(&held).unwrap();
            assert_eq!(serde_json::to_string(&held.to_json()).unwrap(), text);
        }
    });
}

#[test]
fn display_writes_each_level_of_issues_once() {
    let [_, _, _, messages, _] = metas(3, 0);
    assert_eq!(
        messages.to_string(),
        "[(root): must be at least [(root): must be at least [(root): must be at least 0 \
         characters] characters] characters]"
    );
    // A backslash is written as it is at every level; the escapes of a log are written once.
    let bottom = MetaValue::Issues(Issue::new("x").with_message("a\\b").into());
    let deep = (0..20).fold(bottom, |inner, _| written(inner));
    assert_eq!(deep.to_string().matches('\\').count(), 1);
    let MetaValue::Issues(top) = deep else {
        unreachable!()
    };
    assert_eq!(top.to_string().matches('\\').count(), 2);
}

#[test]
fn a_meta_value_is_written_as_json_with_its_issues() {
    let [.., all] = metas(4, 0);
    let issues = Issues::from(Issue::new("deep").with_meta("next", all));
    assert_eq!(
        serde_json::to_value(&issues).unwrap(),
        serde_json::json!([{
            "path": "",
            "code": "deep",
            "message": "validation failed: deep",
            "meta": {"next": [[{
                "path": "",
                "code": "deep",
                "message": "validation failed: deep",
                "meta": {"next": {"n": 1, "next": [0, true]}}
            }], true]}
        }])
    );
    assert_eq!(serde_json::to_value(&issues).unwrap(), issues.to_json());
}

/// An integer, or a list of what this decodes: each level that fails nests the issues of the
/// level below in a `one_of_failed`, three levels of metadata deeper.
fn ints() -> BoxDecoder<Json, usize> {
    one_of((i64().map(|_| 0), lazy(ints).list().map(|l| l.len()))).boxed()
}

#[test]
fn one_of_stops_the_run_rather_than_nest_metadata_past_the_limit() {
    let input = |levels: usize| {
        (0..levels).fold(serde_json::json!("x"), |inner, _| {
            serde_json::json!([inner])
        })
    };
    // 84 arrays and the string in them fail 85 one_of inside one another: the outermost holds
    // candidates 3 * 85 = 255 deep. One array more would hold them 258 deep.
    let Err(DecodeError::Issues(found)) = ints().decode(&input(84)) else {
        panic!("84 levels fail with issues");
    };
    assert_eq!(found.len(), 1);
    let Err(DecodeError::Stopped(stop)) = ints().decode(&input(85)) else {
        panic!("85 levels stop");
    };
    assert_eq!(stop.exceeded(), Limit::Metadata);
    assert_eq!(stop.limit(), 256);
    // The one_of whose one_of_failed would be too deep is the outermost.
    assert_eq!(stop.path().to_string(), "");
    assert_eq!(
        stop.to_string(),
        "a run would nest the metadata of an issue deeper than 256 at the root"
    );
}

#[test]
fn debug_writes_32_levels_and_dots_below_them() {
    let both = |value: &dyn std::fmt::Debug| (format!("{value:?}"), format!("{value:#?}"));
    for (deepest, shallower) in nodes(NODE).iter().zip(&nodes(40)) {
        assert_eq!(both(deepest), both(shallower));
        assert!(both(deepest).0.contains(".."));
    }
    for (deepest, shallower) in metas(META, 0).iter().zip(&metas(40, 0)) {
        assert_eq!(both(deepest), both(shallower));
        assert!(both(deepest).0.contains(".."));
    }
    let arrays = |levels| (0..levels).fold(Node::Null, |inner, _| array(vec![inner]));
    assert!(!format!("{:?}", arrays(32)).contains(".."));
    assert_eq!(
        format!("{:?}", arrays(33)),
        "Array([".repeat(32) + "Array([..])" + &"])".repeat(32)
    );
}
