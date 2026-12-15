//! The conditions the catalogue puts on the arguments of a form, under `requires`, checked against
//! raoh itself rather than the binder. spec/decoder-language.md says a form that breaks one is not
//! a decoder, and a case that holds one is rejected, so no case of the suite reaches them: the
//! suite cannot tell whether raoh builds such a decoder. Here each condition of each form, on each
//! kind of receiver, has a probe that builds one breaking it, which has to panic naming the
//! condition, and one meeting it, which has to build. The conditions of the catalogue and those
//! the probes cover have to be the same, so that a condition the specification adds, moves to
//! another receiver or drops is a failure until a probe follows it.
//!
//! A probe builds and never decodes: a check that waited for the input would let the probe's
//! build pass.

use crate::forms;
use raoh::encode;
use raoh::json::{
    JsonDecoderExt, decimal, enum_of, f32, f64, field, flat, i32, i64, object, string,
};
use raoh::{Date, DateTime, Decimal, Instant, OffsetDateTime, Time};
use serde_json::Value;
use std::collections::BTreeSet;
use std::ops::RangeInclusive;
use std::panic::{AssertUnwindSafe, catch_unwind};

/// One condition on the arguments of a form on one kind of receiver, as the catalogue names it:
/// the feature, such as `operation.int32.range`, the check, such as `ordered`, and the arguments
/// it is on.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Contract {
    pub feature: String,
    pub check: String,
    pub args: Vec<String>,
}

/// Every condition the catalogue puts on the arguments of a form.
pub fn in_catalog(operations: &Value) -> Result<BTreeSet<Contract>, String> {
    let mut out = BTreeSet::new();
    for (feature, entry) in forms(operations)? {
        for requirement in entry["requires"].as_array().into_iter().flatten() {
            let check = requirement["check"]
                .as_str()
                .ok_or_else(|| format!("{feature}: a requires entry has no check"))?;
            let args = requirement["args"]
                .as_array()
                .ok_or_else(|| format!("{feature}: requires {check} names no arguments"))?
                .iter()
                .map(|a| a.as_str().map(str::to_owned))
                .collect::<Option<Vec<_>>>()
                .ok_or_else(|| format!("{feature}: requires {check} names a non-string"))?;
            out.insert(Contract {
                feature: feature.clone(),
                check: check.to_owned(),
                args,
            });
        }
    }
    Ok(out)
}

/// A condition of the catalogue and how raoh is held to it.
pub struct Probe {
    pub feature: &'static str,
    pub check: &'static str,
    pub args: &'static [&'static str],
    /// What the panic of `breaks` says.
    pub says: &'static str,
    /// Builds a decoder, or encoder, whose arguments break the condition.
    pub breaks: fn(),
    /// Builds one whose arguments meet it, at its edge where the condition has one.
    pub meets: fn(),
}

impl Probe {
    fn contract(&self) -> Contract {
        Contract {
            feature: self.feature.to_owned(),
            check: self.check.to_owned(),
            args: self.args.iter().map(|&a| a.to_owned()).collect(),
        }
    }

    /// What is wrong with how raoh builds this form, if anything.
    fn run(&self) -> Option<String> {
        let name = format!("{} requires {}", self.feature, self.check);
        match catch_unwind(AssertUnwindSafe(self.breaks)) {
            Ok(()) => return Some(format!("{name}: an argument that breaks it was built")),
            Err(payload) => {
                let said = crate::panic_text(payload);
                if !said.contains(self.says) {
                    return Some(format!(
                        "{name}: breaking it panicked with {said:?}, not {:?}",
                        self.says
                    ));
                }
            }
        }
        catch_unwind(AssertUnwindSafe(self.meets))
            .err()
            .map(|payload| {
                format!(
                    "{name}: an argument that meets it was refused: {}",
                    crate::panic_text(payload)
                )
            })
    }
}

/// Holds raoh to every condition of the catalogue: an error lists each condition with no probe,
/// each probe of a condition the catalogue does not have, and each probe raoh fails.
pub fn verify(operations: &Value) -> Result<(), String> {
    verify_with(operations, PROBES)
}

