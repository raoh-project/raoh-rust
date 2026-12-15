//! What a failed decode reports.

use crate::message::{MessageResolver, Messages};
use crate::meta::{JsonOf, META_DEPTH, MetaValue, to_json};
use crate::path::{Path, Pointer, write_for_log};
use crate::shown::shown;
use indexmap::IndexMap;
use serde::ser::{Serialize, SerializeMap, Serializer};
use serde_json::Value;
use std::borrow::Cow;
use std::collections::BTreeMap;
use std::fmt;

/// One problem found in the input: where it is, what kind it is, and what else its code says.
///
/// An issue carries no sentence of its own. Its `code`, `message_key` and `meta` are what a
/// program reads; the sentence a person reads is written from them by a [`MessageResolver`], by
/// default the English catalogue [`Messages::english`]. A message given with
/// [`with_message`](Self::with_message) replaces that sentence in every language.
///
/// ```
/// use raoh::{Issue, Messages};
///
/// let issue = Issue::new("too_short").with_meta("min", 3);
/// assert_eq!(issue.message(), "must be at least 3 characters");
/// assert_eq!(issue.message_with(Messages::japanese()), "3文字以上で入力してください");
///
/// let mine = Issue::new("checksum").with_message("the check digit does not match");
/// assert_eq!(mine.message_with(Messages::japanese()), "the check digit does not match");
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Issue {
    inner: Box<Inner>,
}

/// Held behind a box so an `Issue`, and a `Result` whose error is one, stays one pointer wide.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Inner {
    path: Pointer,
    code: Cow<'static, str>,
    message_key: Cow<'static, str>,
    meta: BTreeMap<String, MetaValue>,
    message: Option<String>,
    /// Whether a strict decoder reported this member as one it does not know, so that a strict
    /// decoder around it does not report the member again.
    unknown_member: bool,
}

impl Issue {
    /// An issue with `code` at the root, with the code as its message key.
    ///
    /// Returned from a function given to [`Decoder::and_then`](crate::Decoder::and_then), it is
    /// moved to the path the decoder is at.
    pub fn new(code: impl Into<Cow<'static, str>>) -> Self {
        let code = code.into();
        Self {
            inner: Box::new(Inner {
                path: Pointer::root(),
                message_key: code.clone(),
                code,
                meta: BTreeMap::new(),
                message: None,
                unknown_member: false,
            }),
        }
    }

    /// An issue at `path`.
    pub(crate) fn at_path(path: &Path<'_>, code: impl Into<Cow<'static, str>>) -> Self {
        Self::new(code).at(path.to_pointer())
    }

    /// This issue at `path` instead.
    pub fn at(mut self, path: Pointer) -> Self {
        self.inner.path = path;
        self
    }

    /// This issue with `key` naming the check that produced it.
    pub fn with_message_key(mut self, key: impl Into<Cow<'static, str>>) -> Self {
        self.inner.message_key = key.into();
        self
    }

    /// This issue with one more entry of metadata.
    ///
    /// # Panics
    ///
    /// If `value` is nested 256 deep, so that issues holding this issue would be nested deeper
    /// than metadata is.
    pub fn with_meta(mut self, key: impl Into<String>, value: impl Into<MetaValue>) -> Self {
        let value = value.into();
        assert!(
            value.depth() < META_DEPTH,
            "metadata is nested at most {META_DEPTH} deep, and issues holding this would be deeper"
        );
        self.inner.meta.insert(key.into(), value);
        self
    }

    /// This issue with `message` as its sentence in every language, in place of the catalogue's.
    pub fn with_message(mut self, message: impl Into<String>) -> Self {
        self.inner.message = Some(message.into());
        self
    }

    /// Where in the input the problem is.
    pub fn path(&self) -> &Pointer {
        &self.inner.path
    }

    /// What kind of problem it is, one of [`codes`](crate::codes) or a caller's own.
    pub fn code(&self) -> &str {
        &self.inner.code
    }

    /// The key a catalogue looks up first: the code, or a refinement of it from
    /// [`message_keys`](crate::message_keys).
    pub fn message_key(&self) -> &str {
        &self.inner.message_key
    }

