//! The conditions the Raoh Specification's catalogue puts on arguments under `requires` are
//! checked when a decoder is built, by the order and sameness the operation itself uses. These
//! never decode anything: a check moved to decoding would let the build pass and fail here.

use raoh::json::prelude::*;
use raoh::{Date, DateTime, Decimal, Instant, OffsetDateTime, Time};
use std::ops::RangeInclusive;
use std::panic::{AssertUnwindSafe, catch_unwind};

/// The message `build` panics with, or `None` when it builds.
fn refusal(build: impl FnOnce()) -> Option<String> {
    let payload = catch_unwind(AssertUnwindSafe(build)).err()?;
    Some(
        payload
            .downcast_ref::<String>()
            .cloned()
            .or_else(|| payload.downcast_ref::<&str>().map(|s| (*s).to_owned()))
            .unwrap_or_default(),
    )
}

#[track_caller]
fn refused(build: impl FnOnce(), condition: &str) {
    match refusal(build) {
        Some(message) => assert!(message.contains(condition), "{message}"),
        None => panic!("built, though it breaks {condition}"),
    }
}

#[track_caller]
fn built(build: impl FnOnce()) {
    if let Some(message) = refusal(build) {
        panic!("refused: {message}");
    }
}

fn reversed<T>(start: T, end: T) -> RangeInclusive<T> {
    RangeInclusive::new(start, end)
}

fn dec(text: &str) -> Decimal {
    text.parse().unwrap()
}

const ORDERED: &str = "requires ordered bounds";
const DISTINCT: &str = "requires distinct allowed values";

#[test]
fn integer_range_bounds_are_ordered() {
    refused(|| drop(i32().range(reversed(5, 1))), ORDERED);
    refused(|| drop(i64().range(reversed(0, -1))), ORDERED);
    refused(|| drop(u32().range(reversed(1, 0))), ORDERED);
    refused(|| drop(u64().range(reversed(u64::MAX, 0))), ORDERED);
    built(|| drop(i32().range(3..=3)));
    built(|| drop(i64().range(-5..=5)));
}

#[test]
fn float_range_bounds_are_ordered_in_the_float_order() {
    refused(|| drop(f64().range(reversed(2.0, 1.0))), ORDERED);
    refused(|| drop(f32().range(reversed(2.0, 1.0))), ORDERED);
    // -0 is below +0.
    built(|| drop(f64().range(-0.0..=0.0)));
    refused(|| drop(f64().range(reversed(0.0, -0.0))), ORDERED);
    refused(|| drop(f32().range(reversed(0.0, -0.0))), ORDERED);
    // NaN is above everything, and one value.
    built(|| drop(f64().range(1.0..=f64::NAN)));
    built(|| drop(f64().range(f64::INFINITY..=f64::NAN)));
    refused(|| drop(f64().range(reversed(f64::NAN, 1.0))), ORDERED);
    refused(
        || drop(f32().range(reversed(f32::NAN, f32::INFINITY))),
        ORDERED,
    );
    built(|| drop(f64().range(f64::NAN..=-f64::NAN)));
    built(|| drop(f32().range(f32::NAN..=f32::NAN)));
}

#[test]
fn decimal_range_bounds_are_ordered_by_number_not_scale() {
    refused(|| drop(decimal().range(dec("2")..=dec("1.5"))), ORDERED);
    refused(
        || drop(decimal().range(dec("0.001")..=dec("-0.001"))),
        ORDERED,
    );
    built(|| drop(decimal().range(dec("1.00")..=dec("1.0"))));
    built(|| drop(decimal().range(dec("1.0")..=dec("1.00"))));
    built(|| drop(decimal().range(dec("-0")..=dec("0.00"))));
}

