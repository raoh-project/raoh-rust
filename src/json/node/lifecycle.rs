//! Dropping, cloning and `Debug` for a [`Node`], none of which takes more stack for a deeper
//! node.
//!
//! A node can be nested as deeply as a program builds it, while the code the compiler would
//! generate for these goes one call deeper for each level and overflows the stack. Arrays and
//! objects, the containers that nest, are where each of them is written: `Node` itself implements
//! no `Drop`, so a program can still move a string or an array out of a node it matches.

use super::{JsonArray, JsonObject, Node};
use std::fmt;
use std::mem;
use std::vec;

/// Elements or members of a container being dropped that are still to be dropped.
enum Children {
    Elements(vec::IntoIter<Node>),
    Members(vec::IntoIter<(String, Node)>),
}

impl Children {
    /// The children of `node`, taken out of it so that dropping it drops no child, if it has any.
    fn take(node: &mut Node) -> Option<Self> {
        match node {
            Node::Array(array) if !array.0.is_empty() => {
                Some(Self::Elements(mem::take(&mut array.0).into_iter()))
            }
            Node::Object(object) if !object.members.is_empty() => {
                Some(Self::Members(mem::take(&mut object.members).into_iter()))
            }
            _ => None,
        }
    }

    fn next(&mut self) -> Option<Node> {
        match self {
            Self::Elements(elements) => elements.next(),
            Self::Members(members) => members.next().map(|(_, value)| value),
        }
    }

    fn is_empty(&self) -> bool {
        match self {
            Self::Elements(elements) => elements.len() == 0,
            Self::Members(members) => members.len() == 0,
        }
    }
}

/// Drops `children` and everything below them, a level at a time. A container is emptied before
/// it is dropped, and the rest of the level it was in waits on `waiting` only while there is a
/// rest: a chain with one container on each level waits on nothing.
fn drop_all(mut children: Children) {
    let mut waiting = Vec::new();
    loop {
        match children.next() {
            Some(mut node) => {
                if let Some(below) = Children::take(&mut node) {
                    if !children.is_empty() {
                        waiting.push(children);
                    }
                    children = below;
                }
            }
            None => match waiting.pop() {
                Some(rest) => children = rest,
                None => return,
            },
        }
    }
}

impl Drop for JsonArray {
    fn drop(&mut self) {
        if !self.0.is_empty() {
            drop_all(Children::Elements(mem::take(&mut self.0).into_iter()));
        }
    }
}

impl Drop for JsonObject {
    fn drop(&mut self) {
        if !self.members.is_empty() {
            drop_all(Children::Members(mem::take(&mut self.members).into_iter()));
        }
    }
}

/// A container in a copy, waiting to be filled from the container it copies.
type Unfilled<'a, 'b> = (&'a Node, &'b mut Node);

/// A copy of `node` as far as it is not a container; a container is left `Null`, to be filled
/// from `node` later.
fn copy_or_hold(node: &Node) -> Node {
    match node {
        Node::Null | Node::Array(_) | Node::Object(_) => Node::Null,
        Node::Bool(b) => Node::Bool(*b),
        Node::Number(lexeme) => Node::Number(lexeme.clone()),
        Node::String(s) => Node::String(s.clone()),
    }
}

fn is_container(node: &Node) -> bool {
    matches!(node, Node::Array(_) | Node::Object(_))
}

impl JsonArray {
    /// A copy of this array's own level: what is not a container is copied, and each container
    /// is held for `unfilled`.
    fn copy_level(&self) -> Self {
        Self(self.0.iter().map(copy_or_hold).collect())
    }

    fn containers<'a, 'b>(&'a self, copy: &'b mut Self, unfilled: &mut Vec<Unfilled<'a, 'b>>) {
        unfilled.extend(
            self.0
                .iter()
                .zip(copy.0.iter_mut())
                .filter(|(source, _)| is_container(source)),
        );
    }
}

impl JsonObject {
    /// A copy of this object's own level, as [`JsonArray::copy_level`] makes one, with the same
    /// names in the same order.
    fn copy_level(&self) -> Self {
        Self {
            members: self
                .members
                .iter()
                .map(|(name, value)| (name.clone(), copy_or_hold(value)))
                .collect(),
            by_name: self.by_name.clone(),
        }
    }

    fn containers<'a, 'b>(&'a self, copy: &'b mut Self, unfilled: &mut Vec<Unfilled<'a, 'b>>) {
        unfilled.extend(
            self.members
                .iter()
                .zip(copy.members.iter_mut())
                .map(|((_, source), (_, copy))| (source, copy))
                .filter(|(source, _)| is_container(source)),
        );
    }
}