fn verify_with(operations: &Value, probes: &[Probe]) -> Result<(), String> {
    let wanted = in_catalog(operations)?;
    let mut probed = BTreeSet::new();
    let mut wrong = Vec::new();
    for probe in probes {
        if !probed.insert(probe.contract()) {
            wrong.push(format!(
                "{} requires {}: probed twice",
                probe.feature, probe.check
            ));
        }
    }
    for c in wanted.difference(&probed) {
        wrong.push(format!(
            "{} requires {} on {}: no probe",
            c.feature,
            c.check,
            c.args.join(", ")
        ));
    }
    for c in probed.difference(&wanted) {
        wrong.push(format!(
            "{} requires {} on {}: not in the catalogue",
            c.feature,
            c.check,
            c.args.join(", ")
        ));
    }
    wrong.extend(probes.iter().filter_map(Probe::run));
    if wrong.is_empty() {
        Ok(())
    } else {
        Err(format!(
            "the requires conditions of the catalogue:\n  {}",
            wrong.join("\n  ")
        ))
    }
}

/// A range from `start` to `end`, though `end` is below it.
fn reversed<T>(start: T, end: T) -> RangeInclusive<T> {
    RangeInclusive::new(start, end)
}

fn dec(text: &str) -> Decimal {
    text.parse().unwrap()
}

fn instant(text: &str) -> Instant {
    text.parse().unwrap()
}

fn date(text: &str) -> Date {
    text.parse().unwrap()
}

fn time(text: &str) -> Time {
    text.parse().unwrap()
}

fn datetime(text: &str) -> DateTime {
    text.parse().unwrap()
}

fn offset(text: &str) -> OffsetDateTime {
    text.parse().unwrap()
}

const ORDERED: &str = "requires ordered bounds";
const DISTINCT: &str = "requires distinct allowed values";
const NONZERO: &str = "divisor must not be zero";

