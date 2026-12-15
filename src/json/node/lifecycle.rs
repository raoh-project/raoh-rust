//! Dropping, cloning and `Debug` for a [`Node`], none of which takes more stack for a deeper
//! node.
//!
//! A node can be nested as deeply as a program builds it, while the code the compiler would
//! generate for these goes one call deeper for each level and overflows the stack. Arrays and
//! objects, the containers that nest, are where each of them is written: `Node` itself implements
//! no `Drop`, so a program can still move a string or an array out of a node it matches.

use super::{JsonArray, JsonObject, Node};
use std::cell::Cell;
use std::fmt;
use std::iter::Zip;
use std::mem;
use std::slice;

/// The elements or members of a container being dropped, taken out of it, and the position of
/// the next one to look at.
enum Level {
    Elements(Vec<Node>, usize),
    Members(Vec<(String, Node)>, usize),
}

impl Level {
    /// The children of `node`, taken out of it so that dropping it drops no child, if it has any.
    fn take(node: &mut Node) -> Option<Self> {
        match node {
            Node::Array(array) if !array.0.is_empty() => {
                Some(Self::Elements(mem::take(&mut array.0), 0))
            }
            Node::Object(object) if !object.members.is_empty() => {
                Some(Self::Members(mem::take(&mut object.members), 0))
            }
            _ => None,
        }
    }

    /// The children of the next container on this level that has any, taken out of it. What is
    /// not a container is passed over where it is, and dropped with the level's vector.
    fn next_below(&mut self) -> Option<Self> {
        match self {
            Self::Elements(elements, at) => {
                let found = elements[*at..].iter().position(has_children)?;
                *at += found + 1;
                Self::take(&mut elements[*at - 1])
            }
            Self::Members(members, at) => {
                let found = members[*at..].iter().position(|(_, n)| has_children(n))?;
                *at += found + 1;
                Self::take(&mut members[*at - 1].1)
            }
        }
    }

    fn is_done(&self) -> bool {
        match self {
            Self::Elements(elements, at) => *at == elements.len(),
            Self::Members(members, at) => *at == members.len(),
        }
    }
}

#[inline]
fn has_children(node: &Node) -> bool {
    match node {
        Node::Array(array) => !array.0.is_empty(),
        Node::Object(object) => !object.members.is_empty(),
        _ => false,
    }
}

/// Drops `level` and everything below it. Each container is emptied before it is dropped, and a
/// level is dropped only once every container on it is empty, so dropping its vector goes no
/// deeper. A level waits on `waiting` while one below it is dropped only if it has a rest: a chain
/// with one container on each level, last on its level, waits on nothing.
fn drop_all(mut level: Level) {
    let mut waiting = Vec::new();
    loop {
        match level.next_below() {
            Some(below) => {
                let above = mem::replace(&mut level, below);
                if !above.is_done() {
                    waiting.push(above);
                }
            }
            None => match waiting.pop() {
                Some(rest) => level = rest,
                None => return,
            },
        }
    }
}

/// How many levels of containers are dropped or cloned by calls that go one deeper for each
/// level, before what is below them is left to [`drop_all`] or [`fill`]. Most nodes are
/// shallower, and are dropped and cloned as the derived `Drop` and `Clone` did, and as fast:
/// going down by calls keeps no level aside, and goes over each level once, where `drop_all`
/// and `fill` go over it again for its containers. The stack this takes is bounded by this, not
/// by the depth of the node.
const RECURSED: usize = 64;

thread_local! {
    /// How many containers this thread is dropping inside one another.
    static DROPPING: Cell<usize> = const { Cell::new(0) };
}

/// Drops `children`, taken out of a container being dropped. While fewer than [`RECURSED`]
/// containers are being dropped inside one another on this thread, `children` are dropped as
/// the compiler drops a vector, which goes over it once and one call deeper for each container
/// in it; from there on, [`drop_all`] drops them, with no more stack for a deeper one.
///
/// The count is kept for the thread because the compiler's drop of a vector cannot pass one on.
/// Dropping a node frees memory and runs no code of a program's, so it does not panic and the
/// count is always set back; were it left high, later drops would only go to `drop_all` sooner.
#[inline]
fn drop_children<T>(children: Vec<T>, level: impl FnOnce(Vec<T>) -> Level) {
    DROPPING.with(|dropping| {
        let depth = dropping.get();
        if depth == RECURSED {
            drop_all(level(children));
        } else {
            dropping.set(depth + 1);
            drop(children);
            dropping.set(depth);
        }
    });
}

impl Drop for JsonArray {
    #[inline]
    fn drop(&mut self) {
        if !self.0.is_empty() {
            drop_children(mem::take(&mut self.0), |c| Level::Elements(c, 0));
        }
    }
}

impl Drop for JsonObject {
    #[inline]
    fn drop(&mut self) {
        if !self.members.is_empty() {
            drop_children(mem::take(&mut self.members), |c| Level::Members(c, 0));
        }
    }
}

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

/// A copy of `node` as [`copy_or_hold`] makes one, counting in `held` each container left `Null`.
fn copy_counting(node: &Node, held: &mut usize) -> Node {
    *held += usize::from(matches!(node, Node::Array(_) | Node::Object(_)));
    copy_or_hold(node)
}

