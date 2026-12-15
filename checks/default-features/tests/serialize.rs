//! What issues are written as, without `preserve_order`.

use raoh::json::prelude::*;
use raoh::{Issue, Issues};

#[test]
fn serialize_writes_path_code_message_and_meta_in_that_order() {
    let issues = Issues::from(Issue::new("too_short").with_meta("min", 3));
    assert_eq!(
        serde_json::to_string(&issues).unwrap(),
        r#"[{"path":"","code":"too_short","message":"must be at least 3 characters","meta":{"min":3}}]"#
    );
}

#[test]
fn to_json_gives_a_value_whose_members_serde_json_sorts() {
    // Without preserve_order, a serde_json::Value keeps the members of an object sorted by name.
    let issues = Issues::from(Issue::new("too_short").with_meta("min", 3));
    assert_eq!(
        serde_json::to_string(&issues.to_json()).unwrap(),
        r#"[{"code":"too_short","message":"must be at least 3 characters","meta":{"min":3},"path":""}]"#
    );
    assert_eq!(serde_json::to_value(&issues).unwrap(), issues.to_json());
}

#[test]
fn a_decode_reads_numbers_as_serde_json_kept_them() {
    assert_eq!(i64().decode(&json!(3)), Ok(3));
}
