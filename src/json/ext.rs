use super::steps::Steps;
use super::unexpected;
use super::{Json, View};
use crate::combinator::Map;
use crate::decoder::Decoder;
use crate::error::{DecodeError, gather};
use crate::issue::{Issue, Issues};
use crate::meta::MetaValue;
use crate::path::Path;
use crate::value::same::{ByValue, Same, Set};
use crate::{codes, message_keys};
use std::collections::HashSet;

/// What every decoder over a JSON value can also do.
pub trait JsonDecoderExt: Decoder<Json> + Sized {
    /// A decoder that gives `None` for `null` and `Some` of this decoder's output otherwise.
    ///
    /// A missing member is not `null`: it is still handed to this decoder, which reports it as
    /// `required`. To accept a member that may be left out, use
    /// [`optional_field`](super::optional_field).
    fn nullable(self) -> Nullable<Self> {
        Nullable(self)
    }

    /// A decoder of a JSON array whose every element this decoder reads.
    ///
    /// Missing or `null` is `required`; any other type is `type_mismatch`. The issues of every
    /// element are reported, each under its index. A run that stops in an element stays stopped:
    /// the elements after it are not read.
    fn list(self) -> ListDecoder<Self> {
        ListDecoder {
            element: self,
            steps: Steps::default(),
        }
    }
}

impl<D: Decoder<Json>> JsonDecoderExt for D {}

/// The decoder [`JsonDecoderExt::nullable`] returns.
#[derive(Clone, Copy, Debug)]
pub struct Nullable<D>(D);

impl<D: Decoder<Json>> Decoder<Json> for Nullable<D> {
    type Output = Option<D::Output>;

    fn decode_at(&self, input: &Json, path: &Path<'_>) -> Result<Self::Output, DecodeError> {
        if matches!(input.view(), View::Null) {
            Ok(None)
        } else {
            self.0.decode_at(input, path).map(Some)
        }
    }
}

/// The decoder [`JsonDecoderExt::list`] returns.
///
/// Constraints on the whole list run once every element has decoded, in the order they are
/// written, and the first to fail is the one reported. Those that compare elements, `unique`,
/// `contains` and `contains_all`, compare them as the value model of the Raoh Specification
/// does, through [`MetaValue`]: for floats +0 and -0 differ and NaN is NaN, and decimals of
/// different scales differ.
pub struct ListDecoder<D: Decoder<Json>> {
    element: D,
    steps: Steps<Vec<D::Output>>,
}

impl<D: Decoder<Json> + Clone> Clone for ListDecoder<D> {
    fn clone(&self) -> Self {
        Self {
            element: self.element.clone(),
            steps: self.steps.clone(),
        }
    }
}

impl<D: Decoder<Json> + std::fmt::Debug> std::fmt::Debug for ListDecoder<D> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ListDecoder")
            .field("element", &self.element)
            .field("steps", &self.steps)
            .finish()
    }
}

impl<D: Decoder<Json>> Decoder<Json> for ListDecoder<D> {
    type Output = Vec<D::Output>;

    fn decode_at(&self, input: &Json, path: &Path<'_>) -> Result<Self::Output, DecodeError> {
        let View::Array(items) = input.view() else {
            return Err(self
                .steps
                .base_issue(unexpected(path, "array", input))
                .into());
        };
        let mut values = Vec::with_capacity(items.len());
        let mut issues = Issues::new();
        for i in 0..items.len() {
            let item = items.at(i);
            if let Some(value) = gather(&mut issues, self.element.decode_at(item, &path.index(i)))?
            {
                values.push(value);
            }
        }
        if !issues.is_empty() {
            return Err(issues.into());
        }
        Ok(self.steps.run(values, path)?)
    }
}

