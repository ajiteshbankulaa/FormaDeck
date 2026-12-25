//! Event -> action rule matcher with per-rule cooldown scheduling.

use std::collections::HashMap;
use std::sync::Mutex;

use uiflow_core::{
    CapabilityTier, CoreError, CoreResult, Event, EventMatcher, WorkflowAction, WorkflowManifest,
};

use crate::workflows::{evaluate_when, wildcard_match};

/// A rule that matched an event, together with the metadata the runner needs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuleMatch {
    pub rule_id: String,
    pub actions: Vec<WorkflowAction>,
    pub requires_tier: CapabilityTier,
    pub cooldown_ms: u64,
}

/// Evaluates workflow rule matchers, `when` conditions, and cooldown windows.
#[derive(Debug, Default)]
pub struct RuleEngine {
    /// Last-fired timestamp (milliseconds) keyed by `"<workflow id>::<rule id>"`.
    cooldowns: Mutex<HashMap<String, u64>>,
}

impl RuleEngine {
    pub fn new() -> Self {
        Self::default()
    }

    /// Stateless matcher kept for compatibility: returns the actions of every rule
    /// whose event matcher and `when` condition match `event`. Cooldowns are ignored.
    pub fn match_event(&self, manifest: &WorkflowManifest, event: &Event) -> Vec<WorkflowAction> {
        let mut actions = Vec::new();
        for rule in &manifest.rules {
            if !matcher_matches(&rule.on, event) {
                continue;
            }
            if evaluate_when(rule.when.as_deref(), event).unwrap_or(false) {
                actions.extend(rule.actions.iter().cloned());
            }
        }
        actions
    }

    /// Stateless evaluation returning every matching rule (cooldowns ignored).
    pub fn match_rules(
        &self,
        manifest: &WorkflowManifest,
        event: &Event,
    ) -> CoreResult<Vec<RuleMatch>> {
        let mut matched = Vec::new();
        for rule in &manifest.rules {
            if !matcher_matches(&rule.on, event) {
                continue;
            }
            if !evaluate_when(rule.when.as_deref(), event)? {
                continue;
            }
            matched.push(to_match(rule));
        }
        Ok(matched)
    }

    /// Evaluate rules at `now_ms`, honoring per-rule cooldowns.
    ///
    /// Every rule that fires records `now_ms` as its last-fired time, so a second
    /// event inside `cooldown_ms` will not fire it again.
    pub fn take_matching(
        &self,
        manifest: &WorkflowManifest,
        event: &Event,
        now_ms: u64,
    ) -> CoreResult<Vec<RuleMatch>> {
        let mut cooldowns = self
            .cooldowns
            .lock()
            .map_err(|_| CoreError::Internal("rule cooldown mutex poisoned".into()))?;
        let mut matched = Vec::new();
        for rule in &manifest.rules {
            if !matcher_matches(&rule.on, event) {
                continue;
            }
            if !evaluate_when(rule.when.as_deref(), event)? {
                continue;
            }
            let key = format!("{}::{}", manifest.id, rule.id);
            if let Some(&last_fired) = cooldowns.get(&key) {
                // A backwards clock jump must not wedge a rule forever.
                if now_ms >= last_fired && now_ms - last_fired < rule.cooldown_ms {
                    continue;
                }
            }
            cooldowns.insert(key, now_ms);
            matched.push(to_match(rule));
        }
        Ok(matched)
    }

    /// Clear all recorded cooldown timestamps.
    pub fn reset_cooldowns(&self) {
        if let Ok(mut guard) = self.cooldowns.lock() {
            guard.clear();
        }
    }
}

fn to_match(rule: &uiflow_core::WorkflowRule) -> RuleMatch {
    RuleMatch {
        rule_id: rule.id.clone(),
        actions: rule.actions.clone(),
        requires_tier: rule.requires_tier,
        cooldown_ms: rule.cooldown_ms,
    }
}

