# Changelog

## Unreleased

### Changed

- Building a decoder checks every condition the Raoh Specification's catalogue puts on its
  arguments, and panics when one is broken: `range` whose start is above its end, `between`
  whose `from` is after its `to`, `one_of` given a value twice, and `contains_all` given no
  element. Before, such a decoder was built: `range(5..=1)` and a reversed `between` refused
  every value without saying why, `contains_all([])` took every list, and `one_of([1, 1, 2])`
  dropped the repeat without a word. Bounds are compared as the operation compares values:
  floats in the float order, where -0 is below +0 and NaN above everything, so a range may end
  at NaN; decimals by number, so `1.00..=1.0` is in order; offset date-times by instant alone.
  Values of `one_of` are compared by sameness, so -0 and +0 are two values and every NaN one.
  `contains_all` may still be given an element twice. A decoder that was built before and does
  not break one of these is unchanged.
- The values and names a form is given when it is built are kept sorted, checked to be distinct
  in one pass, and looked up by binary search, through one type, so that the sort, the check and
  the lookup always compare alike. `FloatDecoder::one_of` went over every allowed value for each
  value it decoded, `enum_of` over every name, and `discriminate` and `discriminate_by` of a
  `Vec` over every variant; building `enum_of`, `discriminate`, `discriminate_by` and an
  `ObjectEncoder` compared each name with every one before it. A list of n elements against n
  allowed values, names or tags took time in n squared, and so did building any of them from n.
- The methods of a public trait that are raoh's own, hidden from the documentation, take an
  argument that only raoh can make, so code outside the crate can no longer call them: those of
  `Variants`, `FieldSet`, `Alternatives`, `Float`, `Chronological` and `Integer`. A sealed trait
  stopped other crates implementing it, but not calling its methods through a bound such as
  `V: Variants`, and `decode_variant` on a tuple of variants panicked for a place it does not
  have. `Chronological::KEY` became such a method too. None of these was meant to be called, and
  no program that implements or names one of the traits is affected.
- A `Node` nests arrays and objects at most 128 deep, as deeply as `from_str` reads them, and
  `Node::depth` says how deep one is. A program could build one as deeply as it liked, and
  dropping, cloning, comparing, formatting or decoding it went a call deeper on the thread's
  stack for each level, so a node nested 100000 deep overflowed the stack: dropping input after a
  run had stopped in it aborted the process. Now the stack those operations take is bounded; on
  Linux, macOS and Windows every one of them on the deepest node fits in 256 KiB. Metadata keeps
  no such bound, so that how deep it nests never changes what a decoder gives: a `one_of` whose
  candidates fail deep inside one another still reports `one_of_failed`.
- `Node::Array` holds a `JsonArray` instead of a `Vec<Node>`. `JsonArray::new` and its `TryFrom`
  build one from a `Vec<Node>` and refuse, with `BuildError::TooDeep`, an element nested 128
  deep already. It derefs to `[Node]`, goes over its elements with `IntoIterator` by value or by
  reference, and gives the vector back with `into_vec`. It cannot be changed in place, as a
  `JsonObject` cannot: a program that pushed to or changed the vector of an array builds the
  vector and then the array, or takes it apart with `into_vec` first. `Elements` is no longer
  implemented for `Vec<Node>`, which is not a node.
- `JsonObject::new` gives a `BuildError` instead of a `String`: `NameTwice` with the name that is
  there twice, or `TooDeep`.
- `Elements::get` is `Elements::element`, and `Members::get` is `Members::member`. A type that
  has a `get` of its own, or derefs to one that has, as `JsonArray`, `JsonObject` and
  `serde_json`'s `Vec<Value>` and `Map` do, gave its own `get` or the trait's depending on whether
  the trait was in scope, and the two give different types. An implementation of either trait
  renames its `get`.
- `Serialize` of an `Issue` or `Issues` writes the members of each issue in the order `path`,
  `code`, `message`, `meta`, with or without `preserve_order`, and no longer builds a
  `serde_json::Value` first. Without `preserve_order` it wrote them sorted by name, as `to_json`
  still gives them, since a `serde_json::Value` keeps the members of an object sorted then.
- `Debug` of an array, object, list, record or issues writes 32 levels of them and `..` in place
  of what is below them (`[..]`, `JsonObject { .. }`, `{..}`, `Issues(..)`); above that it writes
  what the derived `Debug` wrote. Writing pretty takes time growing with the cube of the depth:
  issues 256 deep took 20 seconds and 15 MB.
- A run goes at most 128 `lazy` decoders deep along one chain of calls, as the Raoh
  Specification's `evaluation.md` fixes. A run that would enter the 129th stops there, before
  that `lazy` builds or runs its decoder, and reports the limit and the path of the `lazy` it did
  not enter. A stop is not an issue: `recover` and `recover_with` do not replace it, `one_of` does
  not try another candidate, and tuples, `object`, `strict`, `list` and `dict` neither gather it
  nor go on. Input nested deeper than that, or a `lazy` that reaches itself without reading any
  input, ran until the stack overflowed.
