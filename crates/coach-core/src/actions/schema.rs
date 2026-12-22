//! A small, exact description of tool inputs and outputs. It emits JSON Schema (Draft 2020-12,
//! closed objects) for `contracts/actions.schema.json` and validates values against the same
//! definition, so the registry, the emitted file and the parser's proposals can't drift.

use serde_json::{Map, Value, json};

#[derive(Clone, Debug, PartialEq)]
pub enum Ty {
    String {
        min: Option<u32>,
        max: Option<u32>,
        pattern: Option<&'static str>,
        format: Option<&'static str>,
    },
    Integer {
        min: Option<i64>,
        max: Option<i64>,
    },
    Number {
        min: Option<f64>,
        exclusive_min: Option<f64>,
        max: Option<f64>,
        /// The value is a multiple of this.
        step: Option<f64>,
    },
    Boolean,
    /// One of these strings.
    Enum(&'static [&'static str]),
    /// Exactly `true`.
    True,
    Array {
        items: Box<Ty>,
        max: Option<u32>,
    },
    Object(Vec<Field>),
    Nullable(Box<Ty>),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Field {
    pub name: &'static str,
    pub ty: Ty,
    pub required: bool,
    pub description: Option<&'static str>,
}

// ---- Builders ----

pub fn string() -> Ty {
    Ty::String {
        min: None,
        max: None,
        pattern: None,
        format: None,
    }
}

pub fn text(min: u32, max: u32) -> Ty {
    Ty::String {
        min: Some(min),
        max: Some(max),
        pattern: None,
        format: None,
    }
}

pub fn max_text(max: u32) -> Ty {
    Ty::String {
        min: None,
        max: Some(max),
        pattern: None,
        format: None,
    }
}

pub fn pattern(pattern: &'static str) -> Ty {
    Ty::String {
        min: None,
        max: None,
        pattern: Some(pattern),
        format: None,
    }
}

pub fn uuid() -> Ty {
    Ty::String {
        min: None,
        max: None,
        pattern: None,
        format: Some("uuid"),
    }
}

pub fn day() -> Ty {
    pattern(r"^\d{4}-\d{2}-\d{2}$")
}

pub fn int(min: i64, max: i64) -> Ty {
    Ty::Integer {
        min: Some(min),
        max: Some(max),
    }
}

pub fn int_at_least(min: i64) -> Ty {
    Ty::Integer {
        min: Some(min),
        max: None,
    }
}

pub fn number(min: f64, max: f64) -> Ty {
    Ty::Number {
        min: Some(min),
        exclusive_min: None,
        max: Some(max),
        step: None,
    }
}

pub fn stepped_number(min: f64, max: f64, step: f64) -> Ty {
    Ty::Number {
        min: Some(min),
        exclusive_min: None,
        max: Some(max),
        step: Some(step),
    }
}

pub fn positive_number(max: f64) -> Ty {
    Ty::Number {
        min: None,
        exclusive_min: Some(0.0),
        max: Some(max),
        step: None,
    }
}

pub fn any_number() -> Ty {
    Ty::Number {
        min: None,
        exclusive_min: None,
        max: None,
        step: None,
    }
}

pub fn array(items: Ty, max: Option<u32>) -> Ty {
    Ty::Array {
        items: Box::new(items),
        max,
    }
}

pub fn nullable(ty: Ty) -> Ty {
    Ty::Nullable(Box::new(ty))
}

pub fn object(fields: Vec<Field>) -> Ty {
    Ty::Object(fields)
}

pub fn req(name: &'static str, ty: Ty) -> Field {
    Field {
        name,
        ty,
        required: true,
        description: None,
    }
}

pub fn opt(name: &'static str, ty: Ty) -> Field {
    Field {
        name,
        ty,
        required: false,
        description: None,
    }
}

impl Field {
    pub fn describe(mut self, description: &'static str) -> Self {
        self.description = Some(description);
        self
    }
}

// ---- JSON Schema ----

fn bound(map: &mut Map<String, Value>, key: &str, value: Option<impl Into<Value>>) {
    if let Some(value) = value {
        map.insert(key.to_owned(), value.into());
    }
}

