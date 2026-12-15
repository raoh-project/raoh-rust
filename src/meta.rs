//! The values an issue's metadata holds.

use crate::issue::Issues;
use crate::message::MessageResolver;
use crate::nest::{deeper, shown};
use crate::value::float::{float_message, float_same};
use crate::{Date, DateTime, Decimal, Instant, OffsetDateTime, Time, Uri, Uuid};
use serde::{Serialize, Serializer};
use serde_json::Value;
use std::borrow::Cow;
use std::collections::BTreeMap;
use std::fmt;
use std::hash::{Hash, Hasher};
use std::ops::Deref;

/// A value of an issue's metadata, typed as the value model of the Raoh Specification types it.
///
/// The type is kept so that a value is written as its type writes it: a `float` bound of 0.1 is
/// `0.1` in a message, not the `f64` nearest to it, and a decimal keeps its scale. Two values are
/// equal as the value model compares them: +0 and -0 differ, every NaN is the same, and `1.5` and
/// `1.50` are different decimals.
///
/// [`Display`](fmt::Display) writes the message form a message template fills a placeholder with.
///
/// A list, a record or issues can be nested as deeply as a program builds them. Dropping,
/// cloning, comparing, hashing and writing one take no more of the thread's stack for a deeper
/// one, and `Debug` writes 32 levels of them, and `..` in place of what is below them.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub enum MetaValue {
    /// A boolean.
    Bool(bool),
    /// An integer that fits 64 bits.
    Int(i64),
    /// An unsigned integer above the range of [`Int`](Self::Int).
    UInt(u64),
    /// An IEEE 754 binary32 value.
    Float32(f32),
    /// An IEEE 754 binary64 value.
    Float64(f64),
    /// A decimal with its scale.
    Decimal(Decimal),
    /// Text: a string, or the name of a symbol.
    String(String),
    /// A UUID.
    Uuid(Uuid),
    /// A URI.
    Uri(Uri),
    /// A date.
    Date(Date),
    /// A time of day.
    Time(Time),
    /// A date-time with no offset.
    DateTime(DateTime),
    /// A date-time with an offset.
    OffsetDateTime(OffsetDateTime),
    /// An instant.
    Instant(Instant),
    /// A list of values.
    List(MetaList),
    /// Named values, such as each candidate `one_of_failed` lists.
    Record(MetaRecord),
    /// The issues of a failed decode, such as a candidate's.
    Issues(Issues),
}

impl MetaValue {
    /// The text, if this is [`String`](Self::String).
    pub fn as_str(&self) -> Option<&str> {
        match self {
            MetaValue::String(s) => Some(s),
            _ => None,
        }
    }

    /// The integer, if this is one that fits an `i64`.
    pub fn as_i64(&self) -> Option<i64> {
        match self {
            MetaValue::Int(n) => Some(*n),
            _ => None,
        }
    }

    /// The elements, if this is a [`List`](Self::List).
    pub fn as_list(&self) -> Option<&[MetaValue]> {
        match self {
            MetaValue::List(items) => Some(&items[..]),
            _ => None,
        }
    }

    /// The value as JSON, with the messages of any issues in it written by `resolver`.
    ///
    /// Numbers that JSON writes exactly are numbers; a float that is not finite is the text
    /// `NaN`, `Infinity` or `-Infinity`, and a decimal is its text, so that no digit or scale is
    /// lost. Temporal values, UUIDs and URIs are their text.
    ///
    /// A `serde_json::Value` goes one call deeper for each level when it is dropped or written,
    /// so a value nested deeper than the stack holds is better written straight to text, with
    /// `serde_json::to_string` of the issues that hold it.
    pub fn to_json_with(&self, resolver: &(impl MessageResolver + ?Sized)) -> Value {
        to_json(&JsonOf(self, resolver))
    }
}

/// `value` as JSON. Nothing Raoh writes as JSON has a key that is not a string, the one thing
/// `serde_json` refuses.
pub(crate) fn to_json(value: &impl Serialize) -> Value {
    serde_json::to_value(value).expect("Raoh writes only string keys")
}

