use crate::codes;
use crate::decoder::Decoder;
use crate::error::{DecodeError, Limit, Stopped};
use crate::issue::{Issue, Issues};
use crate::meta::{META_DEPTH, MetaValue};
use crate::path::Path;

/// A decoder that tries each decoder of `alternatives` in order and gives the first success.
///
/// `alternatives` is a tuple, or a `Vec`, of decoders with the same output. When none succeeds it
/// reports one `one_of_failed` issue at the input's path, whose `candidates` metadata lists, for
/// each alternative, a record of its index as `candidate` and its issues as `issues`. The issues
/// are kept as issues, so their messages are written in whatever language the whole is.
///
/// A run that stops in an alternative stays stopped: the alternatives after it are not tried.
/// A run also stops, with [`Limit::Metadata`], at a `one_of` whose `one_of_failed` would hold
/// metadata nested more than 256 deep, which each `one_of` failing inside a candidate of another
/// nests three levels deeper. That limit is this crate's own, not the Raoh Specification's: it
/// bounds the stack that dropping, cloning, comparing and writing the issues take.
///
/// ```
/// use raoh::json::prelude::*;
/// use raoh::one_of;
///
/// #[derive(Debug, PartialEq)]
/// enum Id { Number(i64), Text(String) }
///
/// let id = one_of((i64().map(Id::Number), string().map(Id::Text)));
/// assert_eq!(id.decode(&json!("a1")).unwrap(), Id::Text("a1".into()));
/// let issues = id.decode(&json!(true)).unwrap_err().into_issues().unwrap();
/// assert_eq!(issues.iter().next().unwrap().code(), "one_of_failed");
/// ```
pub fn one_of<A>(alternatives: A) -> OneOf<A> {
    OneOf(alternatives)
}

/// The decoder [`one_of`] returns.
#[derive(Clone, Copy, Debug)]
pub struct OneOf<A>(A);

mod sealed {
    pub trait Sealed<I: ?Sized> {}
}

/// A tuple of decoders over the same input with the same output, tried in order. It cannot be
/// implemented outside this crate.
pub trait Alternatives<I: ?Sized>: sealed::Sealed<I> {
    /// What each alternative gives.
    type Output;

    /// The first success, the `one_of_failed` issue of every alternative's issues in order, or
    /// the stop of the run.
    #[doc(hidden)]
    fn first_success(&self, input: &I, path: &Path<'_>) -> Result<Self::Output, DecodeError>;
}

impl<I: ?Sized, A: Alternatives<I>> Decoder<I> for OneOf<A> {
    type Output = A::Output;

    fn decode_at(&self, input: &I, path: &Path<'_>) -> Result<A::Output, DecodeError> {
        self.0.first_success(input, path)
    }
}

/// What one alternative's result means for the search: its value ends it, its issues are kept for
/// the report and the search goes on, and a stop ends the run.
fn try_alternative<T>(
    result: Result<T, DecodeError>,
    failures: &mut Vec<Issues>,
) -> Result<Option<T>, Stopped> {
    match result {
        Ok(value) => Ok(Some(value)),
        Err(DecodeError::Issues(issues)) => {
            failures.push(issues);
            Ok(None)
        }
        Err(DecodeError::Stopped(stop)) => Err(stop),
    }
}

/// The `one_of_failed` issue at `path`, listing each alternative's issues in order, or a stop if
/// its `candidates`, a list of records each holding issues, would nest metadata past
/// [`META_DEPTH`].
fn none_succeeded(path: &Path<'_>, failures: Vec<Issues>) -> DecodeError {
    let deepest = failures.iter().map(Issues::depth).max().unwrap_or(0);
    if 2 + deepest >= META_DEPTH {
        return Stopped::new(Limit::Metadata, path.to_pointer()).into();
    }
    let candidates: Vec<MetaValue> = failures
        .into_iter()
        .enumerate()
        .map(|(i, issues)| {
            [
                ("candidate", MetaValue::from(i)),
                ("issues", MetaValue::from(issues)),
            ]
            .into_iter()
            .collect()
        })
        .collect();
    Issue::at_path(path, codes::ONE_OF_FAILED)
        .with_meta("candidates", candidates)
        .into()
}

impl<I: ?Sized, D: Decoder<I>> sealed::Sealed<I> for Vec<D> {}

/// The decoders of the `Vec`, tried in order.
impl<I: ?Sized, D: Decoder<I>> Alternatives<I> for Vec<D> {
    type Output = D::Output;

    fn first_success(&self, input: &I, path: &Path<'_>) -> Result<Self::Output, DecodeError> {
        let mut failures = Vec::with_capacity(self.len());
        for decoder in self {
            if let Some(value) = try_alternative(decoder.decode_at(input, path), &mut failures)? {
                return Ok(value);
            }
        }
        Err(none_succeeded(path, failures))
    }
}

macro_rules! alternatives {
    ($First:ident $_first:ident $first:tt $(, $T:ident $_v:ident $idx:tt)*) => {
        impl<I: ?Sized, $First: Decoder<I>, $($T: Decoder<I, Output = $First::Output>),*>
            sealed::Sealed<I> for ($First, $($T,)*)
        {
        }

        impl<I: ?Sized, $First: Decoder<I>, $($T: Decoder<I, Output = $First::Output>),*>
            Alternatives<I> for ($First, $($T,)*)
        {
            type Output = $First::Output;

            fn first_success(
                &self,
                input: &I,
                path: &Path<'_>,
            ) -> Result<Self::Output, DecodeError> {
                let mut failures = Vec::new();
                if let Some(value) =
                    try_alternative(self.$first.decode_at(input, path), &mut failures)?
                {
                    return Ok(value);
                }
                $(
                    if let Some(value) =
                        try_alternative(self.$idx.decode_at(input, path), &mut failures)?
                    {
                        return Ok(value);
                    }
                )*
                Err(none_succeeded(path, failures))
            }
        }
    };
}

for_tuples!(alternatives);
