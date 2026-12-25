//! Format-preserving JSONC editing helpers built on `jsonc-parser`'s CST.
//!
//! Existing user hooks, comments, and unrelated settings are kept intact.
//! FormaDeck-owned hook handlers are identified by their command headers and
//! are replaced in place (or de-duplicated) instead of appended blindly.

use jsonc_parser::cst::{CstInputValue, CstObject, CstRootNode};
use jsonc_parser::{parse_to_value, JsonValue, ParseOptions};
use serde_json::{Map, Number, Value};
use uiflow_core::CoreResult;

use super::common::{
    adapter_err, hook_group, hook_handler, is_managed_command, is_managed_hook_command,
};

/// Convert a `jsonc_parser::JsonValue` into a `serde_json::Value`.
fn json_value_to_serde(value: JsonValue<'_>) -> Value {
    match value {
        JsonValue::String(text) => Value::String(text.into_owned()),
        JsonValue::Number(raw) => raw
            .parse::<Number>()
            .map_or(Value::Null, Value::Number),
        JsonValue::Boolean(flag) => Value::Bool(flag),
        JsonValue::Null => Value::Null,
        JsonValue::Array(items) => {
            Value::Array(items.into_iter().map(json_value_to_serde).collect())
        }
        JsonValue::Object(object) => {
            let mut map = Map::new();
            for (key, item) in object {
                map.insert(key, json_value_to_serde(item));
            }
            Value::Object(map)
        }
    }
}

/// Declarative description of FormaDeck hooks inside a JSONC harness config.
pub(crate) struct JsoncHookSpec {
    pub source: &'static str,
    pub events: &'static [(&'static str, Option<&'static str>)],
    pub handler_name: Option<&'static str>,
    pub timeout_secs: Option<u64>,
}

/// A parsed JSONC document with both a read-only value snapshot and a CST.
pub(crate) struct JsoncDocument {
    root: CstRootNode,
    snapshot: Option<Value>,
}

impl JsoncDocument {
    pub(crate) fn parse(text: &str, adapter: &str) -> CoreResult<Self> {
        let options = ParseOptions::default();
        let snapshot = parse_to_value(text, &options)
            .map_err(|err| adapter_err(adapter, format!("invalid JSONC: {err}")))?
            .map(json_value_to_serde);
        let source = if text.trim().is_empty() { "{}\n" } else { text };
        let root = CstRootNode::parse(source, &options)
            .map_err(|err| adapter_err(adapter, format!("invalid JSONC: {err}")))?;
        Ok(Self { root, snapshot })
    }

    pub(crate) fn snapshot(&self) -> Option<&Value> {
        self.snapshot.as_ref()
    }

    pub(crate) fn root_object(&self, adapter: &str) -> CoreResult<CstObject> {
        self.root
            .object_value_or_create()
            .ok_or_else(|| adapter_err(adapter, "root JSON value must be an object"))
    }

    pub(crate) fn to_text(&self) -> String {
        let mut out = self.root.to_string();
        if !out.ends_with('\n') {
            out.push('\n');
        }
        out
    }

    /// Set (or insert) a FormaDeck-managed hook handler for each configured event.
    /// Returns the list of event names whose hook arrays changed.
    pub(crate) fn merge_managed_hooks(
        &mut self,
        adapter: &str,
        spec: &JsoncHookSpec,
    ) -> CoreResult<Vec<String>> {
        if let Some(root) = &self.snapshot {
            if !root.is_object() {
                return Err(adapter_err(adapter, "root JSON value must be an object"));
            }
        }
        let hooks_snapshot = self.snapshot.as_ref().and_then(|root| root.get("hooks"));
        if let Some(hooks) = hooks_snapshot {
            if !hooks.is_object() {
                return Err(adapter_err(adapter, "`hooks` must be an object"));
            }
        }

        let mut changed_events = Vec::new();
        for &(event, matcher) in spec.events {
            let existing = match hooks_snapshot.and_then(|hooks| hooks.get(event)) {
                Some(Value::Array(groups)) => groups.clone(),
                Some(_) => {
                    return Err(adapter_err(
                        adapter,
                        format!("`hooks.{event}` must be an array"),
                    ))
                }
                None => Vec::new(),
            };
            let merged = merge_hook_groups(&existing, spec, event, matcher);
            if merged == existing {
                continue;
            }
            let root = self.root_object(adapter)?;
            let hooks = ensure_object_property(&root, "hooks");
            let appended_only = merged.len() == existing.len() + 1
                && merged[..existing.len()] == existing[..];
            if appended_only {
                if let Some(new_group) = merged.last() {
                    match hooks.get(event).and_then(|prop| prop.array_value()) {
                        Some(array) => {
                            array.append(value_to_input(new_group));
                        }
                        None => {
                            let array = hooks.array_value_or_set(event);
                            array.append(value_to_input(new_group));
                        }
                    }
                }
            } else {
                let merged_value = Value::Array(merged);
                match hooks.get(event) {
                    Some(prop) => prop.set_value(value_to_input(&merged_value)),
                    None => {
                        hooks.append(event, value_to_input(&merged_value));
                    }
                }
            }
            changed_events.push(event.to_string());
        }
        Ok(changed_events)
    }

