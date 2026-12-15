//! Where in the input a value was found.
//!
//! A decoder walks down the input with a [`Path`], a list borrowed from the stack: going one level
//! deeper allocates nothing, so a successful decode builds no paths at all. Only when an [`Issue`]
//! is recorded is the path copied out into an owned [`Pointer`].
//!
//! [`Issue`]: crate::Issue

use crate::error::Stopped;
use std::fmt;

/// The deepest a run goes into [`lazy`](crate::lazy) decoders.
pub(crate) const LAZY_DEPTH_LIMIT: u32 = 128;

/// One step below a parent: an object key or an array index.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Segment<'a> {
    /// A member of an object.
    Key(&'a str),
    /// An element of an array.
    Index(usize),
}

/// The position a decoder is reading at, as a list borrowed from the caller's stack.
///
/// The path a decoder is given also carries how many [`lazy`](crate::lazy) decoders the run is
/// inside along the chain of calls that reached it. That count is state of the run, not part of
/// the location: [`to_pointer`](Self::to_pointer) and the text a path is written as leave it out,
/// so an [`Issue`](crate::Issue) or a [`Stopped`] keeps the location alone. A decoder that calls
/// another as part of the same run passes the path it was given, or one made from it with
/// [`key`](Self::key) or [`index`](Self::index); a decode from [`Path::ROOT`] starts a run of its
/// own.
#[derive(Clone, Copy, Debug)]
pub struct Path<'a> {
    parent: Option<&'a Path<'a>>,
    segment: Option<Segment<'a>>,
    /// How many `lazy` decoders the run is inside. Only the path a decoder is given has its count
    /// read; that of a parent is read by nothing.
    lazy_depth: u32,
}

impl Path<'static> {
    /// The root of the input, in a run that is inside no `lazy` decoder yet.
    pub const ROOT: Path<'static> = Path {
        parent: None,
        segment: None,
        lazy_depth: 0,
    };
}

impl<'a> Path<'a> {
    /// The path of the member `key` below this one, in the same run.
    pub fn key<'b>(&'b self, key: &'b str) -> Path<'b> {
        Path {
            parent: Some(self),
            segment: Some(Segment::Key(key)),
            lazy_depth: self.lazy_depth,
        }
    }

    /// The path of the element at `index` below this one, in the same run.
    pub fn index(&self, index: usize) -> Path<'_> {
        Path {
            parent: Some(self),
            segment: Some(Segment::Index(index)),
            lazy_depth: self.lazy_depth,
        }
    }

    /// Whether this is the root of the input.
    pub fn is_root(&self) -> bool {
        self.segment.is_none()
    }

    /// The path a `lazy` decoder hands the decoder inside it: this location, one `lazy` deeper in
    /// the run, or the stop of the run when it is already as deep as a run goes.
    pub(crate) fn enter_lazy(&self) -> Result<Path<'a>, Stopped> {
        if self.lazy_depth >= LAZY_DEPTH_LIMIT {
            return Err(Stopped::new(crate::error::Limit::Lazy, self.to_pointer()));
        }
        Ok(Path {
            lazy_depth: self.lazy_depth + 1,
            ..*self
        })
    }

    /// Copies this path out into an owned [`Pointer`].
    pub fn to_pointer(&self) -> Pointer {
        let mut segments = Vec::new();
        let mut at = Some(self);
        while let Some(path) = at {
            match path.segment {
                Some(Segment::Key(key)) => segments.push(key.to_owned()),
                Some(Segment::Index(index)) => segments.push(index.to_string()),
                None => {}
            }
            at = path.parent;
        }
        segments.reverse();
        Pointer { segments }
    }
}

impl fmt::Display for Path<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.to_pointer().fmt(f)
    }
}

/// An owned path, written as a JSON Pointer (RFC 6901) when displayed.
///
/// The root is the empty pointer `""`; a member `a` of an element `0` of `items` is `/items/0/a`.
/// A `~` in a key is written `~0` and a `/` is written `~1`, so a key holding either is still one
/// segment.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Pointer {
    segments: Vec<String>,
}

impl Pointer {
    /// The root of the input.
    pub fn root() -> Self {
        Self::default()
    }

    /// The segments from the root down, keys and indices alike as text.
    pub fn segments(&self) -> &[String] {
        &self.segments
    }

    /// Whether this is the root of the input.
    pub fn is_root(&self) -> bool {
        self.segments.is_empty()
    }

    /// This pointer with `segment` appended.
    pub fn join(mut self, segment: impl Into<String>) -> Self {
        self.segments.push(segment.into());
        self
    }

    /// This pointer read as relative to `prefix`: `prefix`'s segments followed by these.
    pub fn prefixed(&self, prefix: &Path<'_>) -> Pointer {
        let mut pointer = prefix.to_pointer();
        pointer.segments.extend(self.segments.iter().cloned());
        pointer
    }

    /// Reads a JSON Pointer, undoing the `~0` and `~1` escapes. Returns `None` when `text` is
    /// neither empty nor starts with `/`, or holds a `~` not followed by `0` or `1`.
    pub fn parse(text: &str) -> Option<Self> {
        if text.is_empty() {
            return Some(Self::root());
        }
        let rest = text.strip_prefix('/')?;
        let mut segments = Vec::new();
        for raw in rest.split('/') {
            let mut segment = String::with_capacity(raw.len());
            let mut chars = raw.chars();
            while let Some(c) = chars.next() {
                if c == '~' {
                    match chars.next() {
                        Some('0') => segment.push('~'),
                        Some('1') => segment.push('/'),
                        _ => return None,
                    }
                } else {
                    segment.push(c);
                }
            }
            segments.push(segment);
        }
        Some(Self { segments })
    }
}