#[test]
fn between_bounds_are_ordered_chronologically() {
    let date = |s: &str| s.parse::<Date>().unwrap();
    refused(
        || {
            drop(
                string()
                    .date()
                    .between(date("2024-01-02"), date("2024-01-01")),
            )
        },
        "requires ordered bounds",
    );
    built(|| {
        drop(
            string()
                .date()
                .between(date("2024-01-01"), date("2024-01-01")),
        )
    });

    let time = |s: &str| s.parse::<Time>().unwrap();
    refused(
        || {
            drop(
                string()
                    .time()
                    .between(time("10:00:00"), time("09:59:59.999")),
            )
        },
        ORDERED,
    );

    let local = |s: &str| s.parse::<DateTime>().unwrap();
    refused(
        || {
            drop(
                string()
                    .date_time()
                    .between(local("2024-01-01T00:00:01"), local("2024-01-01T00:00:00")),
            )
        },
        ORDERED,
    );

    let instant = |s: &str| s.parse::<Instant>().unwrap();
    refused(
        || {
            drop(string().instant().between(
                instant("2024-01-01T00:00:00Z"),
                instant("2023-12-31T23:59:59Z"),
            ))
        },
        ORDERED,
    );

    // Offset date-times are ordered by instant alone: 10:00+02:00 is 08:00Z, before 09:00Z,
    // though its local time is later; and two offsets of one instant are in order either way.
    let offset = |s: &str| s.parse::<OffsetDateTime>().unwrap();
    built(|| {
        drop(string().offset_date_time().between(
            offset("2024-01-01T10:00:00+02:00"),
            offset("2024-01-01T09:00:00Z"),
        ))
    });
    refused(
        || {
            drop(string().offset_date_time().between(
                offset("2024-01-01T09:00:00Z"),
                offset("2024-01-01T10:00:00+02:00"),
            ))
        },
        ORDERED,
    );
    built(|| {
        drop(string().offset_date_time().between(
            offset("2024-01-01T09:00:00Z"),
            offset("2024-01-01T10:00:00+01:00"),
        ))
    });
    built(|| {
        drop(string().offset_date_time().between(
            offset("2024-01-01T10:00:00+01:00"),
            offset("2024-01-01T09:00:00Z"),
        ))
    });
}

#[test]
fn integer_and_string_one_of_values_are_distinct() {
    refused(|| drop(i32().one_of([1, 1])), DISTINCT);
    refused(|| drop(i64().one_of([1, 2, 1])), DISTINCT);
    refused(|| drop(u64().one_of([7, 3, 7])), DISTINCT);
    refused(|| drop(string().one_of(["a", "b", "a"])), DISTINCT);
    built(|| drop(string().one_of(["a", "A"])));
    built(|| drop(i32().one_of([3, 1, 2])));
    built(|| drop(i32().one_of([])));
    built(|| drop(string().one_of(Vec::<String>::new())));
}

#[test]
fn float_one_of_values_are_distinct_as_the_value_model_compares_them() {
    built(|| drop(f64().one_of([-0.0, 0.0])));
    built(|| drop(f32().one_of([0.0, -0.0])));
    refused(|| drop(f64().one_of([-0.0, -0.0])), DISTINCT);
    refused(|| drop(f64().one_of([f64::NAN, f64::NAN])), DISTINCT);
    // Every NaN is the same value, whatever its sign or payload.
    let other_nan = f64::from_bits(f64::NAN.to_bits() | 1);
    assert!(other_nan.is_nan());
    refused(|| drop(f64().one_of([f64::NAN, 1.0, other_nan])), DISTINCT);
    refused(|| drop(f32().one_of([f32::NAN, -f32::NAN])), DISTINCT);
    built(|| drop(f64().one_of([f64::NAN, f64::INFINITY, 0.0])));
}

#[test]
fn one_of_still_lists_the_allowed_values_in_order() {
    let issues = i32()
        .one_of([3, 1, 2])
        .decode(&json!(5))
        .unwrap_err()
        .into_issues()
        .unwrap();
    let issue = issues.iter().next().unwrap();
    assert_eq!(
        issue.meta()["allowed"],
        raoh::MetaValue::from(vec![1, 2, 3])
    );
}

#[test]
fn contains_all_elements_are_nonempty_but_may_repeat() {
    refused(
        || drop(i64().list().contains_all([])),
        "requires nonempty elements",
    );
    refused(
        || drop(string().list().contains_all(Vec::<String>::new())),
        "requires nonempty elements",
    );
    built(|| drop(i64().list().contains_all([1, 1])));
    let issues = i64()
        .list()
        .contains_all([1])
        .decode(&json!([]))
        .unwrap_err()
        .into_issues()
        .unwrap();
    assert_eq!(issues.iter().next().unwrap().code(), "missing_elements");
}

#[test]
fn multiple_of_divisor_is_numerically_nonzero() {
    refused(|| drop(i32().multiple_of(0)), "divisor must not be zero");
    refused(
        || drop(decimal().multiple_of(dec("0.00"))),
        "divisor must not be zero",
    );
    refused(
        || drop(decimal().multiple_of(dec("-0"))),
        "divisor must not be zero",
    );
    built(|| drop(i64().multiple_of(-3)));
    built(|| drop(decimal().multiple_of(dec("-0.5"))));
}
