use raoh::json::prelude::*;
use raoh::json::Variants;

struct Anything;

impl Variants for Anything {
    type Output = ();
}

fn main() {
    let _ = discriminate("type", Anything);
}
