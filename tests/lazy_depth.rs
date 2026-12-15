//! How deep a run goes into `lazy` decoders, and what a stopped run reports, as the Raoh
//! Specification's `evaluation.md` asks an implementation to test it.

use raoh::json::prelude::*;
use raoh::json::{Elements, Field, Input, Members, View};
use raoh::{DecodeError, Path, Pointer, Stopped, decoder_fn};
use std::cell::Cell;
use std::ops::ControlFlow;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, LazyLock};

const LIMIT: usize = 128;

/// A decoder of a tree, recursing as one written for real input does: through an object, its
/// `children` field and a list, to a `lazy`. It gives how many levels deep the tree goes, and
/// counts in `built` each decoder its `lazy` builds.
fn tree(built: Arc<AtomicUsize>) -> BoxDecoder<Json, usize> {
    let inner = Arc::clone(&built);
    let children = lazy(move || {
        inner.fetch_add(1, Ordering::Relaxed);
        tree(Arc::clone(&inner))
    });
    object((field("children", children.list()),))
        .map(|(children,)| 1 + children.into_iter().max().unwrap_or(0))
        .boxed()
}

fn node(children: Vec<Value>) -> Value {
    json!({ "children": children })
}

/// A chain of `levels` nodes below the root, built as a value: no JSON reader's bound on nesting
/// is in the way.
fn chain(levels: usize) -> Value {
    let mut tree = node(vec![]);
    for _ in 0..levels {
        tree = node(vec![tree]);
    }
    tree
}

/// The path of the `lazy` at `levels` below the root of a chain.
fn lazy_at(levels: usize) -> Pointer {
    (0..levels).flat_map(|_| ["children", "0"]).collect()
}

fn stop<T: std::fmt::Debug>(result: Result<T, DecodeError>) -> Stopped {
    match result.unwrap_err() {
        DecodeError::Stopped(stop) => stop,
        DecodeError::Issues(issues) => panic!("the run reported issues, not a stop: {issues}"),
    }
}

/// A `lazy` whose decoder is that `lazy` itself: it reads no input, and stops any run it is in.
static ITSELF: LazyLock<BoxDecoder<Json, ()>> = LazyLock::new(|| lazy(|| &*ITSELF).boxed());

fn stops() -> &'static BoxDecoder<Json, ()> {
    &ITSELF
}

fn fails() -> impl Decoder<Json, Output = ()> {
    decoder_fn(|_: &Json, path: &Path<'_>| Err(Issue::new("fails").at(path.to_pointer()).into()))
}

/// A decoder that counts in `runs` each time it runs.
fn counted(runs: &Cell<usize>) -> impl Decoder<Json, Output = ()> + '_ {
    decoder_fn(move |_: &Json, _: &Path<'_>| {
        runs.set(runs.get() + 1);
        Ok(())
    })
}

/// A decoder that does what its input, a string, says: `"fail"` reports an issue, `"stop"` stops
/// the run, and anything else is counted in `runs`.
fn as_told(runs: &Cell<usize>) -> impl Decoder<Json, Output = ()> + '_ {
    decoder_fn(move |input: &Json, path: &Path<'_>| match input.view() {
        View::String("fail") => fails().decode_at(input, path),
        View::String("stop") => stops().decode_at(input, path),
        _ => counted(runs).decode_at(input, path),
    })
}

/// An object that counts in `viewed` each time it is looked at, and in `handed` each member it
/// hands out to a walk over its members.
struct Watched {
    members: Vec<(&'static str, Value)>,
    viewed: Cell<usize>,
    handed: Cell<usize>,
}

impl Watched {
    fn new(members: Vec<(&'static str, Value)>) -> Self {
        Self {
            members,
            viewed: Cell::new(0),
            handed: Cell::new(0),
        }
    }
}

impl Input for Watched {
    fn view(&self) -> View<'_> {
        self.viewed.set(self.viewed.get() + 1);
        View::Object(self)
    }
}

impl Members for Watched {
    fn len(&self) -> usize {
        self.members.len()
    }