- A decode gives `Result<T, DecodeError>` instead of `Result<T, Issues>`. `DecodeError` is
  `Issues(Issues)` or `Stopped(Stopped)`; `into_issues`, `issues` and `stopped` take it apart, and
  `From<Issues>` and `From<Issue>` build one. No conversion goes from a `Stopped` to `Issues`. A
  `Decoder` of your own returns `DecodeError` from `decode_at`, a function given to `decoder_fn`
  returns it too, and both pass on the stop of a decoder they call, as `?` does. The function
  given to `and_then` still returns its own error, `E: Into<Issues>`.
- `Members` goes over the members with `try_each`, whose visitor gives `ControlFlow::Break` to end
  the walk, and an implementation of `Members` writes `try_each` instead of `each`; `each` is
  provided from it. A run that stops in the middle of a `dict` reads no member after the one it
  stopped at, and a strict decoder whose run stopped does not look at the input: `dict` went on
  over every member of the object without decoding them, and `strict` looked at the input before
  it passed the stop on.
- `Path` carries how many `lazy` decoders the run is inside. Its pointer and its text leave the
  count out, so an `Issue` or a `Stopped` keeps the location alone. A decode from `Path::ROOT`
  is a run of its own.
- The text an `Issue`, `Issues` or `Stopped` displays writes its path and message for a log, as
  the Raoh Specification's "Issues in a log" does: a backslash as two, a tab, line feed or
  carriage return as `\t`, `\n` or `\r`, and any other control character, a line or paragraph
  separator, or a character that overrides the bidirectional order (such as U+202E) as `\u{…}`;
  a path also writes a colon as `\u{3a}`, so the first colon of a line ends its path. A member
  name or a message from the input could make one issue display as two lines, forge another, or
  move the boundary between the path and the message. `Pointer`'s own text is unchanged.

### Fixed

- The message form of issues in metadata writes each issue's path and message as they are. It
  wrote them with the escapes of a log, so issues nested in a message that wrote them had every
  backslash doubled at each level, twice as many for each level deeper; the escapes are written
  once, by what writes the log. The Raoh Specification gives issues no message form.
- A `list` over an `Elements` whose `element` gives nothing at an index below `len` panics there,
  naming the index, and so does `iter`. They passed over that index, so every later element was
  decoded at the index before its own and its issues named the wrong element, and the list came
  out shorter than the array with nothing reported. A list reads each element at its own index.
- `Messages::from_properties` gives an error for a `\u` escape that leaves half a surrogate pair,
  in a key or a template. It wrote U+FFFD in its place, another sentence than the one written,
  and two keys that differed only there became one. It also refuses a `\u` followed by a sign,
  such as `\u+041`, which it read as `A` and `Properties.load` refuses. The syntax of a catalogue
  is that of `Properties.load`; its keys and templates are Unicode scalar values, which a Java
  string need not be.
- The crate requires `serde_json` 1.0.152 or later. With `arbitrary_precision`, earlier versions
  write the number `-0` as `0`, so `f64()` and `f32()` read a `-0` from `serde_json` as positive
  zero.

## 0.9.0 - 2026-10-05

The major and minor version are now the version of the Raoh Specification the crate follows, and
the patch part is the crate's own. The decoders follow the Raoh Specification 0.9, and
`scripts/conformance.sh` checks them against every case of its suite: core, encode, messages-en
and messages-ja are conformant.

notation199x is now the 0.2.0 release on crates.io instead of a commit of its repository.

What each decoder accepts and reports:

- A number is read from the text it was written with: `int` refuses `1.0`, `decimal` keeps the
  scale of `1.50`, `double` reads `-0` as -0, and an integer of any length is told from a float.
  `from_str` keeps that text; a `serde_json::Value` keeps it with the new `arbitrary_precision`
  feature.
- Each field of an `object` checks for itself that the input is an object: a required field of
  anything else, `null` and a missing member included, is `type_mismatch` with `expected` `object`
  at its own path, and an optional field reads it as not having the member. `object` reported one
  issue at its own path. `discriminate` reads its tag the same way.
- `with_default` gives the default for a null or missing input, looked at before the decoder runs.
  It gave the default whenever every issue was `required`, so an object missing a member was
  defaulted as a whole.
- `trim`, `non_blank`, `lowercase` and `uppercase` follow Unicode 18.0.0 through notation-199x,
  whatever Rust release the crate is built with, and lengths count Unicode scalar values.
- `email` accepts the specification's ASCII profile of RFC 5321's `Mailbox`; `ulid` takes either
  case and refuses a value past 128 bits; `uuid` reads only the hyphenated 8-4-4-4-12 form.
- `pattern` takes the specification's pattern language instead of the `regex` crate's syntax, and
  matches in one pass over the value.
- `url` reads an RFC 3986 URI with an `http` or `https` scheme and a host, and gives the text as
  written instead of the `url` crate's normalised URL.