impl<S: Into<String>> FromIterator<S> for Pointer {
    fn from_iter<T: IntoIterator<Item = S>>(iter: T) -> Self {
        Self {
            segments: iter.into_iter().map(Into::into).collect(),
        }
    }
}

impl Pointer {
    /// Writes this pointer for a line of a log: `root` at the root, and elsewhere as `Display`
    /// writes it, with the escapes of [`write_for_log`] and a colon as `\u{3a}`, so that no member
    /// name can make one line read as two or move the colon that ends the path. Every text of this
    /// crate that names a path for a person writes it with this.
    pub(crate) fn fmt_for_log(&self, f: &mut fmt::Formatter<'_>, root: &str) -> fmt::Result {
        if self.is_root() {
            return f.write_str(root);
        }
        self.write_with(f, |f, c| match c {
            ':' => f.write_str("\\u{3a}"),
            c => write_char_for_log(f, c),
        })
    }

    fn write_with(
        &self,
        f: &mut fmt::Formatter<'_>,
        write_char: fn(&mut fmt::Formatter<'_>, char) -> fmt::Result,
    ) -> fmt::Result {
        for segment in &self.segments {
            f.write_str("/")?;
            for c in segment.chars() {
                match c {
                    '~' => f.write_str("~0")?,
                    '/' => f.write_str("~1")?,
                    c => write_char(f, c)?,
                }
            }
        }
        Ok(())
    }
}

impl fmt::Display for Pointer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.write_with(f, |f, c| fmt::Write::write_char(f, c))
    }
}

/// Writes `text` for a line of a log, as the Raoh Specification's "Issues in a log" writes a
/// message: a backslash as two, a tab, line feed or carriage return as `\t`, `\n` or `\r`, and
/// any other control character (U+0000 to U+001F, U+007F to U+009F), a line or paragraph
/// separator (U+2028, U+2029) or a character that sets the bidirectional order without being seen
/// (U+061C, U+200E, U+200F, U+202A to U+202E, U+2066 to U+2069) as `\u{…}` with its code point in
/// lowercase hexadecimal. Text from the input cannot make one line read as two, and it is read
/// back from what is written exactly. This keeps the characters a program reads, not what a
/// viewer shows: right-to-left letters are still ordered by their own direction.
pub(crate) fn write_for_log(f: &mut fmt::Formatter<'_>, text: &str) -> fmt::Result {
    text.chars().try_for_each(|c| write_char_for_log(f, c))
}

fn write_char_for_log(f: &mut fmt::Formatter<'_>, c: char) -> fmt::Result {
    match c {
        '\\' => f.write_str("\\\\"),
        '\t' => f.write_str("\\t"),
        '\n' => f.write_str("\\n"),
        '\r' => f.write_str("\\r"),
        '\u{0}'..='\u{1f}'
        | '\u{7f}'..='\u{9f}'
        | '\u{2028}'
        | '\u{2029}'
        | '\u{61c}'
        | '\u{200e}'
        | '\u{200f}'
        | '\u{202a}'..='\u{202e}'
        | '\u{2066}'..='\u{2069}' => write!(f, "\\u{{{:x}}}", u32::from(c)),
        c => fmt::Write::write_char(f, c),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn root_is_the_empty_pointer() {
        assert_eq!(Path::ROOT.to_pointer().to_string(), "");
        assert!(Path::ROOT.is_root());
    }

    #[test]
    fn keys_and_indices_are_written_in_order() {
        let items = Path::ROOT.key("items");
        let first = items.index(0);
        let name = first.key("name");
        assert_eq!(name.to_string(), "/items/0/name");
    }

    #[test]
    fn tilde_and_slash_are_escaped() {
        let path = Path::ROOT.key("a/b~c");
        assert_eq!(path.to_string(), "/a~1b~0c");
    }

    #[test]
    fn an_empty_key_is_one_segment() {
        let path = Path::ROOT.key("");
        assert_eq!(path.to_string(), "/");
        assert_eq!(path.to_pointer().segments(), [""]);
    }

    #[test]
    fn a_path_one_lazy_deeper_is_the_same_location() {
        let items = Path::ROOT.key("items");
        let first = items.index(0);
        let inside = first.enter_lazy().unwrap();
        assert_eq!(inside.to_pointer(), first.to_pointer());
        assert_eq!(inside.to_string(), "/items/0");
        assert_eq!(inside.key("a").to_string(), "/items/0/a");
    }

    #[test]
    fn a_path_as_deep_as_the_limit_stops_at_its_location() {
        let mut at = Path::ROOT.key("a");
        for _ in 0..LAZY_DEPTH_LIMIT {
            at = at.enter_lazy().unwrap();
        }
        let stop = at.enter_lazy().unwrap_err();
        assert_eq!(stop.limit(), LAZY_DEPTH_LIMIT);
        assert_eq!(stop.path().to_string(), "/a");
    }

    #[test]
    fn prefixed_puts_the_prefix_first() {
        let user = Path::ROOT.key("user");
        let relative: Pointer = ["id"].into_iter().collect();
        assert_eq!(relative.prefixed(&user).to_string(), "/user/id");
    }

    proptest! {
        #[test]
        fn a_written_pointer_reads_back_to_its_segments(segments in prop::collection::vec(".*", 0..5)) {
            let pointer: Pointer = segments.iter().cloned().collect();
            let read = Pointer::parse(&pointer.to_string()).unwrap();
            prop_assert_eq!(read.segments(), &segments[..]);
        }
    }
}