impl<D: Decoder<Json>> ListDecoder<D>
where
    D::Output: 'static,
{
    /// Gives the most recent constraint written before this, or the type check when there is
    /// none, a custom message that every language shows as written.
    pub fn message(mut self, message: impl Into<String>) -> Self {
        self.steps.set_message(message.into());
        self
    }

    /// Requires at least one element: `too_small` with `min` 1 and `actual` 0.
    pub fn non_empty(mut self) -> Self {
        self.steps
            .constraint(|items| items.is_empty().then(non_empty_issue));
        self
    }

    /// Requires at least `n` elements: `too_small` with `min` and `actual`.
    pub fn min_size(mut self, n: usize) -> Self {
        self.steps.constraint(move |items| {
            let actual = items.len();
            (actual < n).then(|| min_size_issue(n, actual))
        });
        self
    }

    /// Allows at most `n` elements: `too_big` with `max` and `actual`.
    pub fn max_size(mut self, n: usize) -> Self {
        self.steps.constraint(move |items| {
            let actual = items.len();
            (actual > n).then(|| max_size_issue(n, actual))
        });
        self
    }

    /// Requires exactly `n` elements: `invalid_size` with `expected` and `actual`.
    pub fn size(mut self, n: usize) -> Self {
        self.steps.constraint(move |items| {
            let actual = items.len();
            (actual != n).then(|| size_issue(n, actual))
        });
        self
    }

    /// Requires no element to occur twice, by [`Same`]: `duplicate_element` with `duplicates`,
    /// which lists each repeated element once, ordered by where it first became a duplicate, its
    /// second occurrence: `[1, 2, 2, 1]` lists 2 before 1.
    pub fn unique(mut self) -> Self
    where
        D::Output: Same + Clone + Into<MetaValue>,
    {
        self.steps.constraint(|items| {
            let mut seen = HashSet::with_capacity(items.len());
            let mut repeated = HashSet::new();
            let mut duplicates: Vec<MetaValue> = Vec::new();
            for item in items {
                if !seen.insert(ByValue(item)) && repeated.insert(ByValue(item)) {
                    duplicates.push(item.clone().into());
                }
            }
            (!duplicates.is_empty())
                .then(|| Issue::new(codes::DUPLICATE_ELEMENT).with_meta("duplicates", duplicates))
        });
        self
    }

    /// Requires an element the same as `element`, by [`Same`]: `missing_element` with
    /// `expected`.
    pub fn contains(mut self, element: D::Output) -> Self
    where
        D::Output: Same + Clone + Into<MetaValue> + Send + Sync,
    {
        let expected: MetaValue = element.clone().into();
        self.steps.constraint(move |items| {
            (!items.iter().any(|item| item.same(&element)))
                .then(|| Issue::new(codes::MISSING_ELEMENT).with_meta("expected", expected.clone()))
        });
        self
    }

    /// Requires every one of `elements` to occur, by [`Same`]: `missing_elements` with
    /// `expected`, the elements as given, and `missing`, in the order given, each given element
    /// that does not occur, as many times as it was given.
    ///
    /// # Panics
    ///
    /// When `elements` is empty. An element given twice is not refused.
    #[track_caller]
    pub fn contains_all(mut self, elements: impl IntoIterator<Item = D::Output>) -> Self
    where
        D::Output: Same + Clone + Into<MetaValue> + Send + Sync,
    {
        let wanted: Vec<D::Output> = elements.into_iter().collect();
        assert!(
            !wanted.is_empty(),
            "contains_all requires nonempty elements: none is given"
        );
        let expected: Vec<MetaValue> = wanted.iter().cloned().map(Into::into).collect();
        self.steps.constraint(move |items| {
            let present: HashSet<ByValue<&D::Output>> = items.iter().map(ByValue).collect();
            let missing: Vec<MetaValue> = wanted
                .iter()
                .filter(|e| !present.contains(&ByValue(*e)))
                .cloned()
                .map(Into::into)
                .collect();
            (!missing.is_empty()).then(|| {
                Issue::new(codes::MISSING_ELEMENTS)
                    .with_meta("expected", expected.clone())
                    .with_meta("missing", missing)
            })
        });
        self
    }

    /// A decoder of the [`Set`] of the elements, each once by [`Same`], in the order each first
    /// occurs. Any element type with sameness has one, floats included, where -0 and +0 are two
    /// elements and every NaN one.
    ///
    /// ```
    /// use raoh::json::prelude::*;
    ///
    /// assert_eq!(from_str(&f64().list().to_set(), "[0.0, -0, 0]").unwrap().len(), 2);
    /// ```
    pub fn to_set(self) -> ToSet<D>
    where
        D::Output: Same,
    {
        self.map(collect_set as fn(Vec<D::Output>) -> Set<D::Output>)
    }
}