/// A value of Raoh's written as JSON, with the messages of any issues in it written by the
/// resolver: what `to_json_with` gives, and what `Serialize` writes with English messages.
pub(crate) struct JsonOf<'a, T: ?Sized, R: ?Sized>(pub &'a T, pub &'a R);

impl<R: MessageResolver + ?Sized> Serialize for JsonOf<'_, MetaValue, R> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let JsonOf(value, resolver) = *self;
        match value {
            MetaValue::Bool(b) => serializer.serialize_bool(*b),
            MetaValue::Int(n) => serializer.serialize_i64(*n),
            MetaValue::UInt(n) => serializer.serialize_u64(*n),
            MetaValue::Float32(v) => {
                float_json(f64::from(*v), || float_message(*v)).serialize(serializer)
            }
            MetaValue::Float64(v) => float_json(*v, || float_message(*v)).serialize(serializer),
            MetaValue::List(items) => {
                deeper(|| serializer.collect_seq(items.iter().map(|v| JsonOf(v, resolver))))
            }
            MetaValue::Record(fields) => {
                deeper(|| JsonOf(&**fields, resolver).serialize(serializer))
            }
            MetaValue::Issues(issues) => deeper(|| JsonOf(issues, resolver).serialize(serializer)),
            other => serializer.collect_str(other),
        }
    }
}

/// Named values as a JSON object, as a record and an issue's metadata are written.
impl<R: MessageResolver + ?Sized> Serialize for JsonOf<'_, BTreeMap<String, MetaValue>, R> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let JsonOf(fields, resolver) = *self;
        serializer.collect_map(fields.iter().map(|(k, v)| (k, JsonOf(v, resolver))))
    }
}

/// `items` between `open` and `close`, each written by `write`, separated by `, `.
fn joined<T>(
    f: &mut fmt::Formatter<'_>,
    open: &str,
    items: impl Iterator<Item = T>,
    close: &str,
    write: impl Fn(&mut fmt::Formatter<'_>, T) -> fmt::Result,
) -> fmt::Result {
    f.write_str(open)?;
    for (i, item) in items.enumerate() {
        if i > 0 {
            f.write_str(", ")?;
        }
        write(f, item)?;
    }
    f.write_str(close)
}

/// A finite float as the JSON number its message form writes, which reads back as the same
/// float; anything else as the text of its message form.
fn float_json(widened: f64, message: impl Fn() -> String) -> Value {
    let text = message();
    if widened.is_finite()
        && let Ok(number) = serde_json::from_str::<Value>(&text)
    {
        return number;
    }
    Value::String(text)
}

/// The message form: integers in decimal, floats as their canonical decimal (`0.5`, `1.0E7`),
/// decimals as `BigDecimal.toString` writes them, temporal values in ISO 8601, and a list as
/// `[`, its elements separated by `, `, `]`.
impl fmt::Display for MetaValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            MetaValue::Bool(b) => write!(f, "{b}"),
            MetaValue::Int(n) => write!(f, "{n}"),
            MetaValue::UInt(n) => write!(f, "{n}"),
            MetaValue::Float32(v) => f.write_str(&float_message(*v)),
            MetaValue::Float64(v) => f.write_str(&float_message(*v)),
            MetaValue::Decimal(d) => write!(f, "{d}"),
            MetaValue::String(s) => f.write_str(s),
            MetaValue::Uuid(u) => write!(f, "{u}"),
            MetaValue::Uri(u) => write!(f, "{u}"),
            MetaValue::Date(d) => write!(f, "{d}"),
            MetaValue::Time(t) => write!(f, "{t}"),
            MetaValue::DateTime(d) => write!(f, "{d}"),
            MetaValue::OffsetDateTime(d) => write!(f, "{d}"),
            MetaValue::Instant(i) => write!(f, "{i}"),
            MetaValue::List(items) => deeper(|| joined(f, "[", items.iter(), "]", |f, v| v.fmt(f))),
            MetaValue::Record(fields) => {
                deeper(|| joined(f, "{", fields.iter(), "}", |f, (k, v)| write!(f, "{k}={v}")))
            }
            // The lines `Issues` writes, on one line: an issue writes no line break of its own.
            MetaValue::Issues(issues) => {
                deeper(|| joined(f, "[", issues.iter(), "]", |f, issue| issue.fmt(f)))
            }
        }
    }
}

