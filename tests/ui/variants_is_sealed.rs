use raoh::json::prelude::*;
use raoh::json::Variants;
use raoh::{DecodeError, Path};

struct Anything;

impl Variants for Anything {
    type Output = ();

    fn tags(&self) -> Vec<&str> {
        vec![]
    }

    fn decode_variant(&self, _: usize, _: &Json, _: &Path<'_>) -> Result<(), DecodeError> {
        Ok(())
    }
}

fn main() {
    let _ = discriminate("type", Anything);
}
