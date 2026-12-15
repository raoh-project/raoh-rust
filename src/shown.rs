//! `Debug` of values that nest: a bounded number of levels of them.

use std::cell::Cell;
use std::fmt;

/// How many levels of nested values `Debug` writes.
///
/// Every level of a pretty `Debug` writes through one more adapter that indents what is written,
/// so writing one character at a level takes a call for each level above it, and the text grows
/// with the square of the depth: the time grows with its cube. Metadata 256 deep, each level of
/// which is several levels of `Debug`, took 20 seconds and 15 MB to write pretty, so `Debug` writes
/// 32 levels of nested values and `..` in place of what is below them.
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
    if depth >= SHOWN && holds_anything {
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