impl PartialEq for MetaValue {
    fn eq(&self, other: &Self) -> bool {
        use MetaValue::*;
        match (self, other) {
            (Bool(a), Bool(b)) => a == b,
            (Int(a), Int(b)) => a == b,
            (UInt(a), UInt(b)) => a == b,
            (Float32(a), Float32(b)) => float_same(*a, *b),
            (Float64(a), Float64(b)) => float_same(*a, *b),
            (Decimal(a), Decimal(b)) => a == b,
            (String(a), String(b)) => a == b,
            (Uuid(a), Uuid(b)) => a == b,
            (Uri(a), Uri(b)) => a == b,
            (Date(a), Date(b)) => a == b,
            (Time(a), Time(b)) => a == b,
            (DateTime(a), DateTime(b)) => a == b,
            (OffsetDateTime(a), OffsetDateTime(b)) => a == b,
            (Instant(a), Instant(b)) => a == b,
            (List(a), List(b)) => a == b,
            (Record(a), Record(b)) => a == b,
            (Issues(a), Issues(b)) => a == b,
            _ => false,
        }
    }
}

impl Eq for MetaValue {}

/// The values of a [`MetaValue::List`], in order.
#[derive(Default)]
pub struct MetaList(Vec<MetaValue>);

impl MetaList {
    /// The values, owned.
    pub fn into_vec(mut self) -> Vec<MetaValue> {
        std::mem::take(&mut self.0)
    }
}

impl From<Vec<MetaValue>> for MetaList {
    fn from(items: Vec<MetaValue>) -> Self {
        Self(items)
    }
}

impl FromIterator<MetaValue> for MetaList {
    fn from_iter<I: IntoIterator<Item = MetaValue>>(items: I) -> Self {
        Self(items.into_iter().collect())
    }
}

impl Deref for MetaList {
    type Target = [MetaValue];

    fn deref(&self) -> &[MetaValue] {
        &self.0
    }
}

impl<'a> IntoIterator for &'a MetaList {
    type Item = &'a MetaValue;
    type IntoIter = std::slice::Iter<'a, MetaValue>;

    fn into_iter(self) -> Self::IntoIter {
        self.0.iter()
    }
}

impl Drop for MetaList {
    fn drop(&mut self) {
        if !self.0.is_empty() {
            deeper(|| self.0.clear());
        }
    }
}

impl Clone for MetaList {
    fn clone(&self) -> Self {
        deeper(|| Self(self.0.clone()))
    }
}

impl PartialEq for MetaList {
    fn eq(&self, other: &Self) -> bool {
        deeper(|| self.0 == other.0)
    }
}

impl Eq for MetaList {}

impl Hash for MetaList {
    fn hash<H: Hasher>(&self, state: &mut H) {
        deeper(|| self.0.hash(state));
    }
}

/// Written as the `Debug` of a `Vec` writes it, for 32 levels.
impl fmt::Debug for MetaList {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        shown(
            f,
            !self.0.is_empty(),
            |f| f.debug_list().entries(&self.0).finish(),
            |f| f.debug_list().finish_non_exhaustive(),
        )
    }
}

/// The named values of a [`MetaValue::Record`], in the order of their names.
#[derive(Default)]
pub struct MetaRecord(BTreeMap<String, MetaValue>);

impl MetaRecord {
    /// The named values, owned.
    pub fn into_map(mut self) -> BTreeMap<String, MetaValue> {
        std::mem::take(&mut self.0)
    }
}

impl From<BTreeMap<String, MetaValue>> for MetaRecord {
    fn from(fields: BTreeMap<String, MetaValue>) -> Self {
        Self(fields)
    }
}

impl FromIterator<(String, MetaValue)> for MetaRecord {
    fn from_iter<I: IntoIterator<Item = (String, MetaValue)>>(fields: I) -> Self {
        Self(fields.into_iter().collect())
    }
}

impl Deref for MetaRecord {
    type Target = BTreeMap<String, MetaValue>;