    fn member(&self, name: &str) -> Option<&Json> {
        let (_, value) = self.members.iter().find(|(n, _)| *n == name)?;
        Some(value)
    }

    fn try_each(&self, visit: &mut dyn FnMut(&str, &Json) -> ControlFlow<()>) -> ControlFlow<()> {
        for (name, value) in &self.members {
            self.handed.set(self.handed.get() + 1);
            visit(name, value)?;
        }
        ControlFlow::Continue(())
    }
}

#[test]
fn a_tree_as_deep_as_the_limit_is_decoded_and_one_level_deeper_stops_without_building_the_lazy_it_did_not_enter()
 {
    let built = Arc::new(AtomicUsize::new(0));
    let decoder = tree(Arc::clone(&built));
    let stop = stop(decoder.decode(&chain(LIMIT + 1)));
    assert_eq!(stop.limit() as usize, LIMIT);
    assert_eq!(stop.path(), &lazy_at(LIMIT + 1));
    // One decoder for each `lazy` entered, and none for the one the run did not enter.
    assert_eq!(built.load(Ordering::Relaxed), LIMIT);

    // The run that stopped leaves nothing behind for the next.
    assert_eq!(decoder.decode(&chain(LIMIT)), Ok(LIMIT + 1));
}

#[test]
fn a_lazy_that_is_its_own_decoder_stops() {
    let stop = stop(stops().decode(&json!(null)));
    assert!(stop.path().is_root());
    assert_eq!(
        stop.to_string(),
        "a run would go deeper than 128 lazy decoders at the root"
    );

    // The message writes a member name for a log; the path keeps it as it is.
    let name = "a: \nb\\c\u{7f}\u{2028}";
    let stop = self::stop(dict(stops()).decode(&json!({ name: null })));
    assert_eq!(stop.path(), &[name].into_iter().collect::<Pointer>());
    assert_eq!(
        stop.to_string(),
        "a run would go deeper than 128 lazy decoders at /a\\u{3a} \\nb\\\\c\\u{7f}\\u{2028}"
    );
}

#[test]
fn the_depth_one_child_or_candidate_reaches_is_not_carried_to_the_next() {
    let decoder = tree(Arc::default());
    // Each child is the top of a chain as deep as the limit allows below the root.
    let side_by_side = node(vec![chain(LIMIT - 1), chain(LIMIT - 1)]);
    assert_eq!(decoder.decode(&side_by_side), Ok(LIMIT + 1));

    let fails_as_deep = tree(Arc::default()).and_then(|_| Err(Issue::new("deep")));
    let candidates = one_of((fails_as_deep, tree(Arc::default())));
    assert_eq!(candidates.decode(&chain(LIMIT)), Ok(LIMIT + 1));
}

/// A `lazy` entered as deep as a run goes, through `remaining` decoders of its own kind, whose
/// decoder at the bottom decodes a tree as deep as the limit allows with `decode`, from the root.
fn decodes_from_the_root_at_the_limit(remaining: usize) -> BoxDecoder<Json, usize> {
    lazy(move || {
        decoder_fn(move |input: &Json, path: &Path<'_>| {
            if remaining > 1 {
                decodes_from_the_root_at_the_limit(remaining - 1).decode_at(input, path)
            } else {
                tree(Arc::default()).decode(&chain(LIMIT))
            }
        })
    })
    .boxed()
}

#[test]
fn a_decode_from_the_root_inside_a_run_is_a_run_of_its_own() {
    let decoder = decodes_from_the_root_at_the_limit(LIMIT);
    // The decoder holds nothing that a run changes, so a second run goes as the first did.
    for _ in 0..2 {
        assert_eq!(decoder.decode(&json!(null)), Ok(LIMIT + 1));
    }
}

/// An array whose one element is itself: input nested with no end.
struct Endless;

