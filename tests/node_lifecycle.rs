//! A `Node` can be nested as deeply as a program builds it, deeper than `from_str` reads. Dropping
//! it, cloning it and formatting it with `Debug` take no more stack for a deeper node. Each test
//! runs on a thread whose stack is far smaller than the default, so that an implementation that
//! goes one call deeper for each level cannot pass by fitting into a large stack.

use raoh::DecodeError;
use raoh::json::prelude::*;
use raoh::json::{JsonArray, JsonObject, Node};

const DEEP: usize = 10_000;

fn on_a_small_stack(test: impl FnOnce() + Send + 'static) {
    std::thread::Builder::new()
        .stack_size(256 * 1024)
        .spawn(test)
        .unwrap()
        .join()
        .unwrap();
}

/// `levels` containers, each holding the next and what `around` puts beside it, with `null` at the
/// bottom. `around(level, inner)` wraps `inner` in the container of that level.
fn nested(levels: usize, around: impl Fn(usize, Node) -> Node) -> Node {
    (0..levels).fold(Node::Null, |inner, level| around(levels - 1 - level, inner))
}

fn array(elements: Vec<Node>) -> Node {
    Node::Array(elements.into())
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

fn arrays(levels: usize) -> Node {
    nested(levels, |_, inner| array(vec![inner]))
}

fn objects(levels: usize) -> Node {
    nested(levels, |_, inner| object(vec![("a", inner)]))
}

fn alternating(levels: usize) -> Node {
    nested(levels, |level, inner| {
        if level % 2 == 0 {
            array(vec![inner])
        } else {
            object(vec![("a", inner)])
        }
    })
}

/// Each level an array of a number naming its level, the next level, and a string.
fn with_siblings(levels: usize) -> Node {
    nested(levels, |level, inner| {
        array(vec![
            number(&level.to_string()),
            inner,
            Node::String("s".into()),
        ])
    })
}

/// Each level an object with containers on both sides of the next level, holding what names
/// the level, and an empty array and an empty object: copying or dropping a level has to come
/// back to it for what is after the next level.
fn branching(levels: usize) -> Node {
    nested(levels, |level, inner| {
        let n = || number(&level.to_string());
        object(vec![
            (
                "left",
                array(vec![
                    n(),
                    object(vec![("k", array(vec![n(), Node::String("s".into())]))]),
                ]),
            ),
            ("next", inner),
            (
                "right",
                object(vec![
                    ("m", array(vec![n()])),
                    ("e", array(vec![])),
                    ("o", object(vec![])),
                ]),
            ),
        ])
    })
}

/// Whether `a` and `b` are the same value: of the same kind, with the same lexemes and text, the
/// same elements, and the same members in the same order, each of which `get` finds by its name.
/// Goes over both with a list of its own, so it takes no more stack for a deeper node.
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
                    if name != other || !std::ptr::eq(b_get(b, name), y) {
                        return Err(format!(
                            "{depth} levels down: member {name} against {other}"
                        ));
                    }
                    pairs.push((x, y, depth + 1));
                }
            }
            _ => {
                return Err(format!(
                    "{depth} levels down: {} against {}",
                    kind(a),
                    kind(b)
                ));
            }
        }
    }
    Ok(())
}

/// The member `name` of the object `node`, as `get` finds it.
fn b_get<'a>(node: &'a Node, name: &str) -> &'a Node {
    let Node::Object(object) = node else {
        unreachable!()
    };
    object.get(name).expect("a member get finds")
}

fn kind(node: &Node) -> String {
    match node {
        Node::Array(a) => format!("an array of {}", a.len()),
        Node::Object(o) => format!("an object of {}", o.len()),
        scalar => format!("{scalar:?}"),
    }
}

fn shapes(levels: usize) -> [Node; 5] {
    [
        arrays(levels),
        objects(levels),
        alternating(levels),
        with_siblings(levels),
        branching(levels),
    ]
}

/// How many levels `branching` goes in [`deep_shapes`]. It is there for the containers beside
/// the next level, which a copy or a drop has to come back for, and the levels below the first
/// few dozen, which are copied and dropped otherwise than those above them; the other shapes,
/// [`DEEP`] levels, are there for the stack.
const BRANCHING: usize = 1_000;

fn deep_shapes() -> [Node; 5] {
    [
        arrays(DEEP),
        objects(DEEP),
        alternating(DEEP),
        with_siblings(DEEP),
        branching(BRANCHING),
    ]
}

#[test]
fn a_deep_node_is_dropped() {
    on_a_small_stack(|| {
        for deep in deep_shapes() {
            drop(deep);
        }
        let Node::Object(deep) = objects(DEEP) else {
            unreachable!()
        };
        drop(deep);
        let Node::Array(deep) = arrays(DEEP) else {
            unreachable!()
        };
        drop(deep.into_iter());
    });
}

#[test]
fn a_deep_value_in_an_object_refused_for_a_name_given_twice_is_dropped() {
    on_a_small_stack(|| {
        let members = vec![("a".to_owned(), arrays(DEEP)), ("a".to_owned(), Node::Null)];
        assert_eq!(JsonObject::new(members).unwrap_err(), "a");
    });
}

