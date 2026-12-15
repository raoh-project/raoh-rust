//! The argument that keeps a method of a public trait this crate's own.

/// An argument only this crate can make.
///
/// Sealing a trait stops code outside the crate from implementing it, not from calling its
/// methods: whoever names the trait, or has it as a bound, can call every method it has, and
/// `#[doc(hidden)]` only leaves a method out of the documentation. A method of a public trait that
/// this crate alone calls takes an `Internal`, which nothing outside the crate can make, so that
/// nothing outside can call it, and so that the method is free to assume what the crate's own
/// callers guarantee.
#[derive(Clone, Copy, Debug)]
pub struct Internal(());

/// The one `Internal`.
pub(crate) const INTERNAL: Internal = Internal(());
