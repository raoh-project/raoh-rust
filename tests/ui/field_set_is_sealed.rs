use raoh::json::prelude::*;
use raoh::json::FieldSet;

struct Anything;

impl FieldSet for Anything {
    type Output = ();
}

fn main() {
    let _ = object(Anything).strict();
}