impl JsonArray {
    /// A copy of this array's own level, in which what is not a container is copied and each
    /// container is left `Null`, and how many containers it left.
    fn copy_level(&self) -> (Self, usize) {
        let mut held = 0;
        let copy = self.0.iter().map(|n| copy_counting(n, &mut held)).collect();
        (Self(copy), held)
    }
}

impl JsonObject {
    /// A copy of this object's own level, as [`JsonArray::copy_level`] makes one, with the same
    /// names in the same order.
    fn copy_level(&self) -> (Self, usize) {
        let mut held = 0;
        let members = self
            .members
            .iter()
            .map(|(name, value)| (name.clone(), copy_counting(value, &mut held)))
            .collect();
        let copy = Self {
            members,
            by_name: self.by_name.clone(),
        };
        (copy, held)
    }
}

type Member = (String, Node);

/// The children of a container and of its copy, side by side, from the next one to fill on, and
/// how many containers among them are still to be filled.
struct Pairs<'a, 'b> {
    children: Children<'a, 'b>,
    held: usize,
}

enum Children<'a, 'b> {
    Elements(Zip<slice::Iter<'a, Node>, slice::IterMut<'b, Node>>),
    Members(Zip<slice::Iter<'a, Member>, slice::IterMut<'b, Member>>),
}

impl<'a, 'b> Pairs<'a, 'b> {
    fn of_array(source: &'a JsonArray, copy: &'b mut JsonArray, held: usize) -> Self {
        let children = Children::Elements(source.0.iter().zip(copy.0.iter_mut()));
        Self { children, held }
    }

    fn of_object(source: &'a JsonObject, copy: &'b mut JsonObject, held: usize) -> Self {
        let children = Children::Members(source.members.iter().zip(copy.members.iter_mut()));
        Self { children, held }
    }

    /// The next container to fill and the `Null` it left in the copy, passing over what is
    /// copied already. A level with no container left is not looked at further.
    fn next(&mut self) -> Option<(&'a Node, &'b mut Node)> {
        if self.held == 0 {
            return None;
        }
        let is_container =
            |(source, _): &(&Node, &mut Node)| matches!(source, Node::Array(_) | Node::Object(_));
        let next = match &mut self.children {
            Children::Elements(pairs) => pairs.find(is_container),
            Children::Members(pairs) => pairs
                .map(|((_, source), (_, copy))| (source, copy))
                .find(is_container),
        };
        self.held -= 1;
        next
    }

    fn is_done(&self) -> bool {
        self.held == 0
    }
}

/// Fills each container `pairs` left `Null` with a copy of the one it was held for, and so on
/// below it. A level waits on `waiting` while one below it is filled only if it has a container
/// still to fill, as in [`drop_all`].
fn fill(mut pairs: Pairs<'_, '_>) {
    let mut waiting = Vec::new();
    loop {
        let below = match pairs.next() {
            Some((Node::Array(source), copy)) => {
                let (level, held) = source.copy_level();
                *copy = Node::Array(level);
                let Node::Array(copy) = copy else {
                    unreachable!()
                };
                Pairs::of_array(source, copy, held)
            }
            Some((Node::Object(source), copy)) => {
                let (level, held) = source.copy_level();
                *copy = Node::Object(level);
                let Node::Object(copy) = copy else {
                    unreachable!()
                };
                Pairs::of_object(source, copy, held)
            }
            Some(_) => unreachable!("only containers are filled"),
            None => match waiting.pop() {
                Some(rest) => {
                    pairs = rest;
                    continue;
                }
                None => return,
            },
        };
        let above = mem::replace(&mut pairs, below);
        if !above.is_done() {
            waiting.push(above);
        }
    }
}

fn clone_node(node: &Node, levels: usize) -> Node {
    match node {
        Node::Array(array) => Node::Array(clone_array(array, levels)),
        Node::Object(object) => Node::Object(clone_object(object, levels)),
        other => copy_or_hold(other),
    }
}

fn clone_array(array: &JsonArray, levels: usize) -> JsonArray {
    if levels == 0 {
        let (mut copy, held) = array.copy_level();
        if held > 0 {
            fill(Pairs::of_array(array, &mut copy, held));
        }
        return copy;
    }
    JsonArray(array.0.iter().map(|n| clone_node(n, levels - 1)).collect())
}

fn clone_object(object: &JsonObject, levels: usize) -> JsonObject {
    if levels == 0 {
        let (mut copy, held) = object.copy_level();
        if held > 0 {
            fill(Pairs::of_object(object, &mut copy, held));
        }
        return copy;
    }
    JsonObject {
        members: object
            .members
            .iter()
            .map(|(name, n)| (name.clone(), clone_node(n, levels - 1)))
            .collect(),
        by_name: object.by_name.clone(),
    }
}

impl Clone for JsonArray {
    fn clone(&self) -> Self {
        clone_array(self, RECURSED)
    }
}

impl Clone for JsonObject {
    fn clone(&self) -> Self {
        clone_object(self, RECURSED)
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
