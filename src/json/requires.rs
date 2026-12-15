//! The conditions the Raoh Specification's catalogue puts on the arguments of a form, under
//! `requires`, that more than one method checks. A form that breaks one is not a decoder of the
//! language, so the method that would build it panics; the input a decoder is given never meets
//! these checks.

use crate::meta::MetaValue;
use std::cmp::Ordering;

/// `values` in the order `order` gives, when no two of them are the same.
///
/// `order` has to give `Equal` for two values exactly when the value model takes them to be the
/// same: then two values that are the same end up side by side, and looking at each pair of
/// neighbours finds every repeat. Integers and strings with `Ord`, and floats with `float_order`,
/// where every NaN is one value and -0 and +0 are two, are such orders.
///
/// # Panics
///
/// When two of `values` are the same, naming the operation and the value given twice.
#[track_caller]
pub(super) fn sorted_distinct<T: Clone + Into<MetaValue>>(
    operation: &str,
    mut values: Vec<T>,
    order: impl Fn(&T, &T) -> Ordering,
) -> Vec<T> {
    values.sort_by(&order);
    if let Some(pair) = values
        .windows(2)
        .find(|pair| order(&pair[0], &pair[1]).is_eq())
    {
        panic!(
            "{operation} requires distinct allowed values: {} is given twice",
            Into::<MetaValue>::into(pair[0].clone())
        );
    }
    values
}