    /// Remove every FormaDeck-managed hook handler for `source`, dropping groups
    /// that become empty. Returns `true` when the document changed.
    pub(crate) fn remove_managed_hooks(
        &mut self,
        adapter: &str,
        source: &str,
    ) -> CoreResult<bool> {
        let Some(snapshot) = self.snapshot.clone() else {
            return Ok(false);
        };
        let Some(hooks_map) = snapshot.get("hooks").and_then(Value::as_object) else {
            return Ok(false);
        };

        let mut updates: Vec<(&str, Vec<Value>)> = Vec::new();
        for (event, groups_value) in hooks_map {
            let Some(groups) = groups_value.as_array() else {
                continue;
            };
            let mut kept_groups = Vec::new();
            let mut event_changed = false;
            for group in groups {
                let Some(group_obj) = group.as_object() else {
                    kept_groups.push(group.clone());
                    continue;
                };
                let Some(handlers) = group_obj.get("hooks").and_then(Value::as_array) else {
                    kept_groups.push(group.clone());
                    continue;
                };
                let original_len = handlers.len();
                let kept_handlers: Vec<Value> = handlers
                    .iter()
                    .filter(|handler| {
                        !handler
                            .get("command")
                            .and_then(Value::as_str)
                            .is_some_and(|command| is_managed_command(command, source))
                    })
                    .cloned()
                    .collect();
                if kept_handlers.len() != original_len {
                    event_changed = true;
                }
                if kept_handlers.is_empty() && original_len > 0 {
                    continue;
                }
                let mut new_group = group_obj.clone();
                new_group.insert("hooks".into(), Value::Array(kept_handlers));
                kept_groups.push(Value::Object(new_group));
            }
            if event_changed {
                updates.push((event.as_str(), kept_groups));
            }
        }
        if updates.is_empty() {
            return Ok(false);
        }

        let root = self.root_object(adapter)?;
        let hooks = ensure_object_property(&root, "hooks");
        for (event, groups) in &updates {
            if groups.is_empty() {
                remove_object_property(&hooks, event);
            } else {
                set_object_property(&hooks, event, &Value::Array(groups.clone()));
            }
        }
        let remaining = hooks_map
            .keys()
            .filter(|event| {
                !updates
                    .iter()
                    .any(|(updated, groups)| updated == event && groups.is_empty())
            })
            .count();
        if remaining == 0 && hooks_map.len() == updates.len() {
            remove_object_property(&root, "hooks");
        }
        Ok(true)
    }
}

fn merge_hook_groups(
    existing: &[Value],
    spec: &JsoncHookSpec,
    event: &str,
    matcher: Option<&str>,
) -> Vec<Value> {
    let mut groups: Vec<Value> = Vec::with_capacity(existing.len() + 1);
    let mut replaced_managed = false;

    for group in existing {
        let Some(group_obj) = group.as_object() else {
            groups.push(group.clone());
            continue;
        };
        let Some(handlers) = group_obj.get("hooks").and_then(Value::as_array) else {
            groups.push(group.clone());
            continue;
        };
        let original_len = handlers.len();
        let mut kept: Vec<Value> = Vec::with_capacity(handlers.len() + 1);
        for handler in handlers {
            let managed = handler
                .get("command")
                .and_then(Value::as_str)
                .is_some_and(|command| is_managed_hook_command(command, spec.source, event));
            if !managed {
                kept.push(handler.clone());
            } else if !replaced_managed {
                kept.push(hook_handler(
                    spec.source,
                    event,
                    spec.handler_name,
                    spec.timeout_secs,
                ));
                replaced_managed = true;
            }
            // Additional managed entries are duplicates and are dropped.
        }
        if original_len > 0 && kept.is_empty() {
            // The group only contained a FormaDeck hook; replace it with a fresh group below
            // only when no other group already carries the managed handler.
            continue;
        }
        let mut new_group = group_obj.clone();
        new_group.insert("hooks".into(), Value::Array(kept));
        groups.push(Value::Object(new_group));
    }

    if !replaced_managed {
        groups.push(hook_group(
            spec.source,
            event,
            matcher,
            spec.handler_name,
            spec.timeout_secs,
        ));
    }
    groups
}

pub(crate) fn value_to_input(value: &Value) -> CstInputValue {
    match value {
        Value::Null => CstInputValue::Null,
        Value::Bool(flag) => CstInputValue::Bool(*flag),
        Value::Number(number) => CstInputValue::Number(number.to_string()),
        Value::String(text) => CstInputValue::String(text.clone()),
        Value::Array(items) => CstInputValue::Array(items.iter().map(value_to_input).collect()),
        Value::Object(map) => CstInputValue::Object(
            map.iter()
                .map(|(key, item)| (key.clone(), value_to_input(item)))
                .collect(),
        ),
    }
}

pub(crate) fn set_object_property(object: &CstObject, key: &str, value: &Value) {
    match object.get(key) {
        Some(prop) => prop.set_value(value_to_input(value)),
        None => {
            object.append(key, value_to_input(value));
        }
    }
}

pub(crate) fn remove_object_property(object: &CstObject, key: &str) -> bool {
    match object.get(key) {
        Some(prop) => {
            prop.remove();
            true
        }
        None => false,
    }
}

/// Get (or create) an object-valued property. Callers validate the snapshot first
/// so an existing non-object value is reported as an error instead of overwritten.
pub(crate) fn ensure_object_property(parent: &CstObject, key: &str) -> CstObject {
    match parent.get(key) {
        Some(prop) => prop.object_value_or_set(),
        None => parent.object_value_or_set(key),
    }
}

/// Validate that `snapshot[key]` is either absent or a JSON object.
pub(crate) fn validate_optional_object(
    snapshot: Option<&Value>,
    key: &str,
    adapter: &str,
) -> CoreResult<()> {
    match snapshot.and_then(|value| value.get(key)) {
        None => Ok(()),
        Some(Value::Object(_)) => Ok(()),
        Some(_) => Err(adapter_err(adapter, format!("`{key}` must be an object"))),
    }
}
