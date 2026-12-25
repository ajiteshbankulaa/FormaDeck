//! Safe `{{event.*}}` template interpolation.
//!
//! Only whitelisted fields of the triggering [`Event`] can be referenced. There is no
//! expression evaluation, environment access, or shell expansion. Values are inserted
//! in a single pass and are never re-scanned for placeholders. Missing payload paths
//! and unknown fields are hard errors.

use serde_json::Value;
use uiflow_core::{CoreError, CoreResult, Event, EventSeverity};

const MAX_TEMPLATE_LEN: usize = 8_192;
const MAX_PATH_SEGMENTS: usize = 32;

pub(crate) fn severity_label(severity: EventSeverity) -> &'static str {
    match severity {
        EventSeverity::Debug => "debug",
        EventSeverity::Info => "info",
        EventSeverity::Warn => "warn",
        EventSeverity::Error => "error",
        EventSeverity::Critical => "critical",
    }
}

pub(crate) fn severity_from_str(value: &str) -> Option<EventSeverity> {
    match value.trim().to_ascii_lowercase().as_str() {
        "debug" => Some(EventSeverity::Debug),
        "info" => Some(EventSeverity::Info),
        "warn" | "warning" => Some(EventSeverity::Warn),
        "error" => Some(EventSeverity::Error),
        "critical" | "fatal" => Some(EventSeverity::Critical),
        _ => None,
    }
}

fn valid_segment(segment: &str) -> bool {
    !segment.is_empty()
        && segment.len() <= 64
        && segment
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

/// Validate an event path expression (`event.kind`, `event.payload.exit_code`, ...)
/// and return its normalized form.
pub(crate) fn normalize_event_path(expr: &str) -> CoreResult<String> {
    let trimmed = expr.trim();
    let Some(rest) = trimmed.strip_prefix("event") else {
        return Err(CoreError::Validation(format!(
            "invalid event reference '{trimmed}': only event.* fields are allowed"
        )));
    };
    if rest.is_empty() {
        return Err(CoreError::Validation(
            "event placeholder must name a field, for example {{event.kind}}".into(),
        ));
    }
    let Some(after_dot) = rest.strip_prefix('.') else {
        return Err(CoreError::Validation(format!(
            "invalid event reference '{trimmed}': expected 'event.' followed by a field name"
        )));
    };
    let segments: Vec<&str> = after_dot.split('.').collect();
    if segments.len() > MAX_PATH_SEGMENTS || segments.iter().any(|s| !valid_segment(s)) {
        return Err(CoreError::Validation(format!(
            "invalid event reference '{trimmed}': malformed path segment"
        )));
    }
    match segments[0] {
        "id" | "kind" | "source" | "severity" | "timestamp_rfc3339" | "timestamp" => {
            if segments.len() != 1 {
                return Err(CoreError::Validation(format!(
                    "event field 'event.{}' does not take sub-fields",
                    segments[0]
                )));
            }
        }
        "payload" => {}
        other => {
            return Err(CoreError::Validation(format!(
                "unknown event field 'event.{other}' (allowed: id, kind, source, severity, timestamp_rfc3339, payload.*)"
            )));
        }
    }
    Ok(format!("event.{}", segments.join(".")))
}

fn parse_placeholder(expr: &str) -> CoreResult<Vec<String>> {
    let normalized = normalize_event_path(expr)?;
    Ok(normalized.split('.').skip(1).map(str::to_string).collect())
}

/// Resolve segments after `event` to a JSON value. Returns `None` when a payload
/// path does not exist.
pub(crate) fn resolve_event_value(event: &Event, segments: &[String]) -> Option<Value> {
    let (first, rest) = segments.split_first()?;
    match first.as_str() {
        "id" => Some(Value::String(event.id.clone())),
        "kind" => Some(Value::String(event.kind.clone())),
        "source" => Some(Value::String(event.source.clone())),
        "severity" => Some(Value::String(severity_label(event.severity).to_string())),
        "timestamp_rfc3339" | "timestamp" if rest.is_empty() => {
            Some(Value::String(event.timestamp_rfc3339.clone()))
        }
        "payload" => {
            if rest.is_empty() {
                return Some(event.payload.clone());
            }
            let mut current = &event.payload;
            for segment in rest {
                match current {
                    Value::Object(map) => current = map.get(segment)?,
                    Value::Array(items) => {
                        let index: usize = segment.parse().ok()?;
                        current = items.get(index)?;
                    }
                    _ => return None,
                }
            }
            Some(current.clone())
        }
        _ => None,
    }
}

fn render_value(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Null => "null".to_string(),
        other => other.to_string(),
    }
}