- A float in a message is its canonical decimal at its own width: an `f32` bound of 0.1 is `0.1`.
- A template placeholder with no metadata entry stays as written, instead of passing the template
  over.
- `one_of_failed` keeps each candidate's issues as issues, so they are written in the language of
  the whole.

New:

- Decoders read a `Json`, which is `dyn raoh::json::Input`, a value of the specification's input
  model. `raoh::json::Node` is one, and `from_str` reads JSON text into it with raoh's own reader:
  every number keeps its text inside the node, and every object its members in the order written.
  A `serde_json::Value` is one too.
- The laws an implementation of `Same`, `Input`, `Elements` or `Members` has to keep, which sets,
  list constraints and field decoders rely on, are stated in their documentation, and tests check
  every implementation in the crate against them.
- `f32()`, `uri()`, `normalize`, `to_int`, `to_long`, `to_decimal`, `to_bool`, and the temporal
  conversions `instant`, `date`, `time`, `date_time` and `offset_date_time` with `before`, `after`
  and `between`.
- `Decimal`, of any precision with a 32-bit scale; `Date`, `Time`, `DateTime`, `OffsetDateTime`
  and `Instant`; `Uuid` and `Uri`. They replace `rust_decimal`, `uuid` and `url`, whose features
  are gone.
- `Same`, the value model's sameness, and `Set`, a set by it. `unique`, `contains`,
  `contains_all` and `to_set` compare by it, so they work on lists of floats and decimals as the
  value model compares them, and `to_set` gives a `Set`. Every value a decoder gives has it, maps
  and products of up to 16 values included; `same_by_eq!` gives it to a type of your own, such as
  the enum `enum_of` decodes into, and `meta_by_display!` gives such a type the message form
  `unique` and `contains` write it in.
- `contains`, `contains_all` and `to_set` on lists; `non_empty`, `min_size`, `max_size` and `size`
  on `dict`.
- `flat` fields, `strict(decoder, names)` around any decoder, `discriminate_by`,
  `recover_with`, and `enum_of(...).using(...)` and `literal(...).using(...)` with a message of
  their own.
- `Vec` alternatives for `one_of`, `Vec` variants for `discriminate`, and `Vec`s of boxed fields
  for `object`, for decoders whose parts are decided at run time.
- `raoh::encode`, with a string encoder and an object encoder of properties with defaults.

Cost:

- Reading JSON text with `from_str` allocates nothing for a number, and reading and decoding 1000
  doubles takes 35 µs, where `serde_json` with `arbitrary_precision` took 91 µs.
- Reading a number allocates nothing, and lower-casing, upper-casing and normalizing ASCII text
  do not look its characters up in Unicode's tables.
- `lazy` builds its decoder the first time it decodes and keeps it, where it built one for every
  value it decoded, compiling the patterns inside again each time: a tree of 1000 nodes with a
  `pattern` took 3.1 ms to decode and takes 61 µs.
- `pattern` keeps a matcher for each thread that decodes with it at once, with what its matches
  have worked out, so a value is matched in lookups.
- A strict decoder takes time in the members of its object, and `multiple_of` in the digits of the
  decimal, where both took time in their square. `tests/cost.rs` holds every decoder that goes
  over an input to time that grows with it once, and counts the allocations of reading numbers.

Breaking:

- A decoder is a `Decoder<Json>` rather than a `Decoder<serde_json::Value>`: write
  `impl Decoder<Json, Output = T>`. Decoding a `serde_json::Value` is written as before.
  `missing()` gives a `&'static Json`, and `is_missing` takes one.
- `from_str` reports a name written twice in one object, and arrays and objects nested more than
  128 deep, as `invalid_format`; its `column` counts characters from 1.
- `Lazy` is `Lazy<F, D>`, with the type of the decoder it keeps, and is no longer `Copy`.
- An issue's `meta` holds `MetaValue`s instead of `serde_json::Value`s.
- The features `regex`, `decimal`, `uuid` and `url` are removed; what they gave is always there.
- The MSRV is 1.88.
- `tests/compat`, which compared the decoders with Raoh for Java 0.8, is replaced by the
  specification's suite.

## 0.1.0 - 2026-09-27

First release: a Rust port of Raoh for decoding `serde_json::Value`.

- `Decoder` trait with `map`, `and_then`, `pipe`, `refine`, `with_default`, `recover` and `boxed`.
- Tuples of decoders combine independent parts and report the issues of all of them.
- `raoh::json`: `string`, `i32`, `i64`, `u32`, `u64`, `f64`, `bool` and, with the `decimal`
  feature, `decimal`, each with the constraints of Raoh for Java.
- `object`, `field`, `optional_field`, `presence_field`, `strict`, `list`, `nullable`, `dict`,
  `enum_of`, `literal`, `one_of`, `discriminate` and `lazy`.
- `Issue` and `Issues` with the codes and meta of Raoh for Java. An issue carries no sentence
  unless its creator gives one; the English and Japanese catalogues write it from the message key
  or code, and `Messages::from_properties` reads a Raoh for Java catalogue as it is.