impl Input for Endless {
    fn view(&self) -> View<'_> {
        View::Array(self)
    }
}

impl Elements for Endless {
    fn len(&self) -> usize {
        1
    }

    fn element(&self, index: usize) -> Option<&Json> {
        (index == 0).then_some(self as &Json)
    }
}

#[test]
fn input_nested_with_no_end_stops_the_run_rather_than_overflowing_the_stack() {
    fn nested() -> BoxDecoder<Json, usize> {
        lazy(nested).list().map(|inner| inner.len()).boxed()
    }
    let stop = stop(nested().decode(&Endless));
    assert_eq!(stop.limit() as usize, LIMIT);
    assert_eq!(stop.path(), &(0..=LIMIT).map(|_| "0").collect::<Pointer>());
}

#[test]
fn recover_does_not_replace_a_stop() {
    stop(stops().recover(()).decode(&json!(null)));
}

#[test]
fn recover_with_does_not_hand_a_stop_to_its_function() {
    let runs = Cell::new(0);
    let decoder = stops().recover_with(|_| runs.set(runs.get() + 1));
    stop(decoder.decode(&json!(null)));
    assert_eq!(runs.get(), 0);
}

#[test]
fn one_of_does_not_try_the_candidate_after_a_stop() {
    let runs = Cell::new(0);
    stop(one_of((stops(), counted(&runs))).decode(&json!(null)));
    let candidates: Vec<Box<dyn Decoder<Json, Output = ()> + '_>> =
        vec![Box::new(stops()), Box::new(counted(&runs))];
    stop(one_of(candidates).decode(&json!(null)));
    assert_eq!(runs.get(), 0);
}

#[test]
fn a_tuple_neither_gathers_a_stop_nor_runs_the_parts_after_it() {
    let runs = Cell::new(0);
    stop((fails(), stops(), counted(&runs)).decode(&json!(null)));
    assert_eq!(runs.get(), 0);
}

#[test]
fn an_object_neither_gathers_a_stop_nor_reads_the_fields_after_it() {
    let runs = Cell::new(0);
    let input = json!({"a": "fail", "b": "stop", "c": "run"});
    let fields = (
        field("a", as_told(&runs)),
        field("b", as_told(&runs)),
        field("c", as_told(&runs)),
    );
    stop(object(fields).decode(&input));
    let fields: Vec<Field<_>> = ["a", "b", "c"]
        .into_iter()
        .map(|name| field(name, as_told(&runs)))
        .collect();
    stop(object(fields).decode(&input));
    assert_eq!(runs.get(), 0);
}

#[test]
fn a_strict_decoder_reports_no_unknown_member_after_a_stop() {
    let runs = Cell::new(0);
    let input = json!({"a": "stop", "unknown": 1});
    stop(
        object((field("a", as_told(&runs)),))
            .strict()
            .decode(&input),
    );
    // The run stopped inside, so the strict decoder does not look at the input at all.
    let watched = Watched::new(vec![("a", json!(null)), ("unknown", json!(1))]);
    stop(strict(stops(), ["a"]).decode(&watched));
    assert_eq!(watched.viewed.get(), 0);
}

#[test]
fn a_list_neither_gathers_a_stop_nor_reads_the_elements_after_it() {
    let runs = Cell::new(0);
    stop(
        as_told(&runs)
            .list()
            .decode(&json!(["fail", "stop", "run"])),
    );
    assert_eq!(runs.get(), 0);
}

#[test]
fn a_dict_neither_gathers_a_stop_nor_reads_the_members_after_it() {
    let runs = Cell::new(0);
    let input = Watched::new(vec![
        ("a", json!("fail")),
        ("b", json!("stop")),
        ("c", json!("run")),
    ]);
    stop(dict(as_told(&runs)).decode(&input));
    assert_eq!(runs.get(), 0);
    assert_eq!(input.handed.get(), 2);
}
