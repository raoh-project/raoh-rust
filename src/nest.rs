//! Going down values nested as deeply as a program builds them.
//!
//! [`Node`](crate::json::Node) and [`MetaValue`](crate::MetaValue) nest without a bound: a
//! program can build one deeper than any reader of text would. Every operation that goes down
//! one, dropping, cloning, comparing, hashing and writing it, goes one call deeper for each level.
//! Each takes its step down through one of the two functions here, at a type every nesting passes
//! through: [`JsonArray`](crate::json::JsonArray), [`JsonObject`](crate::json::JsonObject),
//! [`MetaList`](crate::MetaList), [`MetaRecord`](crate::MetaRecord) and
//! [`Issues`](crate::Issues). [`deeper`] goes on on more stack when the thread's is running low,
//! so a deeper value takes more memory and no more of the thread's stack. [`shown`] writes a
//! bounded number of levels for `Debug`.

use std::cell::Cell;
use std::fmt;

/// How much stack is left before [`deeper`] goes on on more: enough for what any one step down
/// takes before it reaches the next step.
const RED_ZONE: usize = 64 * 1024;

/// How much stack [`deeper`] goes on on each time it needs more.
const STACK: usize = 1024 * 1024;

/// Runs `step`, one level further down a nested value, on more stack if this thread's is running
/// low. On a target `stacker` cannot give more stack on, it runs `step` where it is.
#[inline]
pub(crate) fn deeper<R>(step: impl FnOnce() -> R) -> R {
    stacker::maybe_grow(RED_ZONE, STACK, step)
}

/// How many levels of nested values `Debug` writes.
///
/// Every level of a pretty `Debug` writes through one more adapter that indents what is written,
/// so writing one character at a level takes a call for each level above it, and the text grows
/// with the square of the depth. That is not stack [`deeper`] can give, so `Debug` stops instead.
/// The bound has nothing to do with how deeply `from_str` reads or a run goes into `lazy`
/// decoders.
const SHOWN: usize = 32;

thread_local! {
    /// How many nested values this thread is writing with `Debug` inside one another.
    static SHOWING: Cell<usize> = const { Cell::new(0) };
}

/// Writes a nested value with `Debug`: with `whole` if fewer than [`SHOWN`] levels of nested
/// values are being written around it on this thread, or it holds nothing nested, and with `cut`
/// below that, which writes it as holding more than it shows.
pub(crate) fn shown(
    f: &mut fmt::Formatter<'_>,
    holds_anything: bool,
    whole: impl FnOnce(&mut fmt::Formatter<'_>) -> fmt::Result,
    cut: impl FnOnce(&mut fmt::Formatter<'_>) -> fmt::Result,
) -> fmt::Result {
    let depth = SHOWING.with(Cell::get);
    if depth == SHOWN && holds_anything {
        return cut(f);
    }
    /// Sets the count back when the value is written, and when writing it panics.
    struct Restore(usize);
    impl Drop for Restore {
        fn drop(&mut self) {
            SHOWING.with(|showing| showing.set(self.0));
        }
    }
    let _restore = Restore(depth);
    SHOWING.with(|showing| showing.set(depth + 1));
    whole(f)
}