#[test]
fn input_a_run_stopped_in_is_dropped_after_it() {
    on_a_small_stack(|| {
        fn lists() -> BoxDecoder<Json, usize> {
            lazy(lists).list().map(|inner| inner.len()).boxed()
        }
        let input = arrays(DEEP);
        assert!(matches!(
            lists().decode(&input),
            Err(DecodeError::Stopped(_))
        ));
        drop(input);
    });
}

#[test]
fn a_deep_node_is_cloned_whole() {
    on_a_small_stack(|| {
        for deep in deep_shapes() {
            same(&deep, &deep.clone()).unwrap();
        }
    });
}

#[test]
fn same_tells_a_node_from_one_that_differs_deep_inside() {
    on_a_small_stack(|| {
        let deeper = |change: Node| {
            nested(DEEP, |level, inner| match level {
                l if l == DEEP - 1 => object(vec![("k", change.clone())]),
                _ => array(vec![inner, array(vec![])]),
            })
        };
        same(&deeper(number("1.0")), &deeper(number("1.0"))).unwrap();
        assert!(same(&deeper(number("1.0")), &deeper(number("1"))).is_err());
        assert!(same(&deeper(array(vec![])), &deeper(object(vec![]))).is_err());
        assert!(same(&branching(3), &branching(4)).is_err());
    });
}

#[test]
fn a_clone_keeps_every_lexeme_name_order_and_lookup() {
    on_a_small_stack(|| {
        let text = r#"{"z": [1.50, -0, 1e400, "s", true, null, {}],
            "m0":0,"m1":1,"m2":2,"m3":3,"m4":4,"m5":5,"m6":6,"m7":7,"m8":8, "a": {"b": [12345678901234567890123456789]}}"#;
        let node: Node = text.parse().unwrap();
        let copy = node.clone();
        same(&node, &copy).unwrap();
        let Node::Object(copy) = copy else {
            unreachable!()
        };
        assert!(matches!(copy.get("m8"), Some(Node::Number(l)) if l.as_str() == "8"));
        assert!(copy.get("x").is_none());
    });
}

#[test]
fn a_deep_array_or_object_cloned_on_its_own_is_cloned_whole() {
    on_a_small_stack(|| {
        let Node::Array(deep) = arrays(DEEP) else {
            unreachable!()
        };
        let copy: JsonArray = deep.clone();
        same(&Node::Array(deep), &Node::Array(copy)).unwrap();
        let Node::Object(deep) = branching(BRANCHING) else {
            unreachable!()
        };
        let copy: JsonObject = deep.clone();
        same(&Node::Object(deep), &Node::Object(copy)).unwrap();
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
fn debug_writes_32_levels_and_dots_below_them() {
    on_a_small_stack(|| {
        let shown = |node: &Node| format!("{node:?}");
        let full = shown(&arrays(32));
        assert_eq!(full, "Array([".repeat(32) + "Null" + &"])".repeat(32));
        let cut = shown(&arrays(33));
        assert_eq!(cut, "Array([".repeat(32) + "Array([..])" + &"])".repeat(32));
        assert_eq!(
            shown(&objects(33)),
            "Object(JsonObject { members: [(\"a\", ".repeat(32)
                + "Object(JsonObject { .. })"
                + &")], by_name: [] })".repeat(32)
        );
        // Below the levels written, an empty array or object is written whole.
        let empty_below = nested(32, |level, inner| match level {
            31 => array(vec![array(vec![])]),
            _ => array(vec![inner]),
        });
        assert!(shown(&empty_below).ends_with(&("Array([])".to_owned() + &"])".repeat(32))));

        // What is written of a node stops growing 32 levels down, however deep it goes.
        for (deep, shallower) in deep_shapes().iter().zip(shapes(40).iter()) {
            assert_eq!(format!("{deep:?}"), format!("{shallower:?}"));
            assert_eq!(format!("{deep:#?}"), format!("{shallower:#?}"));
            assert!(format!("{deep:?}").contains(".."));
        }
        let Node::Array(deep) = arrays(DEEP) else {
            unreachable!()
        };
        assert!(format!("{deep:?}").contains("[..]"));
        let Node::Object(deep) = objects(DEEP) else {
            unreachable!()
        };
        assert!(format!("{deep:?}").contains("JsonObject { .. }"));
    });
}

#[test]
fn an_array_reads_as_its_elements() {
    let array: JsonArray = vec![number("1"), number("2")].into();
    let decoded = i64().list().decode(&Node::Array(array.clone()));
    assert_eq!(decoded, Ok(vec![1, 2]));
    let collected: JsonArray = array.iter().cloned().collect();
    assert_eq!(collected.as_slice().len(), 2);
    assert!(JsonArray::default().is_empty());
}

/// `get` on an array gives a node whether or not `Elements`, whose `get` gives a `Json`, is in
/// scope.
mod with_elements_in_scope {
    use raoh::json::{Elements, JsonArray, Node};

    #[test]
    fn get_on_an_array_gives_a_node() {
        let array: JsonArray = vec![Node::Bool(true)].into();
        let element: Option<&Node> = array.get(0);
        assert!(matches!(element, Some(Node::Bool(true))));
        let len: usize = array.len();
        assert_eq!(len, Elements::len(&array));
        assert!(Elements::get(&array, 1).is_none());
    }
}