fn matcher_matches(matcher: &EventMatcher, event: &Event) -> bool {
    if !wildcard_match(&matcher.event_kind, &event.kind) {
        return false;
    }
    let source_ok = match matcher.source.as_deref() {
        None => true,
        Some(pattern) if pattern.trim().is_empty() || pattern == "*" => true,
        Some(pattern) => wildcard_match(pattern, &event.source),
    };
    let severity_ok = matcher
        .severity_min
        .is_none_or(|minimum| event.severity >= minimum);
    source_ok && severity_ok
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use uiflow_core::testing::{sample_event, sample_workflow};
    use uiflow_core::EventSeverity;

    #[test]
    fn sample_event_matches_sample_workflow_rule() {
        let engine = RuleEngine::new();
        let actions = engine.match_event(&sample_workflow(), &sample_event());
        assert_eq!(actions.len(), 2);
        assert!(matches!(actions[0], WorkflowAction::SetAvatarState { .. }));
        assert!(matches!(actions[1], WorkflowAction::Notify { .. }));
    }

    #[test]
    fn filters_by_source_severity_and_event_kind_wildcards() {
        let mut workflow = sample_workflow();
        workflow.rules[0].on.source = Some("npm".into());
        assert!(RuleEngine::new()
            .match_event(&workflow, &sample_event())
            .is_empty());

        let mut workflow = sample_workflow();
        workflow.rules[0].on.source = Some("car*".into());
        assert_eq!(
            RuleEngine::new()
                .match_event(&workflow, &sample_event())
                .len(),
            2
        );

        let mut low = sample_event();
        low.severity = EventSeverity::Warn;
        assert!(RuleEngine::new()
            .match_event(&sample_workflow(), &low)
            .is_empty());

        let mut workflow = sample_workflow();
        workflow.rules[0].on.event_kind = "build.*".into();
        assert_eq!(
            RuleEngine::new()
                .match_event(&workflow, &sample_event())
                .len(),
            2
        );
    }

    #[test]
    fn evaluates_when_conditions_against_event_payload() {
        let mut workflow = sample_workflow();
        workflow.rules[0].when = Some("event.payload.exit_code != 0".into());
        let engine = RuleEngine::new();
        assert_eq!(engine.match_event(&workflow, &sample_event()).len(), 2);

        let mut ok_event = sample_event();
        ok_event.payload = json!({ "exit_code": 0 });
        assert!(engine.match_event(&workflow, &ok_event).is_empty());
    }

    #[test]
    fn cooldown_suppresses_rapid_repeats_and_recovers_after_window() {
        let engine = RuleEngine::new();
        let workflow = sample_workflow();
        let event = sample_event();
        assert_eq!(
            engine
                .take_matching(&workflow, &event, 1_000)
                .expect("first")
                .len(),
            1
        );
        assert!(engine
            .take_matching(&workflow, &event, 2_999)
            .expect("cooling")
            .is_empty());
        assert_eq!(
            engine
                .take_matching(&workflow, &event, 3_000)
                .expect("after window")
                .len(),
            1
        );

        engine.reset_cooldowns();
        assert_eq!(
            engine
                .take_matching(&workflow, &event, 3_001)
                .expect("reset")
                .len(),
            1
        );
    }

    #[test]
    fn zero_cooldown_fires_every_time_and_bad_when_is_an_error() {
        let mut workflow = sample_workflow();
        workflow.rules[0].cooldown_ms = 0;
        let engine = RuleEngine::new();
        assert_eq!(
            engine
                .take_matching(&workflow, &sample_event(), 10)
                .expect("1")
                .len(),
            1
        );
        assert_eq!(
            engine
                .take_matching(&workflow, &sample_event(), 10)
                .expect("2")
                .len(),
            1
        );

        workflow.rules[0].when = Some("event.kind ==".into());
        assert!(engine
            .take_matching(&workflow, &sample_event(), 10)
            .is_err());
    }
}
