//! What a decode gives when it gives no value.

use crate::issue::{Issue, Issues};
use crate::path::Pointer;
use std::fmt;

/// Why a decode gave no value: the input does not conform, or the run stopped before it had an
/// answer.
///
/// The two are kept apart because a stopped run says nothing about whether the input conforms.
/// Nothing in this crate turns a [`Stopped`] into [`Issues`]: [`recover`](crate::Decoder::recover)
/// and [`recover_with`](crate::Decoder::recover_with) do not replace it, [`one_of`](crate::one_of)
/// does not try another candidate after it, and the decoders that gather the issues of their
/// parts, such as a tuple, an [`object`](crate::json::object), a
/// [`list`](crate::json::JsonDecoderExt::list) or a [`dict`](crate::json::dict), neither gather it
/// nor run another part. It ends the whole run.
///
/// ```
/// use raoh::json::prelude::*;
/// use raoh::DecodeError;
///
/// match i64().decode(&json!("x")) {
///     Ok(n) => println!("{n}"),
///     Err(DecodeError::Issues(issues)) => println!("{}", issues.to_json()),
///     Err(DecodeError::Stopped(stop)) => println!("{stop}"),
/// }
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DecodeError {
    /// How the input does not conform: every issue the run found.
    Issues(Issues),
    /// The run stopped before it had an answer.
    Stopped(Stopped),
}

impl DecodeError {
    /// The issues, or `None` when the run stopped.
    pub fn issues(&self) -> Option<&Issues> {
        match self {
            DecodeError::Issues(issues) => Some(issues),
            DecodeError::Stopped(_) => None,
        }
    }

    /// The stop, or `None` when the input does not conform.
    pub fn stopped(&self) -> Option<&Stopped> {
        match self {
            DecodeError::Issues(_) => None,
            DecodeError::Stopped(stop) => Some(stop),
        }
    }

    /// The issues, or the stop as the error when the run stopped.
    ///
    /// ```
    /// use raoh::json::prelude::*;
    ///
    /// let issues = i64().decode(&json!("x")).unwrap_err().into_issues().unwrap();
    /// assert_eq!(issues.iter().next().unwrap().code(), "type_mismatch");
    /// ```
    pub fn into_issues(self) -> Result<Issues, Stopped> {
        match self {
            DecodeError::Issues(issues) => Ok(issues),
            DecodeError::Stopped(stop) => Err(stop),
        }
    }
}

impl From<Issues> for DecodeError {
    fn from(issues: Issues) -> Self {
        DecodeError::Issues(issues)
    }
}

impl From<Issue> for DecodeError {
    fn from(issue: Issue) -> Self {
        DecodeError::Issues(issue.into())
    }
}

impl From<Stopped> for DecodeError {
    fn from(stop: Stopped) -> Self {
        DecodeError::Stopped(stop)
    }
}

impl fmt::Display for DecodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            DecodeError::Issues(issues) => issues.fmt(f),
            DecodeError::Stopped(stop) => stop.fmt(f),
        }
    }
}

impl std::error::Error for DecodeError {}

/// A run that stopped because it would have gone past one of the limits of a run: deeper into
/// [`lazy`](crate::lazy) decoders than a run goes, where the `lazy` it did not enter is, or
/// nesting the metadata of a `one_of_failed` deeper than metadata nests, where that
/// [`one_of`](crate::one_of) is.
///
/// It is not an issue and says nothing about whether the input conforms. It keeps where the run
/// stopped as a [`Pointer`], a location alone, which carries nothing of the run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stopped {
    inner: Box<StopInner>,
}

/// Held behind a box so a [`DecodeError`], and a `Result` whose error is one, stays as wide as
/// [`Issues`].
#[derive(Clone, Debug, PartialEq, Eq)]
struct StopInner {
    exceeded: Limit,
    path: Pointer,
}

/// A limit a run stops at rather than go past.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Limit {
    /// A run goes at most 128 `lazy` decoders deep.
    Lazy,
    /// The metadata of an issue nests lists, records and issues at most 256 deep. This limit is
    /// this crate's own, not the Raoh Specification's.
    Metadata,
}

impl Limit {
    /// The number the limit is.
    pub fn value(self) -> u32 {
        match self {
            Limit::Lazy => crate::path::LAZY_DEPTH_LIMIT,
            Limit::Metadata => crate::meta::META_DEPTH as u32,
        }
    }
}

impl Stopped {
    pub(crate) fn new(exceeded: Limit, path: Pointer) -> Self {
        Self {
            inner: Box::new(StopInner { exceeded, path }),
        }
    }

    /// The limit the run would have gone past.
    pub fn exceeded(&self) -> Limit {
        self.inner.exceeded
    }

    /// The number that limit is: 128 for `lazy` decoders, 256 for metadata.
    pub fn limit(&self) -> u32 {
        self.inner.exceeded.value()
    }

    /// Where the `lazy` the run did not enter is, or the `one_of` that would have nested its
    /// metadata too deep.
    pub fn path(&self) -> &Pointer {
        &self.inner.path
    }
}

/// Says the limit and where the run stopped, as [`limit`](Stopped::limit) and
/// [`path`](Stopped::path) do. The path is written as an [`Issue`](crate::Issue) writes one: a
/// control character or a line separator in a member name as an escape, and a backslash as two.
impl fmt::Display for Stopped {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.inner.exceeded {
            Limit::Lazy => write!(
                f,
                "a run would go deeper than {} lazy decoders at ",
                self.limit()
            )?,
            Limit::Metadata => write!(
                f,
                "a run would nest the metadata of an issue deeper than {} at ",
                self.limit()
            )?,
        }
        self.inner.path.fmt_for_log(f, "the root")
    }
}

impl std::error::Error for Stopped {}

/// Adds the issues of `result` to `issues` and gives its value, if it has one. A stop is passed
/// on as it is, for a decoder that gathers the issues of its parts to return at once.
pub(crate) fn gather<T>(
    issues: &mut Issues,
    result: Result<T, DecodeError>,
) -> Result<Option<T>, Stopped> {
    match result {
        Ok(value) => Ok(Some(value)),
        Err(DecodeError::Issues(found)) => {
            issues.merge(found);
            Ok(None)
        }
        Err(DecodeError::Stopped(stop)) => Err(stop),
    }
}

/// What the unit tests read a failed decode as when they expect issues.
#[cfg(test)]
pub(crate) trait UnwrapIssues {
    /// The issues of a failed decode.
    ///
    /// # Panics
    ///
    /// When the decode gave a value or stopped.
    fn unwrap_issues(self) -> Issues;
}

#[cfg(test)]
impl<T: fmt::Debug> UnwrapIssues for Result<T, DecodeError> {
    fn unwrap_issues(self) -> Issues {
        self.unwrap_err().into_issues().unwrap()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stop_says_its_limit_and_where_it_stopped() {
        let at: Pointer = ["children", "0"].into_iter().collect();
        assert_eq!(
            Stopped::new(Limit::Lazy, at).to_string(),
            "a run would go deeper than 128 lazy decoders at /children/0"
        );
        assert_eq!(
            Stopped::new(Limit::Lazy, Pointer::root()).to_string(),
            "a run would go deeper than 128 lazy decoders at the root"
        );
    }

    #[test]
    fn gather_passes_a_stop_on_and_keeps_the_issues_it_had() {
        let mut issues: Issues = Issue::new("first").into();
        let stop = Stopped::new(Limit::Lazy, Pointer::root());
        let gathered = gather::<()>(&mut issues, Err(stop.clone().into()));
        assert_eq!(gathered, Err(stop));
        assert_eq!(issues.len(), 1);
    }
}