/// The decoder [`ListDecoder::to_set`] returns.
pub type ToSet<D> = Map<ListDecoder<D>, fn(Vec<Element<D>>) -> Set<Element<D>>>;

type Element<D> = <D as Decoder<Json>>::Output;

fn collect_set<T: Same>(items: Vec<T>) -> Set<T> {
    items.into_iter().collect()
}

pub(crate) fn non_empty_issue() -> Issue {
    Issue::new(codes::TOO_SMALL)
        .with_message_key(message_keys::TOO_SMALL_NONEMPTY)
        .with_meta("min", 1)
        .with_meta("actual", 0)
}

pub(crate) fn min_size_issue(min: usize, actual: usize) -> Issue {
    Issue::new(codes::TOO_SMALL)
        .with_meta("min", min)
        .with_meta("actual", actual)
}

pub(crate) fn max_size_issue(max: usize, actual: usize) -> Issue {
    Issue::new(codes::TOO_BIG)
        .with_meta("max", max)
        .with_meta("actual", actual)
}

pub(crate) fn size_issue(expected: usize, actual: usize) -> Issue {
    Issue::new(codes::INVALID_SIZE)
        .with_meta("expected", expected)
        .with_meta("actual", actual)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::json::{f64, i64, missing, string};
    use serde_json::Value;
    use serde_json::json;

    fn first<T: std::fmt::Debug>(result: Result<T, DecodeError>) -> Issue {
        issues(result).into_iter().next().unwrap()
    }

    fn issues<T: std::fmt::Debug>(result: Result<T, DecodeError>) -> Issues {
        result.unwrap_err().into_issues().unwrap()
    }

    /// The duplicates by the plain definition, with no hashing: each value found earlier in the
    /// list, once, in the order of its second occurrence.
    fn reference_duplicates(items: &[i64]) -> Vec<i64> {
        let mut duplicates = Vec::new();
        for (i, item) in items.iter().enumerate() {
            if items[..i].contains(item) && !duplicates.contains(item) {
                duplicates.push(*item);
            }
        }
        duplicates
    }

    /// The wanted values the list lacks, by the plain definition, in the order and number wanted.
    fn reference_missing(items: &[i64], wanted: &[i64]) -> Vec<i64> {
        wanted
            .iter()
            .copied()
            .filter(|w| !items.contains(w))
            .collect()
    }

    /// Everything a decode shows: the value, or each issue's code, message key, path, meta and
    /// custom message. Comparing the whole of it leaves no part of the result unchecked.
    type Outcome<T> = Result<
        T,
        Vec<(
            String,
            String,
            String,
            Vec<(String, MetaValue)>,
            Option<String>,
        )>,
    >;

    fn outcome<T>(result: Result<T, DecodeError>) -> Outcome<T> {
        result.map_err(|e| {
            e.into_issues()
                .unwrap()
                .iter()
                .map(|i| {
                    (
                        i.code().to_owned(),
                        i.message_key().to_owned(),
                        i.path().to_string(),
                        i.meta()
                            .iter()
                            .map(|(k, v)| (k.clone(), v.clone()))
                            .collect(),
                        i.custom_message().map(str::to_owned),
                    )
                })
                .collect()
        })
    }

    /// The outcome of a list constraint at the root: `items` when there is no evidence, and
    /// otherwise one issue of `code` with `meta`.
    fn expected_outcome(
        items: Vec<i64>,
        failed: bool,
        code: &str,
        meta: Vec<(&str, MetaValue)>,
    ) -> Outcome<Vec<i64>> {
        if !failed {
            return Ok(items);
        }
        let mut meta: Vec<(String, MetaValue)> =
            meta.into_iter().map(|(k, v)| (k.to_owned(), v)).collect();
        meta.sort_by(|a, b| a.0.cmp(&b.0));
        Err(vec![(
            code.to_owned(),
            code.to_owned(),
            String::new(),
            meta,
            None,
        )])
    }

    proptest::proptest! {
        #[test]
        fn unique_gives_the_list_or_one_issue_listing_the_duplicates(
            items in proptest::collection::vec(-4i64..4, 0..12),
        ) {
            let duplicates = reference_duplicates(&items);
            let expected = expected_outcome(
                items.clone(),
                !duplicates.is_empty(),
                codes::DUPLICATE_ELEMENT,
                vec![("duplicates", MetaValue::from(duplicates))],
            );
            proptest::prop_assert_eq!(outcome(i64().list().unique().decode(&json!(items))), expected);
        }

        #[test]
        fn contains_all_gives_the_list_or_one_issue_listing_what_is_missing(
            items in proptest::collection::vec(-4i64..4, 0..8),
            wanted in proptest::collection::vec(-4i64..4, 1..6),
        ) {
            let missing = reference_missing(&items, &wanted);
            let expected = expected_outcome(
                items.clone(),
                !missing.is_empty(),
                codes::MISSING_ELEMENTS,
                vec![("expected", MetaValue::from(wanted.clone())), ("missing", MetaValue::from(missing))],
            );
            let decoder = i64().list().contains_all(wanted);
            proptest::prop_assert_eq!(outcome(decoder.decode(&json!(items))), expected);
        }
    }

    #[test]
    fn nullable_accepts_null_but_not_missing() {
        let decoder = string().nullable();
        assert_eq!(decoder.decode(&Value::Null).unwrap(), None);
        assert_eq!(first(decoder.decode(missing())).code(), "required");
    }

    #[test]
    fn every_element_issue_is_reported_under_its_index() {
        let issues = issues(i64().list().decode(&json!([1, "a", 3, true])));
        let paths: Vec<String> = issues.iter().map(|i| i.path().to_string()).collect();
        assert_eq!(paths, ["/1", "/3"]);
    }

    #[test]
    fn unique_reports_each_duplicate_once_where_it_first_repeats() {
        let issue = first(i64().list().unique().decode(&json!([1, 2, 2, 1])));
        assert_eq!(issue.meta()["duplicates"], MetaValue::from(vec![2, 1]));
        assert_eq!(issue.message(), "must not contain duplicates: [2, 1]");
    }

    #[test]
    fn floats_are_compared_as_the_value_model_compares_them() {
        let input: Value = serde_json::from_str("[0.0, -0.0]").unwrap();
        assert!(f64().list().unique().decode(&input).is_ok());
        assert!(f64().list().contains(-0.0).decode(&json!([0.0])).is_err());
    }

    #[test]
    fn contains_all_lists_what_is_missing_as_often_as_given() {
        let issue = first(i64().list().contains_all([1, 3, 3]).decode(&json!([2])));
        assert_eq!(issue.meta()["missing"], MetaValue::from(vec![1, 3, 3]));
        assert_eq!(
            issue.message(),
            "must contain all of [1, 3, 3] (missing: [1, 3, 3])"
        );
        assert!(
            i64()
                .list()
                .contains_all([1, 3])
                .decode(&json!([3, 1]))
                .is_ok()
        );
    }

    #[test]
    fn to_set_keeps_each_element_once() {
        let set = i64().list().to_set().decode(&json!([1, 2, 1, 3])).unwrap();
        assert_eq!(set.into_iter().collect::<Vec<_>>(), [1, 2, 3]);
    }

    #[test]
    fn non_empty_uses_its_own_message_key() {
        assert_eq!(
            first(i64().list().non_empty().decode(&json!([]))).message_key(),
            "too_small.nonempty"
        );
    }
}
