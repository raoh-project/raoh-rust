//! What decoding costs grows with the input once, and not with its square.
//!
//! Two kinds of cost are held here. Allocations are counted, which do not vary from run to run: a
//! decoder that reads a number by writing it out first allocates for each element. Time is
//! compared between an input and one eight times its size: a step that grows with the input
//! takes about eight times as long, and one that grows with its square, as a lookup that goes over
//! every member for each member does, about sixty-four times. The bound is set between the two, so
//! that the tests tell the kinds apart without depending on how fast the machine is.

use raoh::json::BoxFieldSet;
use raoh::json::FieldSet;
use raoh::json::StringDecoder;
use raoh::json::prelude::*;
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::time::{Duration, Instant};

struct Counting;

thread_local! {
    static ALLOCATIONS: Cell<usize> = const { Cell::new(0) };
}

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        ALLOCATIONS.with(|n| n.set(n.get() + 1));
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) }
    }
}

#[global_allocator]
static COUNTING: Counting = Counting;

/// How many allocations `f` makes on this thread.
fn allocations(f: impl FnOnce()) -> usize {
    let before = ALLOCATIONS.with(Cell::get);
    f();
    ALLOCATIONS.with(Cell::get) - before
}

fn numbers(n: usize, each: impl Fn(usize) -> String) -> Value {
    let text = format!("[{}]", (0..n).map(each).collect::<Vec<_>>().join(","));
    serde_json::from_str(&text).unwrap()
}

#[test]
fn reading_a_number_allocates_nothing() {
    let ints = numbers(1000, |i| i.to_string());
    let doubles = numbers(1000, |i| format!("{i}.25"));
    // The list's own vector grows a few times; no element allocates.
    let n = allocations(|| {
        i64().list().decode(&ints).unwrap();
    });
    assert!(n <= 20, "{n} allocations for 1000 integers");
    let n = allocations(|| {
        f64().list().decode(&doubles).unwrap();
    });
    assert!(n <= 20, "{n} allocations for 1000 doubles");
}

#[test]
fn reading_numbers_from_text_allocates_nothing_for_each() {
    // A lexeme is held inside its node; only the vectors of the array and the list grow.
    for text in [
        format!(
            "[{}]",
            (0..1000)
                .map(|i| format!("{i}.25"))
                .collect::<Vec<_>>()
                .join(",")
        ),
        format!(
            "[{}]",
            (0..1000)
                .map(|i| format!("-{i}e-3"))
                .collect::<Vec<_>>()
                .join(",")
        ),
    ] {
        let n = allocations(|| {
            from_str(&f64().list(), &text).unwrap();
        });
        assert!(n <= 40, "{n} allocations for 1000 doubles read from text");
    }
}

#[test]
fn matching_a_pattern_again_allocates_nothing() {
    // A matcher is kept between matches, with what it has worked out; one made for each match
    // would allocate its cache every time.
    let code = string().pattern("[a-z]+[0-9]+");
    let input = json!("abcdefghijklmnopqrstuvwxyz0123456789");
    code.decode(&input).unwrap();
    let n = allocations(|| {
        for _ in 0..100 {
            code.decode(&input).unwrap();
        }
    });
    // Each decode gives a String it allocates; the match itself allocates nothing.
    assert!(n <= 100, "{n} allocations for 100 matches");
}

/// The least time of a few runs of `f`, which the machine's other work adds the least to.
fn least(f: impl Fn()) -> Duration {
    (0..5)
        .map(|_| {
            let start = Instant::now();
            f();
            start.elapsed()
        })
        .min()
        .unwrap()
}

/// Fails when `run` on an input built for `8 × n` takes more than 24 times as long as on one for
/// `n`.
fn grows_with_the_input<I>(name: &str, n: usize, build: impl Fn(usize) -> I, run: impl Fn(&I)) {
    let (small, large) = (build(n), build(8 * n));
    let (a, b) = (least(|| run(&small)), least(|| run(&large)));
    let ratio = b.as_secs_f64() / a.as_secs_f64().max(1e-9);
    assert!(ratio < 24.0, "{name}: {a:?} for {n}, {b:?} for {}", 8 * n);
}

