use crate::decoder::Decoder;
use crate::error::DecodeError;
use crate::path::Path;
use std::sync::OnceLock;

/// A decoder built by `make` the first time it decodes, and kept, so a decoder can refer to itself.
///
/// What a recursive decoder builds is one decoder for each level of nesting it has decoded, each
/// once, so the matchers of a [`pattern`](crate::json::StringDecoder::pattern) inside it are kept
/// between decodes as anywhere else.
///
/// A recursive decoder names its own type, so it returns a [`BoxDecoder`](crate::BoxDecoder):
///
/// ```
/// use raoh::json::prelude::*;
/// use raoh::{lazy, BoxDecoder};
///
/// struct Category { name: String, children: Vec<Category> }
///
/// fn category() -> BoxDecoder<Json, Category> {
///     object((
///         field("name", string()),
///         field("children", lazy(category).list()),
///     ))
///     .map(|(name, children)| Category { name, children })
///     .boxed()
/// }
///
/// let tree = category()
///     .decode(&json!({"name": "a", "children": [{"name": "b", "children": []}]}))
///     .unwrap();
/// assert_eq!(tree.children[0].name, "b");
/// ```
///
/// # How deep a run goes
///
/// A run goes at most 128 `lazy` decoders deep, as the Raoh Specification fixes for every
/// implementation. The count follows the chain of calls that reached a `lazy`: the depth one
/// field, element or candidate reaches is not carried to the next. A run that would enter the
/// 129th stops there, before `make` is called or the decoder inside runs, and gives
/// [`DecodeError::Stopped`] with the limit and the path of that `lazy`. Input nested deeper than
/// that, or a `lazy` that reaches itself without reading any input, stops the run this way.
///
/// A stop is not an issue: [`recover`](crate::Decoder::recover) does not replace it,
/// [`one_of`](crate::one_of) does not try another candidate after it, and the decoders that gather
/// issues neither gather it nor go on. It ends the whole run.
///
/// The count travels in the [`Path`] a decoder is given. A decoder that calls another as part of
/// the same run passes it that path, or one made from it; a decode started from [`Path::ROOT`] is
/// a run of its own with its own limit, and recursion across such runs is not counted. The limit
/// bounds recursion through `lazy`; it does not promise that every decoder fits on the stack.
///
/// ```
/// use raoh::json::prelude::*;
/// use raoh::{lazy, BoxDecoder, DecodeError};
///
/// fn nested() -> BoxDecoder<Json, usize> {
///     lazy(nested).list().map(|inner| inner.len()).boxed()
/// }
///
/// let mut deep = json!([]);
/// for _ in 0..129 {
///     deep = json!([deep]);
/// }
/// let Err(DecodeError::Stopped(stop)) = nested().recover(0).decode(&deep) else {
///     panic!("a run 129 lazy decoders deep stops");
/// };
/// assert_eq!(stop.limit(), 128);
/// ```
pub fn lazy<F, D>(make: F) -> Lazy<F, D>
where
    F: Fn() -> D,
{
    Lazy {
        make,
        built: OnceLock::new(),
    }
}

/// The decoder [`lazy`] returns.
pub struct Lazy<F, D> {
    make: F,
    built: OnceLock<D>,
}

/// A clone builds its decoder again, the first time it decodes.
impl<F: Clone, D> Clone for Lazy<F, D> {
    fn clone(&self) -> Self {
        Self {
            make: self.make.clone(),
            built: OnceLock::new(),
        }
    }
}

impl<F, D> std::fmt::Debug for Lazy<F, D> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Lazy")
            .field("built", &self.built.get().is_some())
            .finish()
    }
}

impl<I: ?Sized, F, D> Decoder<I> for Lazy<F, D>
where
    F: Fn() -> D,
    D: Decoder<I>,
{
    type Output = D::Output;

    fn decode_at(&self, input: &I, path: &Path<'_>) -> Result<D::Output, DecodeError> {
        // Entered before the decoder is built, so a run past the limit never calls `make`.
        let inside = path.enter_lazy()?;
        self.built.get_or_init(&self.make).decode_at(input, &inside)
    }
}
