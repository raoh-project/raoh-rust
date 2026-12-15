//! A `Node` can be nested as deeply as a program builds it, deeper than `from_str` reads. Dropping
//! it, cloning it and formatting it with `Debug` take no more stack for a deeper node. Each test
//! runs on a thread whose stack is far smaller than the default, so that an implementation that
//! goes one call deeper for each level cannot pass by fitting into a large stack.

use raoh::DecodeError;
use raoh::json::prelude::*;
use raoh::json::{JsonArray, JsonObject, Node};

const DEEP: usize = 100_000;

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

/// The values the chain under `node` goes through, following the child `next` gives.
fn chain<'a>(mut node: &'a Node, next: impl Fn(&'a Node) -> Option<&'a Node>) -> Vec<&'a Node> {
    let mut seen = vec![node];
    while let Some(inner) = next(node) {
        seen.push(inner);
        node = inner;
    }
    seen
}

/// The child a container nests, of those `nested` builds: the only element or member, or the
/// middle one of three.
fn inner(node: &Node) -> Option<&Node> {
    match node {
        Node::Array(a) if a.len() == 3 => Some(&a[1]),
        Node::Array(a) => a.first(),
        Node::Object(o) => o.get("a"),
        _ => None,
    }
}

/// What `node` holds on its own level: a container below it is written as its kind alone.
fn own_level(node: &Node) -> String {
    let kind = |node: &Node| match node {
        Node::Array(_) => "Array".to_owned(),
        Node::Object(_) => "Object".to_owned(),
        scalar => format!("{scalar:?}"),
    };
    match node {
        Node::Array(a) => format!("[{}]", a.iter().map(kind).collect::<Vec<_>>().join(", ")),
        Node::Object(o) => {
            let members: Vec<String> = o.iter().map(|(n, v)| format!("{n}: {}", kind(v))).collect();
            format!("{{{}}}", members.join(", "))
        }
        scalar => kind(scalar),
    }
}

#[test]
fn a_deep_node_is_dropped() {
    on_a_small_stack(|| {
        for deep in [
            arrays(DEEP),
            objects(DEEP),
            alternating(DEEP),
            with_siblings(DEEP),
        ] {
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
        for (deep, length) in [
            (arrays(DEEP), DEEP + 1),
            (objects(DEEP), DEEP + 1),
            (alternating(DEEP), DEEP + 1),
            (with_siblings(DEEP), DEEP + 1),
        ] {
            let copy = deep.clone();
            let original = chain(&deep, inner);
            let copied = chain(&copy, inner);
            assert_eq!(copied.len(), length);
            for (original, copied) in original.iter().zip(&copied) {
                assert_eq!(own_level(original), own_level(copied));
            }
        }
    });
}

#[test]
fn a_clone_keeps_every_lexeme_name_order_and_lookup() {
    on_a_small_stack(|| {
        let text = r#"{"z": [1.50, -0, 1e400, "s", true, null, {}],
            "m0":0,"m1":1,"m2":2,"m3":3,"m4":4,"m5":5,"m6":6,"m7":7,"m8":8, "a": {"b": [12345678901234567890123456789]}}"#;
        let node: Node = text.parse().unwrap();
        let copy = node.clone();
        assert_eq!(format!("{node:?}"), format!("{copy:?}"));
        let Node::Object(copy) = copy else {
            unreachable!()
        };
        assert!(matches!(copy.get("m8"), Some(Node::Number(l)) if l.as_str() == "8"));
        assert!(copy.get("x").is_none());

        let deep = with_siblings(DEEP);
        let Node::Array(copy) = deep.clone() else {
            unreachable!()
        };
        let levels: Vec<String> = chain(&Node::Array(copy), inner)
            .iter()
            .filter_map(|node| match node {
                Node::Array(a) => match &a[0] {
                    Node::Number(l) => Some(l.to_string()),
                    _ => None,
                },
                _ => None,
            })
            .collect();
        let expected: Vec<String> = (0..DEEP).map(|level| level.to_string()).collect();
        assert_eq!(levels, expected);
    });
}

#[test]
fn a_deep_array_or_object_cloned_on_its_own_is_cloned_whole() {
    on_a_small_stack(|| {
        let Node::Array(deep) = arrays(DEEP) else {
            unreachable!()
        };
        let copy: JsonArray = deep.clone();
        assert_eq!(chain(&Node::Array(copy), inner).len(), DEEP + 1);
        let Node::Object(deep) = objects(DEEP) else {
            unreachable!()
        };
        let copy: JsonObject = deep.clone();
        assert_eq!(chain(&Node::Object(copy), inner).len(), DEEP + 1);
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

        for deep in [
            arrays(DEEP),
            objects(DEEP),
            alternating(DEEP),
            with_siblings(DEEP),
        ] {
            let short = format!("{deep:?}");
            let pretty = format!("{deep:#?}");
            assert!(short.contains(".."), "{short}");
            assert!(pretty.contains(".."));
            assert!(pretty.len() < 100_000, "{} bytes", pretty.len());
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