/// Fills each container in `unfilled` with a copy of the one it was held for, a level at a time.
fn fill(mut unfilled: Vec<Unfilled<'_, '_>>) {
    while let Some((source, copy)) = unfilled.pop() {
        match source {
            Node::Array(array) => {
                *copy = Node::Array(array.copy_level());
                let Node::Array(copy) = copy else {
                    unreachable!()
                };
                array.containers(copy, &mut unfilled);
            }
            Node::Object(object) => {
                *copy = Node::Object(object.copy_level());
                let Node::Object(copy) = copy else {
                    unreachable!()
                };
                object.containers(copy, &mut unfilled);
            }
            _ => unreachable!("only containers are held"),
        }
    }
}

impl Clone for JsonArray {
    fn clone(&self) -> Self {
        let mut copy = self.copy_level();
        let mut unfilled = Vec::new();
        self.containers(&mut copy, &mut unfilled);
        fill(unfilled);
        copy
    }
}

impl Clone for JsonObject {
    fn clone(&self) -> Self {
        let mut copy = self.copy_level();
        let mut unfilled = Vec::new();
        self.containers(&mut copy, &mut unfilled);
        fill(unfilled);
        copy
    }
}

impl Clone for Node {
    fn clone(&self) -> Self {
        match self {
            Node::Array(array) => Node::Array(array.clone()),
            Node::Object(object) => Node::Object(object.clone()),
            other => copy_or_hold(other),
        }
    }
}

/// How many levels of arrays and objects `Debug` writes. It is a bound on the stack a format
/// takes, and on the text a pretty format writes, whose indent grows with each level; it has
/// nothing to do with how deeply `from_str` reads or a run goes into `lazy` decoders.
const SHOWN: usize = 32;

/// `node` as `Debug` writes it, with `levels` levels of arrays and objects still to be written.
struct Shown<'a> {
    node: &'a Node,
    levels: usize,
}

struct ShownArray<'a> {
    array: &'a JsonArray,
    levels: usize,
}

struct ShownObject<'a> {
    object: &'a JsonObject,
    levels: usize,
}

struct ShownMember<'a> {
    name: &'a str,
    value: Shown<'a>,
}

impl fmt::Debug for Shown<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.node {
            Node::Null => f.write_str("Null"),
            Node::Bool(b) => f.debug_tuple("Bool").field(b).finish(),
            Node::Number(lexeme) => f.debug_tuple("Number").field(lexeme).finish(),
            Node::String(s) => f.debug_tuple("String").field(s).finish(),
            Node::Array(array) => f
                .debug_tuple("Array")
                .field(&ShownArray {
                    array,
                    levels: self.levels,
                })
                .finish(),
            Node::Object(object) => f
                .debug_tuple("Object")
                .field(&ShownObject {
                    object,
                    levels: self.levels,
                })
                .finish(),
        }
    }
}

impl fmt::Debug for ShownArray<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut list = f.debug_list();
        if self.levels == 0 {
            return if self.array.0.is_empty() {
                list.finish()
            } else {
                list.finish_non_exhaustive()
            };
        }
        list.entries(self.array.0.iter().map(|node| Shown {
            node,
            levels: self.levels - 1,
        }))
        .finish()
    }
}

impl fmt::Debug for ShownObject<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let object = self.object;
        if self.levels == 0 && !object.members.is_empty() {
            return f.debug_struct("JsonObject").finish_non_exhaustive();
        }
        f.debug_struct("JsonObject")
            .field("members", &ShownMembers(self))
            .field("by_name", &object.by_name)
            .finish()
    }
}

struct ShownMembers<'a>(&'a ShownObject<'a>);

impl fmt::Debug for ShownMembers<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let ShownObject { object, levels } = self.0;
        f.debug_list()
            .entries(object.members.iter().map(|(name, node)| ShownMember {
                name,
                value: Shown {
                    node,
                    levels: levels.saturating_sub(1),
                },
            }))
            .finish()
    }
}

impl fmt::Debug for ShownMember<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("")
            .field(&self.name)
            .field(&self.value)
            .finish()
    }
}

impl fmt::Debug for Node {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        Shown {
            node: self,
            levels: SHOWN,
        }
        .fmt(f)
    }
}

impl fmt::Debug for JsonArray {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        ShownArray {
            array: self,
            levels: SHOWN,
        }
        .fmt(f)
    }
}

impl fmt::Debug for JsonObject {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        ShownObject {
            object: self,
            levels: SHOWN,
        }
        .fmt(f)
    }
}