    fn deref(&self) -> &BTreeMap<String, MetaValue> {
        &self.0
    }
}

impl<'a> IntoIterator for &'a MetaRecord {
    type Item = (&'a String, &'a MetaValue);
    type IntoIter = std::collections::btree_map::Iter<'a, String, MetaValue>;

    fn into_iter(self) -> Self::IntoIter {
        self.0.iter()
    }
}

impl Drop for MetaRecord {
    fn drop(&mut self) {
        if !self.0.is_empty() {
            deeper(|| self.0.clear());
        }
    }
}

impl Clone for MetaRecord {
    fn clone(&self) -> Self {
        deeper(|| Self(self.0.clone()))
    }
}

impl PartialEq for MetaRecord {
    fn eq(&self, other: &Self) -> bool {
        deeper(|| self.0 == other.0)
    }
}

impl Eq for MetaRecord {}

impl Hash for MetaRecord {
    fn hash<H: Hasher>(&self, state: &mut H) {
        deeper(|| self.0.hash(state));
    }
}

/// Written as the `Debug` of a `BTreeMap` writes it, for 32 levels.
impl fmt::Debug for MetaRecord {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        shown(
            f,
            !self.0.is_empty(),
            |f| f.debug_map().entries(&self.0).finish(),
            |f| f.debug_map().finish_non_exhaustive(),
        )
    }
}

impl Hash for MetaValue {
    fn hash<H: Hasher>(&self, state: &mut H) {
        std::mem::discriminant(self).hash(state);
        match self {
            MetaValue::Bool(b) => b.hash(state),
            MetaValue::Int(n) => n.hash(state),
            MetaValue::UInt(n) => n.hash(state),
            MetaValue::Float32(v) => crate::value::float::Float::canonical_bits(*v).hash(state),
            MetaValue::Float64(v) => crate::value::float::Float::canonical_bits(*v).hash(state),
            MetaValue::Decimal(d) => d.hash(state),
            MetaValue::String(s) => s.hash(state),
            MetaValue::Uuid(u) => u.hash(state),
            MetaValue::Uri(u) => u.hash(state),
            MetaValue::Date(d) => d.hash(state),
            MetaValue::Time(t) => t.hash(state),
            MetaValue::DateTime(d) => d.hash(state),
            MetaValue::OffsetDateTime(d) => d.hash(state),
            MetaValue::Instant(i) => i.hash(state),
            MetaValue::List(items) => items.hash(state),
            MetaValue::Record(fields) => fields.hash(state),
            MetaValue::Issues(issues) => issues.len().hash(state),
        }
    }
}

/// Gives a type of your own the message form of a symbol, the text its `Display` writes, so that
/// it can be metadata: an element `unique` lists among `duplicates`, or the one `contains` looks
/// for. The enum an [`enum_of`](crate::json::enum_of) decodes into is such a type; with
/// [`same_by_eq!`](crate::same_by_eq) too, a list of it takes every list constraint.
///
/// ```
/// use std::fmt;
///
/// #[derive(Clone, Debug, PartialEq, Eq, Hash)]
/// enum Color { Red, Green }
///
/// impl fmt::Display for Color {
///     fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
///         f.write_str(match self { Color::Red => "red", Color::Green => "green" })
///     }
/// }
///
/// raoh::same_by_eq!(Color);
/// raoh::meta_by_display!(Color);
///
/// use raoh::json::prelude::*;
/// let colors = enum_of([("red", Color::Red), ("green", Color::Green)]).list().unique();
/// let issues = colors.decode(&json!(["red", "RED"])).unwrap_err().into_issues().unwrap();
/// assert_eq!(issues.iter().next().unwrap().message(), "must not contain duplicates: [red]");
/// ```
#[macro_export]
macro_rules! meta_by_display {
    ($($t:ty),* $(,)?) => {
        $(impl ::std::convert::From<$t> for $crate::MetaValue {
            fn from(value: $t) -> Self {
                $crate::MetaValue::String(::std::string::ToString::to_string(&value))
            }
        })*
    };
}