/// Validate that every `{{...}}` placeholder in `template` is a safe `event.*`
/// reference. Fails on unterminated placeholders and unknown fields.
pub fn validate_template(template: &str) -> CoreResult<()> {
    if template.len() > MAX_TEMPLATE_LEN {
        return Err(CoreError::Validation(format!(
            "template is too long ({} bytes, maximum {MAX_TEMPLATE_LEN})",
            template.len()
        )));
    }
    let mut rest = template;
    while let Some(open) = rest.find("{{") {
        let after = &rest[open + 2..];
        let Some(close) = after.find("}}") else {
            return Err(CoreError::Validation(
                "unterminated '{{' placeholder in template".into(),
            ));
        };
        let expr = after[..close].trim();
        if expr.is_empty() {
            return Err(CoreError::Validation(
                "empty '{{}}' placeholder in template".into(),
            ));
        }
        parse_placeholder(expr)?;
        rest = &after[close + 2..];
    }
    Ok(())
}

/// Interpolate `{{event.*}}` placeholders in `template` using `event`.
///
/// Missing payload paths and unknown fields return `CoreError::Validation`; values
/// inserted from the event are never re-scanned for placeholders.
pub fn interpolate_template(template: &str, event: &Event) -> CoreResult<String> {
    if template.len() > MAX_TEMPLATE_LEN {
        return Err(CoreError::Validation(format!(
            "template is too long ({} bytes, maximum {MAX_TEMPLATE_LEN})",
            template.len()
        )));
    }
    let mut out = String::with_capacity(template.len());
    let mut rest = template;
    while let Some(open) = rest.find("{{") {
        out.push_str(&rest[..open]);
        let after = &rest[open + 2..];
        let Some(close) = after.find("}}") else {
            return Err(CoreError::Validation(
                "unterminated '{{' placeholder in template".into(),
            ));
        };
        let expr = after[..close].trim();
        if expr.is_empty() {
            return Err(CoreError::Validation(
                "empty '{{}}' placeholder in template".into(),
            ));
        }
        let segments = parse_placeholder(expr)?;
        let value = resolve_event_value(event, &segments).ok_or_else(|| {
            CoreError::Validation(format!(
                "unresolved template placeholder 'event.{}' for event '{}'",
                segments.join("."),
                event.id
            ))
        })?;
        out.push_str(&render_value(&value));
        rest = &after[close + 2..];
    }
    out.push_str(rest);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn event() -> Event {
        Event {
            id: "evt-42".into(),
            kind: "build.failed".into(),
            source: "cargo".into(),
            severity: EventSeverity::Error,
            timestamp_rfc3339: "2026-12-25T16:02:00Z".into(),
            payload: json!({
                "exit_code": 101,
                "crate": "uiflow-app",
                "nested": { "step": "compile", "attempt": 2 },
                "items": ["a", "b"],
                "template_injection": "{{event.source}}"
            }),
        }
    }

    #[test]
    fn interpolates_known_fields_and_payload_paths() {
        let out = interpolate_template(
            "Build {{event.kind}} failed for {{event.payload.crate}} (exit {{event.payload.exit_code}}, source {{event.source}}, attempt {{event.payload.nested.attempt}}, first {{event.payload.items.0}})",
            &event(),
        )
        .expect("interpolate");
        assert_eq!(
            out,
            "Build build.failed failed for uiflow-app (exit 101, source cargo, attempt 2, first a)"
        );
    }

    #[test]
    fn values_are_not_reinterpolated() {
        let out = interpolate_template("Value: {{event.payload.template_injection}}", &event())
            .expect("interpolate");
        assert_eq!(out, "Value: {{event.source}}");
    }

    #[test]
    fn rejects_unknown_fields_missing_paths_and_unterminated_templates() {
        assert!(validate_template("{{event.kind}} {{event.severity}}").is_ok());
        assert!(validate_template("{{env.PATH}}").is_err());
        assert!(validate_template("{{event.payload[0]}}").is_err());
        assert!(validate_template("{{event.kind.extra}}").is_err());
        assert!(validate_template("{{event.kind").is_err());
        assert!(validate_template("{{}}").is_err());
        assert!(validate_template("{{event.kind}} {{").is_err());

        assert!(interpolate_template("{{event.payload.missing}}", &event()).is_err());
        assert!(interpolate_template("{{event.unknown}}", &event()).is_err());
    }

    #[test]
    fn supports_severity_timestamp_and_payload_json() {
        let out = interpolate_template(
            "{{event.timestamp}} {{event.timestamp_rfc3339}} {{event.severity}}",
            &event(),
        )
        .expect("interpolate");
        assert_eq!(out, "2026-12-25T16:02:00Z 2026-12-25T16:02:00Z error");
        let out = interpolate_template("{{event.payload.nested}}", &event()).expect("payload");
        assert_eq!(out, "{\"attempt\":2,\"step\":\"compile\"}");
    }
}