    /// What else the code says about the problem, such as the bound a value fell outside of,
    /// in the order of its keys, as Raoh for Java keeps it.
    pub fn meta(&self) -> &BTreeMap<String, MetaValue> {
        &self.inner.meta
    }

    /// How deeply the metadata nests: the deepest [`MetaValue::depth`] of its values, 0 for none.
    pub(crate) fn depth(&self) -> usize {
        self.inner
            .meta
            .values()
            .map(MetaValue::depth)
            .max()
            .unwrap_or(0)
    }

    /// This issue marked as a strict decoder's report of a member it does not know.
    pub(crate) fn marked_unknown_member(mut self) -> Self {
        self.inner.unknown_member = true;
        self
    }

    /// Whether a strict decoder reported this issue's member as one it does not know.
    pub(crate) fn is_unknown_member(&self) -> bool {
        self.inner.unknown_member
    }

    /// The message given with [`with_message`](Self::with_message), if there is one.
    pub fn custom_message(&self) -> Option<&str> {
        self.inner.message.as_deref()
    }

    /// The sentence a person reads, in English.
    pub fn message(&self) -> String {
        self.message_with(Messages::english())
    }

    /// The sentence a person reads: the custom message if there is one, or what `resolver` writes.
    pub fn message_with(&self, resolver: &(impl MessageResolver + ?Sized)) -> String {
        match &self.inner.message {
            Some(message) => message.clone(),
            None => resolver.resolve(self),
        }
    }

    /// This issue read as relative to `prefix`.
    pub fn rebase(mut self, prefix: &Path<'_>) -> Self {
        if !prefix.is_root() {
            self.inner.path = self.inner.path.prefixed(prefix);
        }
        self
    }

    /// The issue as a JSON object of `path`, `code`, `message` and `meta`, with the message written
    /// by `resolver`.
    pub fn to_json_with(&self, resolver: &(impl MessageResolver + ?Sized)) -> Value {
        to_json(&JsonOf(self, resolver))
    }
}

impl<R: MessageResolver + ?Sized> Serialize for JsonOf<'_, Issue, R> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let JsonOf(issue, resolver) = *self;
        let mut object = serializer.serialize_map(Some(4))?;
        object.serialize_entry("path", &issue.inner.path.to_string())?;
        object.serialize_entry("code", issue.code())?;
        object.serialize_entry("message", &issue.message_with(resolver))?;
        object.serialize_entry("meta", &JsonOf(&issue.inner.meta, resolver))?;
        object.end()
    }
}

impl<R: MessageResolver + ?Sized> Serialize for JsonOf<'_, Issues, R> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let JsonOf(issues, resolver) = *self;
        serializer.collect_seq(issues.iter().map(|issue| JsonOf(issue, resolver)))
    }
}

/// The path, or `(root)`, and the English message, for a log. Both may hold text from the input,
/// such as the name of an unknown member, so they are written with the escapes of a log line: a
/// control character or a line separator as an escape and a backslash as two. No input can make
/// one issue read as two in what [`Issues`] writes, a line for each.
impl fmt::Display for Issue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.inner.path.fmt_for_log(f, "(root)")?;
        f.write_str(": ")?;
        write_for_log(f, &self.message())
    }
}

impl std::error::Error for Issue {}

/// Written as `{"path", "code", "message", "meta"}` with the English message, as
/// [`Issues::to_json`] writes each issue.
impl Serialize for Issue {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        JsonOf(self, Messages::english()).serialize(serializer)
    }
}

/// Every issue a decode found, in the order it found them.
///
/// A decode that fails returns at least one issue.
#[derive(Clone, PartialEq, Eq)]
pub struct Issues {
    list: Vec<Issue>,
    /// What [`MetaValue::depth`] gives for these issues.
    depth: u16,
}

impl Issues {
    /// No issues.
    pub fn new() -> Self {
        Self::default()
    }

    /// Whether there are none.
    pub fn is_empty(&self) -> bool {
        self.list.is_empty()
    }

    /// How many there are.
    pub fn len(&self) -> usize {
        self.list.len()
    }

