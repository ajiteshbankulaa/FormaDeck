//! Installed/equipped skills registry. Equipping a skill records metadata and
//! a content digest; it never executes anything and L3 skills are never
//! executable from MCP.

use std::collections::HashMap;
use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use uiflow_core::{sha256_hex, CapabilityTier, CoreError, CoreResult};

use crate::util::now_rfc3339;

/// Maximum skill content size accepted by `equip_skills`.
pub const MAX_SKILL_CONTENT_BYTES: usize = 64 * 1024;

/// Skill definition supplied by `equip_skills`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkillSpec {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub version: Option<String>,
    #[serde(default)]
    pub capability_tier: Option<CapabilityTier>,
    #[serde(default)]
    pub content: Option<String>,
}

/// Equipped skill record.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EquippedSkill {
    pub agent_id: String,
    pub skill_id: String,
    pub name: String,
    pub description: Option<String>,
    pub version: Option<String>,
    pub capability_tier: CapabilityTier,
    pub sha256: String,
    pub content_bytes: usize,
    pub equipped_at_rfc3339: String,
    /// Always `false` for L3_SHIM skills: MCP agents cannot run them directly.
    pub executable: bool,
    pub note: String,
}

/// In-memory equipped-skill registry keyed by `(agent_id, skill_id)`.
#[derive(Debug, Default)]
pub struct SkillRegistry {
    skills: Mutex<HashMap<(String, String), EquippedSkill>>,
}

impl SkillRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<(String, String), EquippedSkill>> {
        self.skills.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Equip one or more skills for an agent.
    pub fn equip(&self, agent_id: &str, specs: Vec<SkillSpec>) -> CoreResult<Vec<EquippedSkill>> {
        let agent_id = agent_id.trim();
        if agent_id.is_empty() || agent_id.len() > 64 {
            return Err(CoreError::Validation(
                "agent_id must be 1..=64 characters".into(),
            ));
        }
        if specs.is_empty() {
            return Err(CoreError::Validation("skills must contain at least one entry".into()));
        }
        if specs.len() > 64 {
            return Err(CoreError::Validation(
                "skills may contain at most 64 entries".into(),
            ));
        }
        let mut equipped = Vec::with_capacity(specs.len());
        for spec in specs {
            let skill_id = spec.id.trim().to_string();
            if skill_id.is_empty() || skill_id.len() > 64 {
                return Err(CoreError::Validation(
                    "skill id must be 1..=64 characters".into(),
                ));
            }
            if !skill_id
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | ':' | '/'))
            {
                return Err(CoreError::Validation(format!(
                    "skill id contains unsupported characters: {skill_id}"
                )));
            }
            let name = spec.name.trim().to_string();
            if name.is_empty() || name.len() > 120 {
                return Err(CoreError::Validation(
                    "skill name must be 1..=120 characters".into(),
                ));
            }
            let content = spec.content.unwrap_or_default();
            if content.len() > MAX_SKILL_CONTENT_BYTES {
                return Err(CoreError::Validation(format!(
                    "skill '{skill_id}' content exceeds {MAX_SKILL_CONTENT_BYTES} bytes"
                )));
            }
            let tier = spec.capability_tier.unwrap_or(CapabilityTier::L2Workflow);
            let executable = tier != CapabilityTier::L3Shim;
            let note = if executable {
                "equipped as metadata; MCP servers never execute skill content".to_string()
            } else {
                "L3_SHIM skill: requires explicit human approval and is never executed by MCP"
                    .to_string()
            };
            let record = EquippedSkill {
                agent_id: agent_id.to_string(),
                skill_id,
                name,
                description: spec.description,
                version: spec.version,
                capability_tier: tier,
                sha256: sha256_hex(content.as_bytes()),
                content_bytes: content.len(),
                equipped_at_rfc3339: now_rfc3339(),
                executable,
                note,
            };
            equipped.push(record);
        }
        let mut guard = self.lock();
        for record in &equipped {
            guard.insert(
                (record.agent_id.clone(), record.skill_id.clone()),
                record.clone(),
            );
        }
        Ok(equipped)
    }

    /// All equipped skills, sorted by `(agent_id, skill_id)`.
    pub fn list(&self) -> Vec<EquippedSkill> {
        let guard = self.lock();
        let mut out: Vec<EquippedSkill> = guard.values().cloned().collect();
        out.sort_by(|a, b| {
            a.agent_id
                .cmp(&b.agent_id)
                .then_with(|| a.skill_id.cmp(&b.skill_id))
        });
        out
    }

    /// Equipped skills for one agent.
    pub fn list_for_agent(&self, agent_id: &str) -> Vec<EquippedSkill> {
        self.list()
            .into_iter()
            .filter(|skill| skill.agent_id == agent_id)
            .collect()
    }
}
