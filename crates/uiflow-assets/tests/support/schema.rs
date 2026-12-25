//! Minimal Draft 2020-12 JSON Schema subset validator used only by tests to prove that
//! the curated starter packs validate against the frozen `schemas/*.json` files.

use serde_json::Value;

pub fn load_schema(file_name: &str) -> Value {
    let path = super::schemas_dir().join(file_name);
    let raw = std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("cannot read schema {}: {e}", path.display()));
    serde_json::from_str(&raw).expect("schema must be valid JSON")
}

pub fn validate_instance(instance: &Value, schema: &Value) -> Result<(), String> {
    validate_at(instance, schema, schema, "$")
}

fn resolve_ref<'a>(root: &'a Value, reference: &str) -> Result<&'a Value, String> {
    let pointer = reference
        .strip_prefix("#/")
        .ok_or_else(|| format!("unsupported $ref '{reference}'"))?;
    let mut current = root;
    for part in pointer.split('/') {
        let key = part.replace("~1", "/").replace("~0", "~");
        current = current
            .get(key.as_str())
            .ok_or_else(|| format!("unresolvable $ref '{reference}'"))?;
    }
    Ok(current)
}

fn type_matches(instance: &Value, type_name: &str) -> bool {
    match type_name {
        "object" => instance.is_object(),
        "array" => instance.is_array(),
        "string" => instance.is_string(),
        "boolean" => instance.is_boolean(),
        "null" => instance.is_null(),
        "number" => instance.is_number(),
        "integer" => {
            instance.is_i64()
                || instance.is_u64()
                || instance
                    .as_f64()
                    .is_some_and(|n| n.is_finite() && n.fract() == 0.0)
        }
        _ => false,
    }
}

fn pattern_matches(pattern: &str, value: &str) -> Result<bool, String> {
    match pattern {
        "^[a-z0-9][a-z0-9._-]{1,63}$" => {
            let bytes = value.as_bytes();
            Ok(bytes.len() >= 2
                && bytes.len() <= 64
                && (bytes[0].is_ascii_lowercase() || bytes[0].is_ascii_digit())
                && bytes[1..].iter().all(|b| {
                    b.is_ascii_lowercase()
                        || b.is_ascii_digit()
                        || matches!(b, b'.' | b'_' | b'-')
                }))
        }
        "^#([0-9a-fA-F]{6}|[0-9a-fA-F]{8})$" => {
            let Some(hex) = value.strip_prefix('#') else {
                return Ok(false);
            };
            Ok((hex.len() == 6 || hex.len() == 8) && hex.bytes().all(|b| b.is_ascii_hexdigit()))
        }
        "^[0-9a-f]{64}$" => Ok(value.len() == 64
            && value
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))),
        "^[0-9a-f]{128}$" => Ok(value.len() == 128
            && value
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))),
        other => Err(format!("test schema validator does not implement pattern {other}")),
    }
}

fn validate_at(instance: &Value, schema: &Value, root: &Value, path: &str) -> Result<(), String> {
    let Some(obj) = schema.as_object() else {
        return Err(format!("{path}: schema fragment must be an object"));
    };
    if let Some(reference) = obj.get("$ref").and_then(Value::as_str) {
        let target = resolve_ref(root, reference)?;
        return validate_at(instance, target, root, path);
    }
    if let Some(types) = obj.get("type") {
        let ok = match types {
            Value::String(name) => type_matches(instance, name),
            Value::Array(names) => names
                .iter()
                .filter_map(Value::as_str)
                .any(|name| type_matches(instance, name)),
            _ => false,
        };
        if !ok {
            return Err(format!(
                "{path}: expected type {types}, got {instance}"
            ));
        }
    }
    if let Some(constant) = obj.get("const") {
        if instance != constant {
            return Err(format!("{path}: expected const {constant}, got {instance}"));
        }
    }
    if let Some(options) = obj.get("enum").and_then(Value::as_array) {
        if !options.iter().any(|option| option == instance) {
            return Err(format!("{path}: {instance} is not one of {options:?}"));
        }
    }
    if let Some(branches) = obj.get("oneOf").and_then(Value::as_array) {
        let mut matches = 0;
        let mut errors = Vec::new();
        for branch in branches {
            match validate_at(instance, branch, root, path) {
                Ok(()) => matches += 1,
                Err(err) => errors.push(err),
            }
        }
        if matches != 1 {
            return Err(format!(
                "{path}: expected exactly one oneOf branch to match, {matches} matched ({})",
                errors.join(" | ")
            ));
        }
    }
    if let Some(value) = instance.as_str() {
        let length = value.chars().count() as u64;
        if let Some(min) = obj.get("minLength").and_then(Value::as_u64) {
            if length < min {
                return Err(format!("{path}: string shorter than minLength {min}"));
            }
        }
        if let Some(max) = obj.get("maxLength").and_then(Value::as_u64) {
            if length > max {
                return Err(format!("{path}: string longer than maxLength {max}"));
            }
        }
        if let Some(pattern) = obj.get("pattern").and_then(Value::as_str) {
            if !pattern_matches(pattern, value)? {
                return Err(format!("{path}: '{value}' does not match pattern {pattern}"));
            }
        }
    }
    if let Some(number) = instance.as_f64() {
        if let Some(min) = obj.get("minimum").and_then(Value::as_f64) {
            if number < min {
                return Err(format!("{path}: {number} is below minimum {min}"));
            }
        }
        if let Some(max) = obj.get("maximum").and_then(Value::as_f64) {
            if number > max {
                return Err(format!("{path}: {number} is above maximum {max}"));
            }
        }
    }
    if let Some(items) = instance.as_array() {
        if let Some(min) = obj.get("minItems").and_then(Value::as_u64) {
            if items.len() < min as usize {
                return Err(format!("{path}: array has fewer than {min} items"));
            }
        }
        if let Some(max) = obj.get("maxItems").and_then(Value::as_u64) {
            if items.len() > max as usize {
                return Err(format!("{path}: array has more than {max} items"));
            }
        }
        if obj.get("uniqueItems").and_then(Value::as_bool) == Some(true) {
            for i in 0..items.len() {
                for j in (i + 1)..items.len() {
                    if items[i] == items[j] {
                        return Err(format!("{path}: array items {i} and {j} are not unique"));
                    }
                }
            }
        }
        if let Some(item_schema) = obj.get("items") {
            for (index, item) in items.iter().enumerate() {
                validate_at(item, item_schema, root, &format!("{path}[{index}]"))?;
            }
        }
    }
    if let Some(map) = instance.as_object() {
        if let Some(required) = obj.get("required").and_then(Value::as_array) {
            for key in required.iter().filter_map(Value::as_str) {
                if !map.contains_key(key) {
                    return Err(format!("{path}: missing required property '{key}'"));
                }
            }
        }
        let properties = obj.get("properties").and_then(Value::as_object);
        if let Some(properties) = properties {
            for (key, value) in map {
                if let Some(property_schema) = properties.get(key) {
                    validate_at(value, property_schema, root, &format!("{path}.{key}"))?;
                } else {
                    match obj.get("additionalProperties") {
                        Some(Value::Bool(false)) => {
                            return Err(format!("{path}: unexpected property '{key}'"));
                        }
                        Some(extra_schema @ Value::Object(_)) => {
                            validate_at(value, extra_schema, root, &format!("{path}.{key}"))?;
                        }
                        _ => {}
                    }
                }
            }
        }
    }
    Ok(())
}