macro_rules! from_signed {
    ($($t:ty),*) => {
        $(impl From<$t> for MetaValue {
            fn from(n: $t) -> Self {
                MetaValue::Int(i64::from(n))
            }
        })*
    };
}

from_signed!(i8, i16, i32, i64, u8, u16, u32);

impl From<u64> for MetaValue {
    fn from(n: u64) -> Self {
        i64::try_from(n).map_or(MetaValue::UInt(n), MetaValue::Int)
    }
}

impl From<usize> for MetaValue {
    fn from(n: usize) -> Self {
        MetaValue::from(n as u64)
    }
}

impl From<isize> for MetaValue {
    fn from(n: isize) -> Self {
        MetaValue::Int(n as i64)
    }
}

macro_rules! from_variant {
    ($($t:ty => $variant:ident),*) => {
        $(impl From<$t> for MetaValue {
            fn from(v: $t) -> Self {
                MetaValue::$variant(v)
            }
        })*
    };
}

from_variant!(
    bool => Bool,
    f32 => Float32,
    f64 => Float64,
    Decimal => Decimal,
    String => String,
    Uuid => Uuid,
    Uri => Uri,
    Date => Date,
    Time => Time,
    DateTime => DateTime,
    OffsetDateTime => OffsetDateTime,
    Instant => Instant,
    Issues => Issues
);

impl From<&str> for MetaValue {
    fn from(s: &str) -> Self {
        MetaValue::String(s.to_owned())
    }
}

impl From<&String> for MetaValue {
    fn from(s: &String) -> Self {
        MetaValue::String(s.clone())
    }
}

impl From<Cow<'_, str>> for MetaValue {
    fn from(s: Cow<'_, str>) -> Self {
        MetaValue::String(s.into_owned())
    }
}

impl<T: Into<MetaValue>> From<Vec<T>> for MetaValue {
    fn from(items: Vec<T>) -> Self {
        MetaValue::List(items.into_iter().map(Into::into).collect())
    }
}

impl<T: Into<MetaValue> + Clone> From<&[T]> for MetaValue {
    fn from(items: &[T]) -> Self {
        MetaValue::List(items.iter().cloned().map(Into::into).collect())
    }
}

impl<T: Into<MetaValue>, const N: usize> From<[T; N]> for MetaValue {
    fn from(items: [T; N]) -> Self {
        MetaValue::List(items.into_iter().map(Into::into).collect())
    }
}

impl<K: Into<String>, V: Into<MetaValue>> FromIterator<(K, V)> for MetaValue {
    /// A [`Record`](Self::Record) of the pairs.
    fn from_iter<I: IntoIterator<Item = (K, V)>>(pairs: I) -> Self {
        MetaValue::Record(
            pairs
                .into_iter()
                .map(|(k, v)| (k.into(), v.into()))
                .collect(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Messages;
    use serde_json::json;

    #[test]
    fn floats_keep_their_width_in_messages_and_json() {
        assert_eq!(MetaValue::from(0.1f32).to_string(), "0.1");
        assert_eq!(
            MetaValue::from(0.1f32).to_json_with(Messages::english()),
            json!(0.1)
        );
        assert_eq!(
            MetaValue::from(f64::NAN).to_json_with(Messages::english()),
            json!("NaN")
        );
        assert_eq!(MetaValue::from(-0.0).to_string(), "-0.0");
    }

    #[test]
    fn values_are_equal_as_the_value_model_compares_them() {
        assert_ne!(MetaValue::from(0.0), MetaValue::from(-0.0));
        assert_eq!(MetaValue::from(f64::NAN), MetaValue::from(-f64::NAN));
        let a: Decimal = "1.5".parse().unwrap();
        let b: Decimal = "1.50".parse().unwrap();
        assert_ne!(MetaValue::from(a), MetaValue::from(b));
        assert_ne!(MetaValue::from(1), MetaValue::from(1.0));
    }

    #[test]
    fn lists_are_written_in_brackets() {
        assert_eq!(MetaValue::from(vec!["a", "b"]).to_string(), "[a, b]");
        assert_eq!(MetaValue::from(vec![1.0, 1e7]).to_string(), "[1.0, 1.0E7]");
    }
}
