//! The values and names a form is given when it is built and has to tell apart: the allowed
//! values of `one_of`, the names of `enum_of`, the tags of `discriminate`. The Raoh
//! Specification's catalogue requires them to be distinct, so building such a form panics when two
//! are the same; a decoder looks one up for each value it decodes.

use std::cmp::Ordering;
use std::fmt;

/// Values no two of which are the same, sorted, so that one is found by binary search.
///
/// The key each value is told apart by and the order of keys are kept with the values, and every
/// step goes through them: the sort, the check that no two are the same, and the lookup. A lookup
/// that compares otherwise than the sort did, or goes over every value, cannot be written against
/// it. `order` gives `Equal` for two keys exactly when the value model takes them to be the same:
/// then two values that are the same end up side by side, and one pass over the neighbours finds
/// every repeat. `Ord` on integers and strings, and `float_order`, where every NaN is one value and
/// -0 and +0 are two, are such orders.
pub(super) struct Distinct<T, K: ?Sized> {
    sorted: Vec<T>,
    key: fn(&T) -> &K,
    order: fn(&K, &K) -> Ordering,
}

impl<T, K: ?Sized> Distinct<T, K> {
    /// `values` sorted by `key` in `order`.
    ///
    /// # Panics
    ///
    /// When two of `values` have the same key, with what `twice` says of that key.
    #[track_caller]
    pub(super) fn new(
        mut values: Vec<T>,
        key: fn(&T) -> &K,
        order: fn(&K, &K) -> Ordering,
        twice: impl FnOnce(&K) -> String,
    ) -> Self {
        values.sort_by(|a, b| order(key(a), key(b)));
        if let Some(pair) = values
            .windows(2)
            .find(|pair| order(key(&pair[0]), key(&pair[1])).is_eq())
        {
            panic!("{}", twice(key(&pair[0])));
        }
        Distinct {
            sorted: values,
            key,
            order,
        }
    }

    /// The value whose key is `key`.
    pub(super) fn get(&self, key: &K) -> Option<&T> {
        let (by, order) = (self.key, self.order);
        self.sorted
            .binary_search_by(|v| order(by(v), key))
            .ok()
            .map(|at| &self.sorted[at])
    }

    /// The values in the order of their keys.
    pub(super) fn iter(&self) -> std::slice::Iter<'_, T> {
        self.sorted.iter()
    }
}

impl<T: Clone, K: ?Sized> Clone for Distinct<T, K> {
    fn clone(&self) -> Self {
        Distinct {
            sorted: self.sorted.clone(),
            key: self.key,
            order: self.order,
        }
    }
}

/// The values, as a list; how they are compared is left out.
impl<T: fmt::Debug, K: ?Sized> fmt::Debug for Distinct<T, K> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_list().entries(&self.sorted).finish()
    }
}

/// What a `one_of` given `value` twice panics with.
pub(super) fn one_of_twice(value: impl fmt::Display) -> String {
    format!("one_of requires distinct allowed values: {value} is given twice")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ints(values: &[i32]) -> Distinct<i32, i32> {
        Distinct::new(values.to_vec(), |v| v, i32::cmp, |v| format!("{v} twice"))
    }

    #[test]
    fn finds_each_value_and_nothing_else() {
        let set = ints(&[5, -1, 3, 9]);
        assert_eq!(set.iter().copied().collect::<Vec<_>>(), [-1, 3, 5, 9]);
        for v in [-1, 3, 5, 9] {
            assert_eq!(set.get(&v), Some(&v));
        }
        for v in [-2, 0, 4, 10] {
            assert_eq!(set.get(&v), None);
        }
        assert_eq!(ints(&[]).get(&0), None);
    }

    thread_local! {
        static COMPARED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    }

    fn counted(a: &u32, b: &u32) -> Ordering {
        COMPARED.with(|n| n.set(n.get() + 1));
        a.cmp(b)
    }

    fn comparisons(f: impl FnOnce()) -> usize {
        COMPARED.with(|n| n.set(0));
        f();
        COMPARED.with(std::cell::Cell::get)
    }

    /// Building compares about n log n times, and a lookup log n times, in the order kept with
    /// the values: a check of each against every other, or a lookup that goes over them all,
    /// compares about n times as often.
    #[test]
    fn compares_n_log_n_times_to_build_and_log_n_times_to_look_up() {
        const N: u32 = 1024;
        // Reversed, then interleaved, so that the sort has work to do.
        let values: Vec<u32> = (0..N).rev().map(|v| v * 7919 % N).collect();
        let mut set = None;
        let built = comparisons(|| {
            set = Some(Distinct::new(
                values,
                |v| v,
                counted,
                |v| format!("{v} twice"),
            ));
        });
        let set = set.unwrap();
        assert!(
            built <= 2 * 10 * N as usize,
            "{built} comparisons to build {N}"
        );
        for v in [0, N / 3, N - 1, N] {
            let looked = comparisons(|| assert_eq!(set.get(&v).is_some(), v < N));
            assert!(
                looked <= 11,
                "{looked} comparisons to look {v} up among {N}"
            );
        }
    }

    #[test]
    #[should_panic(expected = "3 twice")]
    fn refuses_a_key_given_twice_wherever_it_is() {
        ints(&[3, 1, 2, 3]);
    }

    #[test]
    fn finds_by_key_without_building_one() {
        let named: Distinct<(String, usize), str> = Distinct::new(
            vec![("b".into(), 0), ("a".into(), 1)],
            |(name, _)| name.as_str(),
            str::cmp,
            |name| format!("{name} twice"),
        );
        assert_eq!(named.get("a"), Some(&("a".to_owned(), 1)));
        assert_eq!(named.get("c"), None);
    }
}
