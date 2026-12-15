use raoh::combinator::Alternatives;
use raoh::json::prelude::*;

struct Anything;

impl Alternatives<Value> for Anything {
    type Output = ();
}

fn main() {
    let _ = one_of(Anything);
}
