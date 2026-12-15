//! An implementation of `Elements` that gives nothing at an index below `len` breaks its laws. A
//! decoder that reads it panics at that index, and never reads a later element at the index
//! before its own.

use raoh::json::prelude::*;
use raoh::json::{Elements, Input, View};

/// An array of `items` whose `element` gives nothing at `gap`, though `gap` is below `len`.
struct Gapped {
    items: Vec<Value>,
    gap: usize,
}

impl Elements for Gapped {
    fn len(&self) -> usize {
        self.items.len()
    }

    fn element(&self, index: usize) -> Option<&Json> {
        if index == self.gap {
            None
        } else {
            self.items.get(index).map(|v| v as &Json)
        }
    }
}

impl Input for Gapped {
    fn view(&self) -> View<'_> {
        View::Array(self)
    }
}

#[test]
#[should_panic(expected = "Elements::element gave nothing at index 1, below len 3")]
fn a_list_panics_at_the_gap_rather_than_read_the_next_element_at_its_index() {
    let input = Gapped {
        items: vec![json!(1), json!(2), json!("x")],
        gap: 1,
    };
    let _ = i64().list().decode(&input);
}

#[test]
#[should_panic(expected = "Elements::element gave nothing at index 0, below len 2")]
fn iter_panics_at_the_gap_rather_than_pass_over_it() {
    let input = Gapped {
        items: vec![json!(1), json!(2)],
        gap: 0,
    };
    let elements: &dyn Elements = &input;
    let _ = elements.iter().count();
}