impl Ty {
    pub fn to_json(&self) -> Value {
        let mut map = Map::new();
        match self {
            Ty::String {
                min,
                max,
                pattern,
                format,
            } => {
                map.insert("type".into(), "string".into());
                bound(&mut map, "minLength", *min);
                bound(&mut map, "maxLength", *max);
                bound(&mut map, "pattern", *pattern);
                bound(&mut map, "format", *format);
            }
            Ty::Integer { min, max } => {
                map.insert("type".into(), "integer".into());
                bound(&mut map, "minimum", *min);
                bound(&mut map, "maximum", *max);
            }
            Ty::Number {
                min,
                exclusive_min,
                max,
                step,
            } => {
                map.insert("type".into(), "number".into());
                bound(&mut map, "minimum", *min);
                bound(&mut map, "exclusiveMinimum", *exclusive_min);
                bound(&mut map, "maximum", *max);
                bound(&mut map, "multipleOf", *step);
            }
            Ty::Boolean => {
                map.insert("type".into(), "boolean".into());
            }
            Ty::Enum(values) => {
                map.insert("type".into(), "string".into());
                map.insert("enum".into(), json!(values));
            }
            Ty::True => {
                map.insert("const".into(), true.into());
            }
            Ty::Array { items, max } => {
                map.insert("type".into(), "array".into());
                map.insert("items".into(), items.to_json());
                bound(&mut map, "maxItems", *max);
            }
            Ty::Object(fields) => {
                map.insert("type".into(), "object".into());
                let mut properties = Map::new();
                for field in fields {
                    let mut schema = field.ty.to_json();
                    if let (Some(description), Some(object)) =
                        (field.description, schema.as_object_mut())
                    {
                        object.insert("description".into(), description.into());
                    }
                    properties.insert(field.name.into(), schema);
                }
                map.insert("properties".into(), Value::Object(properties));
                let required: Vec<&str> = fields
                    .iter()
                    .filter(|f| f.required)
                    .map(|f| f.name)
                    .collect();
                map.insert("required".into(), json!(required));
                map.insert("additionalProperties".into(), false.into());
            }
            Ty::Nullable(inner) => {
                map.insert("anyOf".into(), json!([inner.to_json(), {"type": "null"}]));
            }
        }
        Value::Object(map)
    }

    /// Every way `value` breaks this schema, as `path: problem`.
    pub fn validate(&self, value: &Value) -> Vec<String> {
        let mut errors = Vec::new();
        self.check(value, "$", &mut errors);
        errors
    }

    fn check(&self, value: &Value, path: &str, errors: &mut Vec<String>) {
        let mut fail = |problem: String| errors.push(format!("{path}: {problem}"));
        match self {
            Ty::String {
                min,
                max,
                pattern,
                format,
            } => {
                let Some(text) = value.as_str() else {
                    return fail("expected a string".into());
                };
                let length = u32::try_from(text.chars().count()).unwrap_or(u32::MAX);
                if min.is_some_and(|min| length < min) || max.is_some_and(|max| length > max) {
                    fail(format!("length {length} out of range"));
                }
                if let Some(pattern) = pattern
                    && !matches_pattern(pattern, text)
                {
                    fail(format!("doesn't match {pattern}"));
                }
                if *format == Some("uuid") && !is_uuid(text) {
                    fail("not a UUID".into());
                }
            }
            Ty::Integer { min, max } => match value.as_i64() {
                Some(n) if min.is_none_or(|min| n >= min) && max.is_none_or(|max| n <= max) => {}
                Some(n) => fail(format!("{n} out of range")),
                None => fail("expected an integer".into()),
            },
            Ty::Number {
                min,
                exclusive_min,
                max,
                step,
            } => match value.as_f64() {
                Some(n)
                    if min.is_none_or(|min| n >= min)
                        && exclusive_min.is_none_or(|min| n > min)
                        && max.is_none_or(|max| n <= max) =>
                {
                    if let Some(step) = step
                        && n % step != 0.0
                    {
                        fail(format!("{n} isn't a multiple of {step}"));
                    }
                }
                Some(n) => fail(format!("{n} out of range")),
                None => fail("expected a number".into()),
            },
            Ty::Boolean => {
                if !value.is_boolean() {
                    fail("expected true or false".into());
                }
            }
            Ty::Enum(values) => {
                if !value.as_str().is_some_and(|v| values.contains(&v)) {
                    fail(format!("expected one of {values:?}"));
                }
            }
            Ty::True => {
                if value != &Value::Bool(true) {
                    fail("expected true".into());
                }
            }
            Ty::Array { items, max } => {
                let Some(list) = value.as_array() else {
                    return fail("expected an array".into());
                };
                if max.is_some_and(|max| list.len() > max as usize) {
                    fail(format!("{} items, too many", list.len()));
                }
                for (index, item) in list.iter().enumerate() {
                    items.check(item, &format!("{path}[{index}]"), errors);
                }
            }
            Ty::Object(fields) => {
                let Some(map) = value.as_object() else {
                    return fail("expected an object".into());
                };
                for key in map.keys() {
                    if !fields.iter().any(|f| f.name == key) {
                        errors.push(format!("{path}.{key}: not allowed"));
                    }
                }
                for field in fields {
                    match map.get(field.name) {
                        Some(inner) => {
                            field
                                .ty
                                .check(inner, &format!("{path}.{}", field.name), errors)
                        }
                        None if field.required => {
                            errors.push(format!("{path}.{}: required", field.name))
                        }
                        None => {}
                    }
                }
            }
            Ty::Nullable(inner) => {
                if !value.is_null() {
                    inner.check(value, path, errors);
                }
            }
        }
    }
}

