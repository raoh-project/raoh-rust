// A sealed trait stops others implementing it, not calling its methods: these are the crate's
// own, and a bound on the trait must not let code outside the crate call them.
use raoh::combinator::Alternatives;
use raoh::json::prelude::*;
use raoh::json::{FieldSet, Integer, Variants};
use raoh::{Chronological, Float, Path};

fn floats<F: Float>(v: F) {
    let _ = v.nan();
    let _ = v.canonical_bits();
}

fn integers<T: Integer>(v: T) {
    let _ = v.is_zero();
    let _ = T::from_integer(1);
}

fn temporals<T: Chronological>() {
    let _ = T::read("2024-01-01");
}

fn fields<F: FieldSet>(fields: &F, input: &Json) {
    let _ = fields.decode_fields(input, &Path::ROOT);
}

fn variants<V: Variants>(variants: &V, input: &Json) {
    let _ = variants.tags();
    let _ = variants.decode_variant(7, input, &Path::ROOT);
}

fn alternatives<A: Alternatives<Json>>(alternatives: &A, input: &Json) {
    let _ = alternatives.first_success(input, &Path::ROOT);
}

fn main() {}