pub const PROBES: &[Probe] = &[
    Probe {
        feature: "operation.int32.range",
        check: "ordered",
        args: &["min", "max"],
        says: ORDERED,
        breaks: || drop(i32().range(reversed(5, 1))),
        meets: || drop(i32().range(3..=3)),
    },
    Probe {
        feature: "operation.int64.range",
        check: "ordered",
        args: &["min", "max"],
        says: ORDERED,
        breaks: || drop(i64().range(reversed(0, -1))),
        meets: || drop(i64().range(-1..=-1)),
    },
    Probe {
        feature: "operation.float32.range",
        check: "ordered",
        args: &["min", "max"],
        says: ORDERED,
        breaks: || drop(f32().range(reversed(0.0, -0.0))),
        meets: || drop(f32().range(-0.0..=f32::NAN)),
    },
    Probe {
        feature: "operation.float64.range",
        check: "ordered",
        args: &["min", "max"],
        says: ORDERED,
        breaks: || drop(f64().range(reversed(f64::NAN, 1.0))),
        meets: || drop(f64().range(f64::NAN..=f64::NAN)),
    },
    Probe {
        feature: "operation.decimal.range",
        check: "ordered",
        args: &["min", "max"],
        says: ORDERED,
        breaks: || drop(decimal().range(dec("1.01")..=dec("1"))),
        meets: || drop(decimal().range(dec("1.00")..=dec("1.0"))),
    },
    Probe {
        feature: "operation.instant.between",
        check: "ordered",
        args: &["from", "to"],
        says: ORDERED,
        breaks: || {
            drop(string().instant().between(
                instant("2024-01-01T00:00:00.000000001Z"),
                instant("2024-01-01T00:00:00Z"),
            ))
        },
        meets: || {
            drop(string().instant().between(
                instant("2024-01-01T00:00:00Z"),
                instant("2024-01-01T00:00:00Z"),
            ))
        },
    },
    Probe {
        feature: "operation.date.between",
        check: "ordered",
        args: &["from", "to"],
        says: ORDERED,
        breaks: || {
            drop(
                string()
                    .date()
                    .between(date("2024-01-02"), date("2024-01-01")),
            )
        },
        meets: || {
            drop(
                string()
                    .date()
                    .between(date("2024-01-01"), date("2024-01-02")),
            )
        },
    },
    Probe {
        feature: "operation.time.between",
        check: "ordered",
        args: &["from", "to"],
        says: ORDERED,
        breaks: || drop(string().time().between(time("10:00:01"), time("10:00:00"))),
        meets: || drop(string().time().between(time("10:00:00"), time("10:00:00"))),
    },
    Probe {
        feature: "operation.datetime.between",
        check: "ordered",
        args: &["from", "to"],
        says: ORDERED,
        breaks: || {
            drop(string().date_time().between(
                datetime("2024-01-01T00:00:01"),
                datetime("2024-01-01T00:00:00"),
            ))
        },
        meets: || {
            drop(string().date_time().between(
                datetime("2024-01-01T00:00:00"),
                datetime("2024-01-01T00:00:01"),
            ))
        },
    },
    Probe {
        feature: "operation.offset_datetime.between",
        check: "ordered",
        args: &["from", "to"],
        says: ORDERED,
        // 09:00Z is after 10:00+02:00, which is 08:00Z, though its local time is earlier.
        breaks: || {
            drop(string().offset_date_time().between(
                offset("2024-01-01T09:00:00Z"),
                offset("2024-01-01T10:00:00+02:00"),
            ))
        },
        meets: || {
            drop(string().offset_date_time().between(
                offset("2024-01-01T10:00:00+01:00"),
                offset("2024-01-01T09:00:00Z"),
            ))
        },
    },
    Probe {
        feature: "operation.int32.oneOf",
        check: "distinct",
        args: &["allowed"],
        says: DISTINCT,
        breaks: || drop(i32().one_of([1, 2, 1])),
        meets: || drop(i32().one_of([2, 1])),
    },
    Probe {
        feature: "operation.int64.oneOf",
        check: "distinct",
        args: &["allowed"],
        says: DISTINCT,
        breaks: || drop(i64().one_of([7, 7])),
        meets: || drop(i64().one_of([])),
    },
    Probe {
        feature: "operation.float32.oneOf",
        check: "distinct",
        args: &["allowed"],
        says: DISTINCT,
        breaks: || drop(f32().one_of([f32::NAN, 1.0, -f32::NAN])),
        meets: || drop(f32().one_of([-0.0, 0.0, f32::NAN])),
    },
    Probe {
        feature: "operation.float64.oneOf",
        check: "distinct",
        args: &["allowed"],
        says: DISTINCT,
        breaks: || drop(f64().one_of([-0.0, 1.0, -0.0])),
        meets: || drop(f64().one_of([0.0, -0.0])),
    },
    Probe {
        feature: "operation.string.oneOf",
        check: "distinct",
        args: &["allowed"],
        says: DISTINCT,
        breaks: || drop(string().one_of(["a", "b", "a"])),
        meets: || drop(string().one_of(["a", "A"])),
    },
    Probe {
        feature: "operation.int32.multipleOf",
        check: "nonzero",
        args: &["divisor"],
        says: NONZERO,
        breaks: || drop(i32().multiple_of(0)),
        meets: || drop(i32().multiple_of(-1)),
    },
    Probe {
        feature: "operation.int64.multipleOf",
        check: "nonzero",
        args: &["divisor"],
        says: NONZERO,
        breaks: || drop(i64().multiple_of(0)),
        meets: || drop(i64().multiple_of(1)),
    },
    Probe {
        feature: "operation.decimal.multipleOf",
        check: "nonzero",
        args: &["divisor"],
        says: NONZERO,
        breaks: || drop(decimal().multiple_of(dec("-0.00"))),
        meets: || drop(decimal().multiple_of(dec("0.01"))),
    },
    Probe {
        feature: "operation.list.containsAll",
        check: "nonempty",
        args: &["elements"],
        says: "requires nonempty elements",
        breaks: || drop(i64().list().contains_all([])),
        meets: || drop(i64().list().contains_all([1, 1])),
    },
    Probe {
        feature: "operation.string.pattern",
        check: "pattern",
        args: &["regex"],
        says: "is not a pattern",
        breaks: || drop(string().pattern(r"(a)\1")),
        meets: || drop(string().pattern(r"(a)\d")),
    },
    Probe {
        feature: "decoder.enum",
        check: "distinct_ascii_fold",
        args: &["symbols"],
        says: "under ASCII case folding appear twice",
        breaks: || drop(enum_of([("red", 1), ("RED", 2)])),
        meets: || drop(enum_of([("red", 1), ("réd", 2)])),
    },
    Probe {
        feature: "decoder.strictObject",
        check: "named_fields",
        args: &["fields"],
        says: "cannot have a flat field",
        breaks: || drop(object((field("a", i32()), flat(object(field("b", i32()))))).strict()),
        meets: || drop(object((field("a", i32()), field("b", i32()))).strict()),
    },
    Probe {
        feature: "encoder.object",
        check: "distinct_members",
        args: &["properties"],
        says: "two properties write the member",
        breaks: || {
            drop(
                encode::object::<String>()
                    .property("a", String::clone, encode::string())
                    .property("a", String::clone, encode::string()),
            )
        },
        meets: || {
            drop(
                encode::object::<String>()
                    .property("a", String::clone, encode::string())
                    .property("A", String::clone, encode::string()),
            )
        },
    },
];

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Map, json};
    use std::collections::BTreeMap;

    /// A catalogue whose only conditions are `contracts`: one form for each feature, each
    /// operation on one receiver.
    fn catalogue(contracts: &BTreeSet<Contract>) -> Value {
        let mut forms: BTreeMap<&str, Vec<Value>> = BTreeMap::new();
        for c in contracts {
            forms
                .entry(c.feature.as_str())
                .or_default()
                .push(json!({ "check": c.check, "args": c.args }));
        }
        let mut sections = Map::new();
        let mut operations = Vec::new();
        for (feature, requires) in forms {
            let parts: Vec<&str> = feature.splitn(3, '.').collect();
            match parts[..] {
                ["operation", kind, name] => {
                    let receiver = if kind == "list" { "list<E>" } else { kind };
                    operations.push(json!({
                        "name": name, "receivers": [receiver], "requires": requires
                    }));
                }
                [prefix, name] => {
                    let section = match prefix {
                        "decoder" => "constructors",
                        "encoder" => "encoders",
                        other => panic!("no section for {other}"),
                    };
                    sections
                        .entry(section)
                        .or_insert_with(|| json!({}))
                        .as_object_mut()
                        .unwrap()
                        .insert(name.to_owned(), json!({ "requires": requires }));
                }
                _ => panic!("{feature}"),
            }
        }
        sections.insert("operations".into(), Value::Array(operations));
        Value::Object(sections)
    }

    fn probed() -> BTreeSet<Contract> {
        PROBES.iter().map(Probe::contract).collect()
    }

    #[test]
    fn raoh_meets_every_probe_on_a_catalogue_of_them() {
        assert_eq!(PROBES.len(), probed().len());
        verify(&catalogue(&probed())).unwrap();
    }

    #[test]
    fn an_operation_receiving_a_receiver_kind_is_one_feature_per_receiver() {
        let operations = json!({ "operations": [{
            "name": "range",
            "receivers": ["int32", "decimal"],
            "requires": [{ "check": "ordered", "args": ["min", "max"] }],
        }, {
            "name": "containsAll",
            "receivers": ["list<E>"],
            "requires": [{ "check": "nonempty", "args": ["elements"] }],
        }]});
        let features: Vec<String> = in_catalog(&operations)
            .unwrap()
            .into_iter()
            .map(|c| c.feature)
            .collect();
        assert_eq!(
            features,
            [
                "operation.decimal.range",
                "operation.int32.range",
                "operation.list.containsAll"
            ]
        );
    }

    #[test]
    fn two_forms_with_one_feature_id_are_refused_rather_than_taken_for_one() {
        let ordered = json!([{ "check": "nonempty", "args": ["elements"] }]);
        let operations = json!({ "operations": [
            { "name": "containsAll", "receivers": ["list<E>"], "requires": ordered },
            { "name": "containsAll", "receivers": ["list<string>"], "requires": [] },
        ]});
        let error = in_catalog(&operations).unwrap_err();
        assert!(error.contains("operation.list.containsAll"), "{error}");
    }

    #[test]
    fn each_condition_of_a_form_is_a_contract_of_its_own() {
        let operations = json!({ "constructors": { "pair": { "requires": [
            { "check": "ordered", "args": ["min", "max"] },
            { "check": "distinct", "args": ["min", "max"] },
        ]}}});
        let checks: Vec<String> = in_catalog(&operations)
            .unwrap()
            .into_iter()
            .map(|c| c.check)
            .collect();
        assert_eq!(checks, ["distinct", "ordered"]);
    }

    #[test]
    fn a_condition_the_catalogue_adds_has_no_probe() {
        let mut wanted = probed();
        // A condition on a receiver the probes do not cover yet, and one that is new.
        wanted.insert(Contract {
            feature: "operation.decimal.oneOf".into(),
            check: "distinct".into(),
            args: vec!["allowed".into()],
        });
        wanted.insert(Contract {
            feature: "operation.string.minLength".into(),
            check: "nonnegative".into(),
            args: vec!["min".into()],
        });
        let error = verify(&catalogue(&wanted)).unwrap_err();
        assert!(
            error.contains("operation.decimal.oneOf requires distinct on allowed: no probe"),
            "{error}"
        );
        assert!(
            error.contains("operation.string.minLength requires nonnegative on min: no probe"),
            "{error}"
        );
    }

    #[test]
    fn a_condition_the_catalogue_drops_or_changes_is_not_in_it() {
        let mut wanted = probed();
        let range = Contract {
            feature: "operation.int32.range".into(),
            check: "ordered".into(),
            args: vec!["min".into(), "max".into()],
        };
        assert!(wanted.remove(&range));
        let error = verify(&catalogue(&wanted)).unwrap_err();
        assert!(
            error.contains(
                "operation.int32.range requires ordered on min, max: not in the catalogue"
            ),
            "{error}"
        );

        wanted.insert(Contract {
            args: vec!["max".into(), "min".into()],
            ..range
        });
        let error = verify(&catalogue(&wanted)).unwrap_err();
        assert!(error.contains("on max, min: no probe"), "{error}");
        assert!(
            error.contains("on min, max: not in the catalogue"),
            "{error}"
        );
    }

    fn probe(breaks: fn(), meets: fn()) -> Probe {
        Probe {
            feature: "operation.int32.range",
            check: "ordered",
            args: &["min", "max"],
            says: ORDERED,
            breaks,
            meets,
        }
    }

    fn one(p: Probe) -> Result<(), String> {
        let wanted = BTreeSet::from([p.contract()]);
        verify_with(&catalogue(&wanted), &[p])
    }

    #[test]
    fn a_probe_fails_when_raoh_builds_what_breaks_it() {
        let error = one(probe(|| drop(i32().range(1..=5)), || ())).unwrap_err();
        assert!(
            error.contains("an argument that breaks it was built"),
            "{error}"
        );
    }

    #[test]
    fn a_probe_fails_when_raoh_refuses_what_meets_it() {
        let error = one(probe(
            || drop(i32().range(reversed(5, 1))),
            || drop(i32().range(reversed(2, 1))),
        ))
        .unwrap_err();
        assert!(
            error.contains("an argument that meets it was refused"),
            "{error}"
        );
    }

    #[test]
    fn a_probe_fails_when_raoh_panics_for_another_reason() {
        let error = one(probe(|| panic!("something else"), || ())).unwrap_err();
        assert!(
            error.contains("panicked with \"something else\""),
            "{error}"
        );
    }
}