/// [`grows_with_the_input`] on both paths of a constraint: inputs it passes and inputs it fails.
/// A failing input is where a constraint builds its evidence, so a cost that grows there and
/// nowhere else is only seen by measuring it. Each input is checked to take the path it is
/// built for, so that the test cannot measure the other path without saying so.
fn both_paths_grow_with_the_input<I>(
    name: &str,
    n: usize,
    passing: impl Fn(usize) -> I,
    failing: impl Fn(usize) -> I,
    decode: impl Fn(&I) -> bool,
) {
    let measure = |path: &str, build: &dyn Fn(usize) -> I, passes: bool| {
        let label = format!("{name}, {path}");
        grows_with_the_input(
            &label,
            n,
            |n| {
                let input = build(n);
                assert_eq!(
                    decode(&input),
                    passes,
                    "{label}: the input for {n} takes the other path"
                );
                input
            },
            |input| {
                std::hint::black_box(decode(input));
            },
        );
    };
    measure("passing", &passing, true);
    measure("failing", &failing, false);
}

fn members(n: usize) -> Value {
    let text = format!(
        "{{{}}}",
        (0..n)
            .map(|i| format!("\"m{i}\":{i}"))
            .collect::<Vec<_>>()
            .join(",")
    );
    serde_json::from_str(&text).unwrap()
}

#[test]
fn strict_decoders_take_time_in_the_members() {
    let nested = strict(strict(object((field("m0", i64()),)), ["m0"]), ["m0"]);
    grows_with_the_input("nested strict", 250, members, |input| {
        let _ = nested.decode(input);
    });
    grows_with_the_input(
        "strict of many names",
        250,
        |n| {
            let known: Vec<String> = (0..n).map(|i| format!("m{i}")).collect();
            (strict(object((field("m0", i64()),)), known), members(n))
        },
        |(decoder, input)| {
            let _ = decoder.decode(input);
        },
    );
}

#[test]
fn objects_read_from_text_take_time_in_their_members() {
    let text = |n: usize| {
        let members: Vec<String> = (0..n).map(|i| format!("\"m{i}\":{i}")).collect();
        format!("{{{}}}", members.join(","))
    };
    // A name written twice is looked for among all the others.
    grows_with_the_input("reading", 250, text, |text| {
        text.parse::<Node>().unwrap();
    });
    // Each field finds its member among all of them.
    grows_with_the_input(
        "finding",
        250,
        |n| {
            let fields: Vec<BoxFieldSet<Option<i64>>> = (0..n)
                .map(|i| optional_field(format!("m{i}"), i64()).boxed())
                .collect();
            (object(fields), text(n).parse::<Node>().unwrap())
        },
        |(decoder, node)| {
            decoder.decode(node).unwrap();
        },
    );
}

#[test]
fn decimal_constraints_take_time_in_their_digits() {
    let number = |text: String| -> Value { serde_json::from_str(&text).unwrap() };
    let multiple = decimal().multiple_of("3".parse().unwrap());
    both_paths_grow_with_the_input(
        "multipleOf",
        2500,
        |n| number("3".repeat(n)),
        |n| number(format!("1{}", "0".repeat(n - 1))),
        |input| multiple.decode(input).is_ok(),
    );
    let bounded = decimal()
        .min("1".parse().unwrap())
        .max("1e100000000".parse().unwrap());
    both_paths_grow_with_the_input(
        "min and max",
        2500,
        |n| number("7".repeat(n)),
        |n| number(format!("-{}", "7".repeat(n))),
        |input| bounded.decode(input).is_ok(),
    );
    let scaled = decimal().scale(2);
    both_paths_grow_with_the_input(
        "scale",
        2500,
        |n| number(format!("{}.25", "7".repeat(n))),
        |n| number(format!("0.{}", "7".repeat(n))),
        |input| scaled.decode(input).is_ok(),
    );
}

#[test]
fn string_constraints_take_time_in_the_characters() {
    let text = |n: usize| -> Value { Value::String("あ".repeat(n)) };
    let with = |decoder: StringDecoder, n: usize| (decoder, text(n));
    let decode = |(decoder, input): &(StringDecoder, Value)| decoder.decode(input).is_ok();
    both_paths_grow_with_the_input(
        "minLength",
        2500,
        |n| with(string().min_length(n), n),
        |n| with(string().min_length(n + 1), n),
        decode,
    );
    both_paths_grow_with_the_input(
        "maxLength",
        2500,
        |n| with(string().max_length(n), n),
        |n| with(string().max_length(n - 1), n),
        decode,
    );
    both_paths_grow_with_the_input(
        "length",
        2500,
        |n| with(string().length(n), n),
        |n| with(string().length(n + 1), n),
        decode,
    );
    let non_blank = string().non_blank();
    both_paths_grow_with_the_input(
        "nonBlank",
        2500,
        |n| Value::String(format!("{}a", " ".repeat(n))),
        |n| Value::String(" ".repeat(n)),
        |input| non_blank.decode(input).is_ok(),
    );
}