    /// Each issue in order.
    pub fn iter(&self) -> std::slice::Iter<'_, Issue> {
        self.list.iter()
    }

    /// The issues as a slice.
    pub fn as_slice(&self) -> &[Issue] {
        &self.list
    }

    /// Adds `issue` at the end.
    pub fn push(&mut self, issue: Issue) {
        self.depth = self.depth.max(1 + issue.depth() as u16);
        self.list.push(issue);
    }

    /// Adds every issue of `other` at the end.
    pub fn merge(&mut self, other: Issues) {
        self.depth = self.depth.max(other.depth);
        self.list.extend(other.list);
    }

    /// These issues read as relative to `prefix`.
    pub fn rebase(self, prefix: &Path<'_>) -> Self {
        if prefix.is_root() {
            return self;
        }
        Self {
            list: self.list.into_iter().map(|i| i.rebase(prefix)).collect(),
            depth: self.depth,
        }
    }

    /// How deeply these issues nest: one more than the deepest metadata of an issue in them.
    /// An [`Issue::with_meta`] keeps it at most 256.
    pub(crate) fn depth(&self) -> usize {
        self.depth as usize
    }

    /// The English messages grouped by the JSON Pointer of their path, in the order each path
    /// was first seen.
    pub fn flatten(&self) -> IndexMap<String, Vec<String>> {
        self.flatten_with(Messages::english())
    }

    /// As [`flatten`](Self::flatten), with the messages written by `resolver`.
    pub fn flatten_with(
        &self,
        resolver: &(impl MessageResolver + ?Sized),
    ) -> IndexMap<String, Vec<String>> {
        let mut grouped: IndexMap<String, Vec<String>> = IndexMap::new();
        for issue in &self.list {
            grouped
                .entry(issue.path().to_string())
                .or_default()
                .push(issue.message_with(resolver));
        }
        grouped
    }

    /// The issues as a JSON array of `{"path", "code", "message", "meta"}` objects with English
    /// messages, the form Raoh for Java and PHP give them in. `serde_json::to_value(&issues)`
    /// gives the same.
    pub fn to_json(&self) -> Value {
        self.to_json_with(Messages::english())
    }

    /// As [`to_json`](Self::to_json), with the messages written by `resolver`.
    pub fn to_json_with(&self, resolver: &(impl MessageResolver + ?Sized)) -> Value {
        to_json(&JsonOf(self, resolver))
    }
}

/// No issues.
impl Default for Issues {
    fn default() -> Self {
        Self {
            list: Vec::new(),
            depth: 1,
        }
    }
}

/// Written as the derived `Debug` of `Issues(Vec<Issue>)` wrote it, for 32 levels of lists,
/// records and issues, and `Issues(..)` below them.
impl fmt::Debug for Issues {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        shown(
            f,
            !self.list.is_empty(),
            |f| f.debug_tuple("Issues").field(&self.list).finish(),
            |f| f.debug_tuple("Issues").finish_non_exhaustive(),
        )
    }
}

impl From<Issue> for Issues {
    fn from(issue: Issue) -> Self {
        let mut issues = Self::new();
        issues.push(issue);
        issues
    }
}

impl From<Vec<Issue>> for Issues {
    fn from(issues: Vec<Issue>) -> Self {
        issues.into_iter().collect()
    }
}

impl FromIterator<Issue> for Issues {
    fn from_iter<T: IntoIterator<Item = Issue>>(iter: T) -> Self {
        let mut issues = Self::new();
        issues.extend(iter);
        issues
    }
}

impl Extend<Issue> for Issues {
    fn extend<T: IntoIterator<Item = Issue>>(&mut self, iter: T) {
        for issue in iter {
            self.push(issue);
        }
    }
}

impl IntoIterator for Issues {
    type Item = Issue;
    type IntoIter = std::vec::IntoIter<Issue>;

    fn into_iter(self) -> Self::IntoIter {
        self.list.into_iter()
    }
}

impl<'a> IntoIterator for &'a Issues {
    type Item = &'a Issue;
    type IntoIter = std::slice::Iter<'a, Issue>;

    fn into_iter(self) -> Self::IntoIter {
        self.list.iter()
    }
}

impl fmt::Display for Issues {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (i, issue) in self.list.iter().enumerate() {
            if i > 0 {
                f.write_str("\n")?;
            }
            issue.fmt(f)?;
        }
        Ok(())
    }
}

impl std::error::Error for Issues {}

