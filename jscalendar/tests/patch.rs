//! The application of patches.

use jscalendar::PatchObject;
use proptest::prelude::*;
use serde_json::{Value, json};

fn apply(object: &Value, patch: Value) -> Result<Value, String> {
    let patch = PatchObject::from_map(patch.as_object().unwrap());
    let result = patch.apply(object.as_object().unwrap());
    result.map(Value::Object).map_err(|error| error.to_string())
}

fn object() -> Value {
    json!({"a": 1, "b": {"c": {"d": 2}, "x/y~z": 3}, "e": [{"f": 4}, 5]})
}

#[test]
fn patches_replace_add_and_remove() {
    let check = |patch: Value, expected: Value| {
        assert_eq!(apply(&object(), patch.clone()), Ok(expected), "{patch}");
    };
    check(json!({}), object());
    check(
        json!({"a": null, "b/c/d": 7, "b/new": {"g": 8}, "e/0/f": null, "e/1": 6}),
        json!({"b": {"c": {"d": 7}, "new": {"g": 8}, "x/y~z": 3}, "e": [{}, 6]}),
    );
    check(json!({"missing": null}), object());
}

#[test]
fn escapes() {
    let patched = apply(&object(), json!({"b/x~1y~0z": 9})).unwrap();
    assert_eq!(patched["b"]["x/y~z"], 9);
}

#[test]
fn invalid_patches() {
    let check = |patch: Value, expected: &str| {
        let error = apply(&object(), patch).unwrap_err();
        assert_eq!(error, format!("invalid patch for {expected}"));
    };
    let invalid = |pointer: &str| format!("{pointer:?}: this is not a valid path");
    for pointer in ["", "/a", "a~", "a~2", "b/~"] {
        check(json!({ pointer: 1 }), &invalid(pointer));
    }
    let missing = |pointer: &str| format!("{pointer:?}: there is nothing with this path");
    for pointer in [
        "x/y", "a/b", "b/c/d/e", "e/2", "e/2/f", "e/-", "e/01", "e/x", "e/+1",
    ] {
        check(json!({ pointer: 1 }), &missing(pointer));
    }
    check(json!({"x/y": null}), &missing("x/y"));
    check(
        json!({"e/1": null}),
        "\"e/1\": items cannot be removed from an array",
    );
    check(
        json!({"b": {}, "b/c": 1}),
        "\"b/c\": this overlaps with the patch for \"b\"",
    );
    check(
        json!({"b/c": {}, "b/c/d": 1, "b/b": 1}),
        "\"b/c/d\": this overlaps with the patch for \"b/c\"",
    );
}

#[test]
fn names_with_a_common_start_do_not_overlap() {
    let patched = apply(&json!({"a": {}}), json!({"a/b": 1, "ab": 2, "a.b": 3}));
    assert_eq!(patched, Ok(json!({"a": {"b": 1}, "ab": 2, "a.b": 3})));
}

#[test]
fn patches_cannot_be_applied_partially() {
    let original = object();
    assert!(apply(&original, json!({"a": 2, "x/y": 3})).is_err());
    assert_eq!(original, object());
}

proptest! {
    /// A patch determines what is found at its path.
    #[test]
    fn patched_values_are_found(
        keys in prop::collection::vec("[a-c/~]{1,3}", 1..4),
        value in 0..100,
    ) {
        let mut object = json!({});
        for key in keys[1..].iter().rev() {
            object = json!({ key: object });
        }
        let object = json!({"x": object});
        let escape = |key: &String| key.replace('~', "~0").replace('/', "~1");
        let mut tokens: Vec<_> = vec!["x".to_owned()];
        tokens.extend(keys[1..].iter().map(escape));
        tokens.push(escape(&keys[0]));
        let pointer = tokens.join("/");

        let patched = apply(&object, json!({ &pointer: value })).unwrap();
        // This is the implementation of JSON pointers by `serde_json`.
        prop_assert_eq!(patched.pointer(&format!("/{pointer}")), Some(&json!(value)));
        prop_assert_eq!(apply(&patched, json!({ &pointer: null })), Ok(object));
    }
}
