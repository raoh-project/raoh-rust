use crate::decoder::Decoder;
use crate::error::{DecodeError, gather};
use crate::issue::Issues;
use crate::path::Path;

/// Runs every decoder of the tuple on the same input and keeps every issue, in the order the
/// decoders are written. A stop ends the run there: the decoders after it are not run.
macro_rules! tuple_decoder {
    ($($T:ident $v:ident $idx:tt),+) => {
        impl<I: ?Sized, $($T: Decoder<I>),+> Decoder<I> for ($($T,)+) {
            type Output = ($($T::Output,)+);

            fn decode_at(&self, input: &I, path: &Path<'_>) -> Result<Self::Output, DecodeError> {
                let mut issues = Issues::new();
                $(
                    let $v = gather(&mut issues, self.$idx.decode_at(input, path))?;
                )+
                match ($($v,)+) {
                    ($(Some($v),)+) => Ok(($($v,)+)),
                    _ => Err(issues.into()),
                }
            }
        }
    };
}

for_tuples!(tuple_decoder);