/// Written as [`Issues::to_json`] writes them.
impl Serialize for Issues {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        JsonOf(self, Messages::english()).serialize(serializer)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::codes;
    use serde_json::json;

    fn at(segment: &str) -> Pointer {
        [segment].into_iter().collect()
    }

    #[test]
    fn rebase_puts_the_prefix_before_the_issue_path() {
        let issue = Issue::new(codes::REQUIRED).at(at("id"));
        let user = Path::ROOT.key("user");
        assert_eq!(issue.rebase(&user).path().to_string(), "/user/id");
    }

    #[test]
    fn issues_are_written_a_line_each_as_the_specification_writes_them() {
        // Every character the specification's table escapes, as the table writes it.
        let (mut held, mut written) = (String::from("\\"), String::from("\\\\"));
        let escaped = [
            '\u{0}'..='\u{1f}',
            '\u{7f}'..='\u{9f}',
            '\u{61c}'..='\u{61c}',
            '\u{200e}'..='\u{200f}',
            '\u{2028}'..='\u{202e}',
            '\u{2066}'..='\u{2069}',
        ];
        for c in escaped.into_iter().flatten() {
            held.push(c);
            match c {
                '\t' => written.push_str("\\t"),
                '\n' => written.push_str("\\n"),
                '\r' => written.push_str("\\r"),
                c => written.push_str(&format!("\\u{{{:x}}}", u32::from(c))),
            }
        }
        // The characters just outside each range, and one outside the BMP, are written as they are.
        let kept = "\u{20}\u{7e}\u{a0}\u{61b}\u{61d}\u{200d}\u{2010}\u{2027}\u{202f}\u{2065}\u{206a}\u{1f600}";
        let (name, message) = (format!("a: {held}{kept}"), format!("m: {held}{kept}"));
        let issues: Issues = vec![
            Issue::new(codes::UNKNOWN_FIELD)
                .at(at(&name))
                .with_message(message.clone()),
            Issue::new(codes::REQUIRED).at(at("")),
            Issue::new(codes::REQUIRED),
        ]
        .into();
        // A colon in a path is escaped, so the first colon of a line ends the path; U+007E is the
        // JSON Pointer's ~0.
        let kept_in_path = kept.replace('~', "~0");
        assert_eq!(
            issues.to_string(),
            format!(
                "/a\\u{{3a}} {written}{kept_in_path}: m: {written}{kept}\n/: is required\n(root): is required"
            )
        );
        // Writing the line leaves the issue as it was.
        let first = &issues.as_slice()[0];
        assert_eq!(first.message(), message);
        assert_eq!(first.path(), &at(&name));
    }

    #[test]
    fn flatten_keeps_the_order_paths_were_first_seen() {
        let issues: Issues = vec![
            Issue::new(codes::REQUIRED).at(at("b")),
            Issue::new(codes::BLANK).at(at("a")),
            Issue::new(codes::BLANK).at(at("b")),
        ]
        .into();
        let flat = issues.flatten();
        assert_eq!(flat.keys().collect::<Vec<_>>(), ["/b", "/a"]);
        assert_eq!(flat["/b"], ["is required", "must not be blank"]);
    }

    #[test]
    fn serialize_is_the_same_as_to_json() {
        let issues: Issues = Issue::new(codes::TOO_SHORT)
            .with_meta("min", 3)
            .at(at("name"))
            .into();
        let expected = json!([{
            "path": "/name",
            "code": "too_short",
            "message": "must be at least 3 characters",
            "meta": {"min": 3}
        }]);
        assert_eq!(issues.to_json(), expected);
        assert_eq!(serde_json::to_value(&issues).unwrap(), expected);
    }

    #[test]
    fn a_custom_message_is_kept_in_every_language() {
        let issue = Issue::new(codes::REQUIRED).with_message("give a name");
        assert_eq!(issue.message(), "give a name");
        assert_eq!(issue.message_with(Messages::japanese()), "give a name");
        let issues: Issues = issue.into();
        assert_eq!(
            issues.to_json_with(Messages::japanese())[0]["message"],
            "give a name"
        );
    }

    #[test]
    fn a_code_no_catalogue_knows_says_which_code_it_is() {
        assert_eq!(
            Issue::new("checksum").message(),
            "validation failed: checksum"
        );
    }
}