#[test]
fn list_constraints_take_time_in_the_elements() {
    let ints = |n: usize| numbers(n, |i| i.to_string());
    let unique = i64().list().unique();
    // A late duplicate, and every element repeated, which gives the most evidence.
    both_paths_grow_with_the_input(
        "unique, one late duplicate",
        250,
        ints,
        |n| {
            numbers(n, |i| {
                if i == n - 1 {
                    "0".to_owned()
                } else {
                    i.to_string()
                }
            })
        },
        |input| unique.decode(input).is_ok(),
    );
    both_paths_grow_with_the_input(
        "unique, every element repeated",
        250,
        ints,
        |n| numbers(n, |i| (i / 2).to_string()),
        |input| unique.decode(input).is_ok(),
    );
    let set = f64().list().to_set();
    grows_with_the_input("to_set", 500, ints, |input| {
        let _ = set.decode(input);
    });
    // Every wanted element missing gives the most evidence.
    both_paths_grow_with_the_input(
        "contains_all",
        250,
        |n| (i64().list().contains_all(0..n as i64), ints(n)),
        |n| (i64().list().contains_all(n as i64..2 * n as i64), ints(n)),
        |(decoder, input)| decoder.decode(input).is_ok(),
    );
}

/// Whether the `i`th element is `i`: each of a list of names `0`, `1`, … found its own value.
fn each_its_own(found: Vec<usize>) -> bool {
    found.into_iter().enumerate().all(|(at, value)| at == value)
}

/// `0`, `1`, … `n - 1`.
fn keys(n: usize) -> Vec<String> {
    (0..n).map(|i| i.to_string()).collect()
}

/// `0`, `1`, … `n - 1`, as JSON strings.
fn names(n: usize) -> Value {
    Value::Array((0..n).map(|i| i.to_string().into()).collect())
}

/// A form that is given a set of values or names when it is built keeps them sorted, finds
/// one by binary search, and checks that no two are the same in one pass over them. A form that
/// looked each one up by going over all of them, or checked each against every one before it,
/// takes time in the square of how many it is given: building it, and decoding a list of as many
/// elements as it is given. Each form below is held to this.
#[test]
fn one_of_takes_time_in_the_log_of_the_allowed_values() {
    let ints = |n: usize| numbers(n, |i| i.to_string());
    grows_with_the_input(
        "i64 one_of",
        250,
        |n| (i64().one_of(0..n as i64).list(), ints(n)),
        |(decoder, input)| assert!(decoder.decode(input).is_ok()),
    );
    grows_with_the_input(
        "f64 one_of",
        250,
        |n| (f64().one_of((0..n).map(|i| i as f64)).list(), ints(n)),
        |(decoder, input)| assert!(decoder.decode(input).is_ok()),
    );
    grows_with_the_input(
        "string one_of",
        250,
        |n| (string().one_of(keys(n)).list(), names(n)),
        |(decoder, input)| assert!(decoder.decode(input).is_ok()),
    );
}

#[test]
fn enum_of_takes_time_in_the_log_of_the_names() {
    grows_with_the_input("building enum_of", 500, keys, |keys| {
        drop(enum_of(
            keys.iter().enumerate().map(|(at, k)| (k.as_str(), at)),
        ));
    });
    grows_with_the_input(
        "enum_of",
        250,
        |n| {
            let keys = keys(n);
            (
                enum_of(keys.iter().enumerate().map(|(at, k)| (k.as_str(), at))).list(),
                names(n),
            )
        },
        // Each name gives its own value: a lookup that found another name would not.
        |(decoder, input)| assert!(each_its_own(decoder.decode(input).unwrap())),
    );
}

#[test]
fn discriminate_takes_time_in_the_log_of_the_variants() {
    let variants = |n: usize| {
        (0..n)
            .map(|i| {
                variant(
                    i.to_string(),
                    object((field("kind", string()),)).map(move |_| i),
                )
            })
            .collect::<Vec<_>>()
    };
    grows_with_the_input("building discriminate", 500, variants, |variants| {
        drop(discriminate("kind", variants.clone()));
    });
    grows_with_the_input(
        "discriminate",
        250,
        |n| {
            let tagged = (0..n).map(|i| serde_json::json!({ "kind": i.to_string() }));
            (
                discriminate("kind", variants(n)).list(),
                Value::Array(tagged.collect()),
            )
        },
        |(decoder, input)| assert!(each_its_own(decoder.decode(input).unwrap())),
    );
}

#[test]
fn building_an_object_encoder_takes_time_in_its_members() {
    grows_with_the_input("building an object encoder", 500, keys, |keys| {
        let mut encoder = raoh::encode::object::<String>();
        for key in keys {
            encoder = encoder.property(key.as_str(), String::clone, raoh::encode::string());
        }
        drop(encoder);
    });
}