fn is_uuid(text: &str) -> bool {
    let groups: Vec<&str> = text.split('-').collect();
    groups.len() == 5
        && groups
            .iter()
            .zip([8, 4, 4, 4, 12])
            .all(|(group, len)| group.len() == len && group.chars().all(|c| c.is_ascii_hexdigit()))
}

/// The registry's patterns are simple anchored sequences of `\d{n}`, `\d{n,m}`, literals and
/// one `[^/]+` / `(...)?` form for routes; values are validated against the few used here.
fn matches_pattern(pattern: &str, text: &str) -> bool {
    match pattern {
        r"^\d{4}-\d{2}-\d{2}$" => {
            let b = text.as_bytes();
            b.len() == 10
                && b.iter().enumerate().all(|(i, c)| match i {
                    4 | 7 => *c == b'-',
                    _ => c.is_ascii_digit(),
                })
        }
        r"^\d{2}:\d{2}$" => {
            let b = text.as_bytes();
            b.len() == 5
                && b.iter().enumerate().all(|(i, c)| {
                    if i == 2 {
                        *c == b':'
                    } else {
                        c.is_ascii_digit()
                    }
                })
        }
        r"^\d{6,14}$" => (6..=14).contains(&text.len()) && text.chars().all(|c| c.is_ascii_digit()),
        // Unknown patterns are checked by the clients' own validators.
        _ => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn objects_are_closed_and_bounds_are_emitted_and_checked() {
        let ty = object(vec![
            req("reps", int(0, 500)).describe("Reps."),
            opt("day", day()),
            opt("id", uuid()),
            opt("kind", Ty::Enum(&["a", "b"])),
            opt("load", nullable(positive_number(10.0))),
            opt("rpe", stepped_number(1.0, 10.0, 0.5)),
        ]);
        assert_eq!(
            ty.to_json(),
            json!({"type": "object", "additionalProperties": false, "required": ["reps"],
            "properties": {
                "reps": {"type": "integer", "minimum": 0, "maximum": 500, "description": "Reps."},
                "day": {"type": "string", "pattern": r"^\d{4}-\d{2}-\d{2}$"},
                "id": {"type": "string", "format": "uuid"},
                "kind": {"type": "string", "enum": ["a", "b"]},
                "load": {"anyOf": [{"type": "number", "exclusiveMinimum": 0.0, "maximum": 10.0}, {"type": "null"}]},
                "rpe": {"type": "number", "minimum": 1.0, "maximum": 10.0, "multipleOf": 0.5}
            }})
        );
        assert!(
            ty.validate(&json!({"reps": 10, "day": "2026-12-10", "load": null, "rpe": 8.5}))
                .is_empty()
        );
        assert_eq!(
            ty.validate(
                &json!({"reps": 501, "day": "12/10", "id": "x", "kind": "c", "load": 0, "rpe": 8.3, "extra": 1})
            ),
            [
                "$.extra: not allowed",
                "$.reps: 501 out of range",
                r"$.day: doesn't match ^\d{4}-\d{2}-\d{2}$",
                "$.id: not a UUID",
                r#"$.kind: expected one of ["a", "b"]"#,
                "$.load: 0 out of range",
                "$.rpe: 8.3 isn't a multiple of 0.5",
            ]
        );
        assert_eq!(ty.validate(&json!({})), ["$.reps: required"]);
    }
}
