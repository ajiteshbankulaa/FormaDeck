//! `SkillCompiler`: projects canonical `~/.uiflow/skills/<slug>/SKILL.md` and
//! `~/.uiflow/commands/<slug>.md` sources into agent-native files for Claude Code,
//! OpenCode, Codex CLI, Gemini CLI, Freebuff, and optional Cursor `.mdc` rules.
//!
//! Every projected file carries a `uiflow:managed sha256=...` header and is written
//! through the WAL [`ConfigPatcher`]. Existing files without a managed header are
//! treated as user-owned and are never overwritten.

use std::collections::HashSet;
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};
use std::str::FromStr;

use serde::Serialize;
use toml_edit::{value, DocumentMut};
use uiflow_core::{
    sha256_hex, CapabilityTier, CompiledSkill, CoreError, CoreResult, WorkflowManifest,
};

use crate::patcher::managed::{HeaderStyle, ManagedFile};
use crate::patcher::{ConfigPatcher, FileOperation};
use crate::util::{home_dir, io_context};

use super::frontmatter::{
    clean_single_line, extract_description, split_source, unquote_yaml_scalar, yaml_scalar,
    Frontmatter, SourceParts,
};
use super::trust::TrustStore;

/// Supported coding-agent targets.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum TargetAgent {
    ClaudeCode,
    OpenCode,
    CodexCli,
    GeminiCli,
    Freebuff,
    /// Optional Cursor `.mdc` rule projection; not part of the default target set.
    Cursor,
}

impl TargetAgent {
    /// Targets projected by default (Cursor is opt-in).
    pub const DEFAULT_TARGETS: [TargetAgent; 5] = [
        Self::ClaudeCode,
        Self::OpenCode,
        Self::CodexCli,
        Self::GeminiCli,
        Self::Freebuff,
    ];

    pub fn all() -> [TargetAgent; 6] {
        [
            Self::ClaudeCode,
            Self::OpenCode,
            Self::CodexCli,
            Self::GeminiCli,
            Self::Freebuff,
            Self::Cursor,
        ]
    }

    /// Cursor `.mdc` projection is opt-in per the capability contract.
    pub fn requires_opt_in(self) -> bool {
        matches!(self, Self::Cursor)
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::ClaudeCode => "claude-code",
            Self::OpenCode => "opencode",
            Self::CodexCli => "codex-cli",
            Self::GeminiCli => "gemini-cli",
            Self::Freebuff => "freebuff",
            Self::Cursor => "cursor",
        }
    }

    pub fn display_name(self) -> &'static str {
        match self {
            Self::ClaudeCode => "Claude Code",
            Self::OpenCode => "OpenCode",
            Self::CodexCli => "Codex CLI",
            Self::GeminiCli => "Gemini CLI",
            Self::Freebuff => "Freebuff",
            Self::Cursor => "Cursor",
        }
    }

    /// Destination directory for compiled skills, relative to the user home.
    fn skills_dir(self, slug: &str) -> String {
        match self {
            Self::ClaudeCode => format!(".claude/skills/{slug}"),
            Self::OpenCode => format!(".config/opencode/skills/{slug}"),
            Self::CodexCli | Self::Freebuff => format!(".agents/skills/{slug}"),
            Self::GeminiCli => format!(".gemini/skills/{slug}"),
            Self::Cursor => ".cursor/rules".to_string(),
        }
    }

    /// Destination file for a compiled skill, relative to the user home.
    pub fn skill_rel_path(self, slug: &str) -> String {
        match self {
            Self::Cursor => format!(".cursor/rules/{slug}.mdc"),
            _ => format!("{}/SKILL.md", self.skills_dir(slug)),
        }
    }

    /// Destination file for a compiled command, relative to the user home.
    pub fn command_rel_path(self, slug: &str) -> String {
        match self {
            Self::ClaudeCode => format!(".claude/commands/{slug}.md"),
            Self::OpenCode => format!(".config/opencode/commands/{slug}.md"),
            Self::CodexCli => format!(".codex/prompts/{slug}.md"),
            Self::GeminiCli => format!(".gemini/commands/{slug}.toml"),
            Self::Freebuff => format!(".freebuff/commands/{slug}.md"),
            Self::Cursor => format!(".cursor/rules/{slug}.command.mdc"),
        }
    }
}

impl fmt::Display for TargetAgent {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for TargetAgent {
    type Err = CoreError;

    fn from_str(input: &str) -> Result<Self, Self::Err> {
        let normalized = input.trim().to_ascii_lowercase().replace('_', "-");
        match normalized.as_str() {
            "claude-code" | "claude" | "claudecode" => Ok(Self::ClaudeCode),
            "opencode" | "open-code" => Ok(Self::OpenCode),
            "codex-cli" | "codex" | "codexcli" => Ok(Self::CodexCli),
            "gemini-cli" | "gemini" | "geminicli" => Ok(Self::GeminiCli),
            "freebuff" | "free-buff" => Ok(Self::Freebuff),
            "cursor" => Ok(Self::Cursor),
            other => Err(CoreError::Validation(format!(
                "unknown skill target agent '{other}' (expected one of: claude-code, opencode, codex-cli, gemini-cli, freebuff, cursor)"
            ))),
        }
    }
}

/// Kind of canonical source file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SourceKind {
    Skill,
    Command,
}

impl SourceKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Skill => "skill",
            Self::Command => "command",
        }
    }
}

/// A canonical skill or command definition discovered under `~/.uiflow`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkillSource {
    pub kind: SourceKind,
    pub slug: String,
    pub path: PathBuf,
    pub raw: String,
}

impl SkillSource {
    /// Description from frontmatter or the first prose line of the body.
    pub fn description(&self) -> String {
        let parts = split_source(&self.raw);
        let fallback = match self.kind {
            SourceKind::Skill => format!("FormaDeck skill '{}'.", self.slug),
            SourceKind::Command => format!("FormaDeck command '/{}'.", self.slug),
        };
        extract_description(parts.frontmatter.as_ref(), &parts.body, &fallback)
    }

    /// Capability tier declared in frontmatter (`capability_tier` or `tier`); defaults to L2.
    pub fn capability_tier(&self) -> CoreResult<CapabilityTier> {
        let parts = split_source(&self.raw);
        let raw = parts
            .frontmatter
            .as_ref()
            .and_then(|fm| fm.get("capability_tier").or_else(|| fm.get("tier")))
            .map(unquote_yaml_scalar);
        match raw {
            None => Ok(CapabilityTier::L2Workflow),
            Some(value) => match value.trim().to_ascii_lowercase().as_str() {
                "l1" | "l1_theme" | "l1-theme" => Ok(CapabilityTier::L1Theme),
                "l2" | "l2_workflow" | "l2-workflow" => Ok(CapabilityTier::L2Workflow),
                "l3" | "l3_shim" | "l3-shim" => Ok(CapabilityTier::L3Shim),
                other => Err(CoreError::Validation(format!(
                    "invalid capability tier '{other}' in {} (expected L1_THEME, L2_WORKFLOW, or L3_SHIM)",
                    self.path.display()
                ))),
            },
        }
    }
}

/// Options controlling how projected files are written.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ProjectOptions {
    /// Overwrite managed files whose payload was edited after the last write.
    pub allow_modified_overwrite: bool,
}

impl ProjectOptions {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_allow_modified_overwrite(mut self, allow: bool) -> Self {
        self.allow_modified_overwrite = allow;
        self
    }
}

/// A file that was created or updated by projection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectedFile {
    pub id: String,
    pub filename: String,
    pub path: PathBuf,
    pub sha256: String,
}

/// A destination file that was left untouched to avoid clobbering user edits.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectionConflict {
    pub filename: String,
    pub path: PathBuf,
    pub reason: String,
}

/// Outcome of projecting sources to one target agent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectionReport {
    pub target: TargetAgent,
    pub written: Vec<ProjectedFile>,
    pub unchanged: Vec<ProjectedFile>,
    pub skipped: Vec<ProjectionConflict>,
    /// WAL transaction id when at least one file was written.
    pub tx_id: Option<String>,
    pub backup_dir: Option<PathBuf>,
}

impl ProjectionReport {
    pub fn has_changes(&self) -> bool {
        !self.written.is_empty()
    }
}

/// Compiles canonical skills/commands into managed agent-native files.
#[derive(Debug, Clone)]
pub struct SkillCompiler {
    home: PathBuf,
}

impl SkillCompiler {
    /// Create a compiler rooted at a user home directory (containing `.uiflow`,
    /// `.claude`, `.agents`, and so on).
    pub fn new(home: impl Into<PathBuf>) -> Self {
        Self { home: home.into() }
    }

    /// Create a compiler rooted at the current user's home directory.
    pub fn default_home() -> CoreResult<Self> {
        Ok(Self::new(home_dir()?))
    }

    pub fn home(&self) -> &Path {
        &self.home
    }

    /// Path of the canonical `~/.uiflow` directory.
    pub fn uiflow_dir(&self) -> PathBuf {
        self.home.join(".uiflow")
    }

    /// Open the L3 shim trust store at `~/.uiflow/trust.json`.
    pub fn trust_store(&self) -> CoreResult<TrustStore> {
        TrustStore::at_uiflow_home(self.uiflow_dir())
    }

    /// Load all canonical sources from `~/.uiflow/skills/*/SKILL.md` and
    /// `~/.uiflow/commands/*.md`, sorted by kind then slug.
    pub fn load_sources(&self) -> CoreResult<Vec<SkillSource>> {
        let uiflow = self.uiflow_dir();
        let mut sources = Vec::new();

        let skills_dir = uiflow.join("skills");
        if skills_dir.is_dir() {
            let mut entries = read_dir_sorted(&skills_dir)?;
            for entry in entries.drain(..) {
                if !entry.is_dir() {
                    continue;
                }
                let Some(name) = entry.file_name().and_then(|n| n.to_str()) else {
                    continue;
                };
                if name.starts_with('.') {
                    continue;
                }
                let skill_file = entry.join("SKILL.md");
                if !skill_file.is_file() {
                    continue;
                }
                let slug = validate_slug(name)?;
                let raw = read_text(&skill_file)?;
                sources.push(SkillSource {
                    kind: SourceKind::Skill,
                    slug,
                    path: skill_file,
                    raw,
                });
            }
        }

        let commands_dir = uiflow.join("commands");
        if commands_dir.is_dir() {
            for entry in read_dir_sorted(&commands_dir)? {
                if !entry.is_file() {
                    continue;
                }
                let Some(name) = entry.file_name().and_then(|n| n.to_str()) else {
                    continue;
                };
                if name.starts_with('.') {
                    continue;
                }
                let Some(stem) = name.strip_suffix(".md") else {
                    continue;
                };
                let slug = validate_slug(stem)?;
                let raw = read_text(&entry)?;
                sources.push(SkillSource {
                    kind: SourceKind::Command,
                    slug,
                    path: entry,
                    raw,
                });
            }
        }

        sources.sort_by(|a, b| {
            a.kind
                .as_str()
                .cmp(b.kind.as_str())
                .then_with(|| a.slug.cmp(&b.slug))
        });
        Ok(sources)
    }

    /// Compile all sources into in-memory artifacts for `target`.
    pub fn compile(&self, target: TargetAgent) -> CoreResult<Vec<CompiledSkill>> {
        let sources = self.load_sources()?;
        sources
            .iter()
            .map(|source| compile_source(source, target))
            .collect()
    }

    /// Compile all sources for several targets.
    pub fn compile_all(&self, targets: &[TargetAgent]) -> CoreResult<Vec<CompiledSkill>> {
        let mut out = Vec::new();
        for &target in targets {
            out.extend(self.compile(target)?);
        }
        Ok(out)
    }

    /// Project sources to `target` with default options.
    pub fn project(&self, target: TargetAgent) -> CoreResult<ProjectionReport> {
        self.project_with_options(target, &ProjectOptions::default())
    }

    /// Project sources to one target, writing all changes in a single WAL transaction.
    ///
    /// Files that lack a managed header, or managed files edited after the last
    /// write (unless `allow_modified_overwrite` is set), are skipped and reported in
    /// [`ProjectionReport::skipped`] — they are never clobbered.
    pub fn project_with_options(
        &self,
        target: TargetAgent,
        options: &ProjectOptions,
    ) -> CoreResult<ProjectionReport> {
        let artifacts = self.compile(target)?;
        let mut operations: Vec<FileOperation> = Vec::new();
        let mut written: Vec<ProjectedFile> = Vec::new();
        let mut unchanged: Vec<ProjectedFile> = Vec::new();
        let mut skipped: Vec<ProjectionConflict> = Vec::new();
        let mut seen: HashSet<PathBuf> = HashSet::new();

        for artifact in artifacts {
            let path = self.home.join(&artifact.filename);
            if !seen.insert(path.clone()) {
                skipped.push(ProjectionConflict {
                    filename: artifact.filename.clone(),
                    path,
                    reason: "another artifact already targets this path".to_string(),
                });
                continue;
            }
            let existing = match fs::read_to_string(&path) {
                Ok(text) => Some(text),
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => None,
                Err(err) if err.kind() == std::io::ErrorKind::InvalidData => {
                    skipped.push(ProjectionConflict {
                        filename: artifact.filename.clone(),
                        path,
                        reason: "existing file is not valid UTF-8 (user-owned); left untouched"
                            .to_string(),
                    });
                    continue;
                }
                Err(err) => return Err(io_context(&path, err)),
            };
            if let Some(existing_text) = existing.as_deref() {
                if existing_text == artifact.content {
                    unchanged.push(ProjectedFile {
                        id: artifact.id,
                        filename: artifact.filename,
                        path,
                        sha256: artifact.sha256,
                    });
                    continue;
                }
                let inspection = ManagedFile::inspect(existing_text);
                if !inspection.managed {
                    skipped.push(ProjectionConflict {
                        filename: artifact.filename.clone(),
                        path,
                        reason: "existing file has no 'uiflow:managed' header; left untouched"
                            .to_string(),
                    });
                    continue;
                }
                if !inspection.intact && !options.allow_modified_overwrite {
                    skipped.push(ProjectionConflict {
                        filename: artifact.filename.clone(),
                        path,
                        reason:
                            "existing managed file has local edits (sha256 mismatch); left untouched"
                                .to_string(),
                    });
                    continue;
                }
            }
            operations.push(FileOperation::write(
                path.clone(),
                artifact.content.into_bytes(),
            ));
            written.push(ProjectedFile {
                id: artifact.id,
                filename: artifact.filename,
                path,
                sha256: artifact.sha256,
            });
        }

        let (tx_id, backup_dir) = if operations.is_empty() {
            (None, None)
        } else {
            let patcher = ConfigPatcher::new(self.uiflow_dir());
            let receipt = patcher.apply_transaction(&operations)?;
            (Some(receipt.tx_id), Some(receipt.backup_dir))
        };

        Ok(ProjectionReport {
            target,
            written,
            unchanged,
            skipped,
            tx_id,
            backup_dir,
        })
    }

    /// Project sources to several targets in sequence (each target gets its own WAL
    /// transaction).
    pub fn project_all(
        &self,
        targets: &[TargetAgent],
        options: &ProjectOptions,
    ) -> CoreResult<Vec<ProjectionReport>> {
        targets
            .iter()
            .map(|&target| self.project_with_options(target, options))
            .collect()
    }

    /// Project sources to all default targets (Cursor excluded unless requested).
    pub fn project_default_targets(
        &self,
        options: &ProjectOptions,
    ) -> CoreResult<Vec<ProjectionReport>> {
        self.project_all(&TargetAgent::DEFAULT_TARGETS, options)
    }

    /// Compile a workflow manifest into a single managed skill artifact for `target`.
    ///
    /// This is a convenience bridge for callers that want to project a declarative
    /// workflow as an agent skill without first writing it under `~/.uiflow/skills`.
    pub fn compile_workflow(
        &self,
        target: TargetAgent,
        workflow: &WorkflowManifest,
    ) -> CoreResult<CompiledSkill> {
        crate::workflows::validate_workflow(workflow)?;
        let slug = validate_slug(&workflow.id)?;
        let raw = render_workflow_skill_source(workflow);
        let source = SkillSource {
            kind: SourceKind::Skill,
            slug,
            path: PathBuf::from(format!("workflow:{}.json", workflow.id)),
            raw,
        };
        compile_source(&source, target)
    }
}

fn read_dir_sorted(dir: &Path) -> CoreResult<Vec<PathBuf>> {
    let mut entries = Vec::new();
    for entry in fs::read_dir(dir).map_err(|e| io_context(dir, e))? {
        let entry = entry.map_err(|e| io_context(dir, e))?;
        entries.push(entry.path());
    }
    entries.sort();
    Ok(entries)
}

fn read_text(path: &Path) -> CoreResult<String> {
    fs::read_to_string(path).map_err(|e| io_context(path, e))
}

/// Validate a canonical slug and return it unchanged.
///
/// Slugs must be valid Agent Skills names in every target harness: lowercase
/// ASCII letters/digits separated by single hyphens, with no leading or trailing
/// hyphen (for example `focus-build`).
pub fn validate_slug(slug: &str) -> CoreResult<String> {
    let is_boundary = |byte: &u8| byte.is_ascii_lowercase() || byte.is_ascii_digit();
    let valid = !slug.is_empty()
        && slug.len() <= 64
        && slug.as_bytes().first().is_some_and(is_boundary)
        && slug.as_bytes().last().is_some_and(is_boundary)
        && slug
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        && !slug.contains("--");
    if !valid {
        return Err(CoreError::Validation(format!(
            "invalid skill/command slug '{slug}': expected lowercase letters/digits separated by single hyphens (for example 'focus-build'), max 64 chars"
        )));
    }
    Ok(slug.to_string())
}

fn compile_source(source: &SkillSource, target: TargetAgent) -> CoreResult<CompiledSkill> {
    let parts = split_source(&source.raw);
    let fallback = match source.kind {
        SourceKind::Skill => format!("FormaDeck skill '{}'.", source.slug),
        SourceKind::Command => format!("FormaDeck command '/{}'.", source.slug),
    };
    let description = extract_description(parts.frontmatter.as_ref(), &parts.body, &fallback);
    let capability_tier = source.capability_tier()?;

    let (filename, payload, header_style, header_after_frontmatter) = match target {
        TargetAgent::Cursor => (
            if source.kind == SourceKind::Skill {
                target.skill_rel_path(&source.slug)
            } else {
                target.command_rel_path(&source.slug)
            },
            render_cursor_mdc(&parts, &description),
            HeaderStyle::HtmlComment,
            true,
        ),
        TargetAgent::GeminiCli if source.kind == SourceKind::Command => (
            target.command_rel_path(&source.slug),
            render_gemini_toml(&parts, &description),
            HeaderStyle::Hash,
            false,
        ),
        _ => match source.kind {
            SourceKind::Skill => (
                target.skill_rel_path(&source.slug),
                render_skill_markdown(source, &parts, &description),
                HeaderStyle::HtmlComment,
                true,
            ),
            SourceKind::Command => (
                target.command_rel_path(&source.slug),
                render_command_markdown(&parts, &description),
                HeaderStyle::HtmlComment,
                true,
            ),
        },
    };

    let managed = ManagedFile::with_style(payload, header_style)
        .with_header_after_frontmatter(header_after_frontmatter);
    let content = managed.render();
    let sha256 = sha256_hex(content.as_bytes());
    Ok(CompiledSkill {
        id: format!(
            "{}:{}/{}",
            target.as_str(),
            source.kind.as_str(),
            source.slug
        ),
        target_agent: target.as_str().to_string(),
        filename,
        content,
        sha256,
        capability_tier,
    })
}

fn render_skill_markdown(source: &SkillSource, parts: &SourceParts, description: &str) -> String {
    let mut frontmatter = parts.frontmatter.clone().unwrap_or_default();
    frontmatter.set("name", yaml_scalar(&source.slug));
    frontmatter.set("description", yaml_scalar(description));
    let mut out = frontmatter.render();
    out.push_str(&parts.body);
    out
}

fn render_command_markdown(parts: &SourceParts, description: &str) -> String {
    let mut frontmatter = parts.frontmatter.clone().unwrap_or_default();
    frontmatter.set("description", yaml_scalar(description));
    let mut out = frontmatter.render();
    out.push_str(&parts.body);
    out
}

fn render_cursor_mdc(parts: &SourceParts, description: &str) -> String {
    let mut frontmatter = Frontmatter::default();
    frontmatter.set("description", yaml_scalar(description));
    let globs = parts
        .frontmatter
        .as_ref()
        .and_then(|fm| fm.get("globs"))
        .map(unquote_yaml_scalar)
        .unwrap_or_default();
    frontmatter.set("globs", globs);
    let always_apply = parts
        .frontmatter
        .as_ref()
        .and_then(|fm| fm.get("alwaysApply"))
        .map(unquote_yaml_scalar)
        .filter(|v| v.eq_ignore_ascii_case("true") || v.eq_ignore_ascii_case("false"))
        .unwrap_or_else(|| "false".to_string())
        .to_ascii_lowercase();
    frontmatter.set("alwaysApply", always_apply);
    let mut out = frontmatter.render();
    out.push_str(&parts.body);
    out
}

fn render_gemini_toml(parts: &SourceParts, description: &str) -> String {
    let prompt = if parts.body.trim().is_empty() {
        description.to_string()
    } else {
        parts.body.clone()
    };
    let mut document = DocumentMut::new();
    document["description"] = value(description);
    document["prompt"] = value(prompt);
    document.to_string()
}

fn render_workflow_skill_source(workflow: &WorkflowManifest) -> String {
    let description = clean_single_line(
        &if workflow.description.trim().is_empty() {
            format!("Run the '{}' FormaDeck workflow.", workflow.name)
        } else {
            workflow.description.clone()
        },
        1024,
    );
    let mut body = String::new();
    body.push_str("---\n");
    body.push_str(&format!("name: {}\n", yaml_scalar(&workflow.id)));
    body.push_str(&format!("description: {}\n", yaml_scalar(&description)));
    body.push_str("---\n\n");
    body.push_str(&format!(
        "# {}\n\n{}\n\n",
        workflow.name,
        workflow.description.trim()
    ));
    if !workflow.modes.is_empty() {
        body.push_str("## Modes\n\n");
        for mode in &workflow.modes {
            body.push_str(&format!("- `{}`: {}\n", mode.id, mode.label));
        }
        body.push('\n');
    }
    if !workflow.rules.is_empty() {
        body.push_str("## Event rules\n\n");
        for rule in &workflow.rules {
            body.push_str(&format!("- `{}` on `{}`\n", rule.id, rule.on.event_kind));
        }
        body.push('\n');
    }
    body
}

/// Serialize a small summary of the default target layouts for docs/diagnostics.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TargetLayoutInfo {
    pub target: String,
    pub opt_in: bool,
    pub skill_path: String,
    pub command_path: String,
}

/// Return the relative destination patterns for every supported target.
pub fn target_layouts() -> Vec<TargetLayoutInfo> {
    TargetAgent::all()
        .into_iter()
        .map(|target| TargetLayoutInfo {
            target: target.as_str().to_string(),
            opt_in: target.requires_opt_in(),
            skill_path: target.skill_rel_path("<slug>"),
            command_path: target.command_rel_path("<slug>"),
        })
        .collect()
}

/// Parse a target from a string (re-exported convenience for CLI wiring).
pub fn parse_target(input: &str) -> CoreResult<TargetAgent> {
    TargetAgent::from_str(input)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::patcher::{ConfigPatcher, ManagedFile, RollbackOutcome};
    use std::sync::atomic::{AtomicU64, Ordering};

    static TEST_SEQ: AtomicU64 = AtomicU64::new(0);

    fn temp_home(label: &str) -> PathBuf {
        let seq = TEST_SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "uiflow-skills-{label}-{}-{}-{seq}",
            std::process::id(),
            crate::util::now_unix_millis()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join(".uiflow/skills/focus-build")).expect("mkdir skills");
        fs::create_dir_all(dir.join(".uiflow/commands")).expect("mkdir commands");
        fs::write(
            dir.join(".uiflow/skills/focus-build/SKILL.md"),
            "# Focus Build\n\nEnter deep work when a build starts.\n",
        )
        .expect("write skill");
        fs::write(
            dir.join(".uiflow/commands/check-status.md"),
            "---\ndescription: Show workspace status\nagent: build\n---\nReport the current status.\n",
        )
        .expect("write command");
        dir
    }

    #[test]
    fn compiles_skill_and_command_for_claude_code() {
        let home = temp_home("compile-claude");
        let compiler = SkillCompiler::new(&home);
        let artifacts = compiler.compile(TargetAgent::ClaudeCode).expect("compile");
        assert_eq!(artifacts.len(), 2);

        let skill = artifacts
            .iter()
            .find(|a| a.id.contains("skill/"))
            .expect("skill");
        assert_eq!(skill.filename, ".claude/skills/focus-build/SKILL.md");
        assert_eq!(skill.target_agent, "claude-code");
        assert_eq!(skill.capability_tier, CapabilityTier::L2Workflow);
        // Harnesses only parse YAML frontmatter when `---` is line 1, so the managed
        // header sits directly after the frontmatter block.
        assert!(skill.content.starts_with("---\n"));
        assert!(skill.content.contains("\n---\n<!-- uiflow:managed sha256="));
        assert!(skill.content.contains("name: focus-build"));
        assert!(skill
            .content
            .contains("description: Enter deep work when a build starts."));
        let inspection = ManagedFile::inspect(&skill.content);
        assert!(inspection.managed && inspection.intact);
        assert!(inspection.payload.starts_with("---\n"));
        assert_eq!(
            inspection.sha256,
            Some(ManagedFile::inspect(&skill.content).sha256.expect("sha"))
        );
        assert_eq!(skill.sha256, sha256_hex(skill.content.as_bytes()));

        let command = artifacts
            .iter()
            .find(|a| a.id.contains("command/"))
            .expect("command");
        assert_eq!(command.filename, ".claude/commands/check-status.md");
        assert!(command.content.starts_with("---\n"));
        assert!(command
            .content
            .contains("\n---\n<!-- uiflow:managed sha256="));
        assert!(command
            .content
            .contains("description: Show workspace status"));
        assert!(command.content.contains("agent: build"));
        assert!(command.content.ends_with("Report the current status.\n"));
        let command_inspection = ManagedFile::inspect(&command.content);
        assert!(command_inspection.managed && command_inspection.intact);
        assert!(command_inspection
            .payload
            .ends_with("Report the current status.\n"));

        let _ = fs::remove_dir_all(&home);
    }

    #[test]
    fn compiles_default_targets_with_expected_layouts() {
        let home = temp_home("compile-all");
        let compiler = SkillCompiler::new(&home);
        let artifacts = compiler
            .compile_all(&TargetAgent::DEFAULT_TARGETS)
            .expect("compile all");
        assert_eq!(artifacts.len(), 10);

        let find = |agent: &str, kind: &str| {
            artifacts
                .iter()
                .find(|a| a.target_agent == agent && a.id.contains(kind))
                .expect("artifact")
        };
        assert_eq!(
            find("opencode", "skill/").filename,
            ".config/opencode/skills/focus-build/SKILL.md"
        );
        assert_eq!(
            find("opencode", "command/").filename,
            ".config/opencode/commands/check-status.md"
        );
        assert_eq!(
            find("codex-cli", "skill/").filename,
            ".agents/skills/focus-build/SKILL.md"
        );
        assert_eq!(
            find("codex-cli", "command/").filename,
            ".codex/prompts/check-status.md"
        );
        assert_eq!(
            find("gemini-cli", "skill/").filename,
            ".gemini/skills/focus-build/SKILL.md"
        );
        assert_eq!(
            find("freebuff", "skill/").filename,
            ".agents/skills/focus-build/SKILL.md"
        );
        assert_eq!(
            find("freebuff", "command/").filename,
            ".freebuff/commands/check-status.md"
        );

        let gemini_command = find("gemini-cli", "command/");
        assert_eq!(
            gemini_command.filename,
            ".gemini/commands/check-status.toml"
        );
        assert!(gemini_command
            .content
            .starts_with("# uiflow:managed sha256="));
        let inspection = ManagedFile::inspect(&gemini_command.content);
        assert!(inspection.managed && inspection.intact);
        let payload = inspection.payload.clone();
        let doc: DocumentMut = payload.parse().expect("valid TOML");
        assert_eq!(doc["description"].as_str(), Some("Show workspace status"));
        assert!(doc["prompt"]
            .as_str()
            .unwrap_or_default()
            .contains("Report the current status."));
        assert_eq!(inspection.payload, payload);

        // Cursor is opt-in and never compiled by default.
        assert!(artifacts.iter().all(|a| a.target_agent != "cursor"));
        let _ = fs::remove_dir_all(&home);
    }

    #[test]
    fn compiles_optional_cursor_mdc_rules_with_frontmatter_first() {
        let home = temp_home("cursor");
        let compiler = SkillCompiler::new(&home);
        let artifacts = compiler.compile(TargetAgent::Cursor).expect("cursor");
        let skill = artifacts
            .iter()
            .find(|a| a.id.contains("skill/"))
            .expect("skill");
        assert_eq!(skill.filename, ".cursor/rules/focus-build.mdc");
        assert!(skill.content.starts_with("---\n"));
        assert!(skill
            .content
            .contains("description: Enter deep work when a build starts."));
        assert!(skill.content.contains("globs:"));
        assert!(skill.content.contains("alwaysApply: false"));
        let inspection = ManagedFile::inspect(&skill.content);
        assert!(inspection.managed && inspection.intact);

        let command = artifacts
            .iter()
            .find(|a| a.id.contains("command/"))
            .expect("command");
        assert_eq!(command.filename, ".cursor/rules/check-status.command.mdc");
        assert!(command
            .content
            .contains("description: Show workspace status"));

        assert!(TargetAgent::Cursor.requires_opt_in());
        assert!(!TargetAgent::ClaudeCode.requires_opt_in());
        assert_eq!(
            "codex".parse::<TargetAgent>().expect("parse"),
            TargetAgent::CodexCli
        );
        assert!("unknown-agent".parse::<TargetAgent>().is_err());
        let _ = fs::remove_dir_all(&home);
    }

    #[test]
    fn project_writes_managed_files_then_skips_unchanged_and_rolls_back() {
        let home = temp_home("project");
        let compiler = SkillCompiler::new(&home);
        let first = compiler.project(TargetAgent::ClaudeCode).expect("project");
        assert_eq!(first.written.len(), 2);
        assert!(first.skipped.is_empty());
        let tx_id = first.tx_id.clone().expect("tx id");
        assert!(first.has_changes());
        let skill_path = home.join(".claude/skills/focus-build/SKILL.md");
        let command_path = home.join(".claude/commands/check-status.md");
        assert!(skill_path.is_file() && command_path.is_file());

        let second = compiler
            .project(TargetAgent::ClaudeCode)
            .expect("project again");
        assert!(second.written.is_empty());
        assert_eq!(second.unchanged.len(), 2);
        assert!(second.tx_id.is_none());

        let patcher = ConfigPatcher::new(home.join(".uiflow"));
        let outcome: RollbackOutcome = patcher.undo(&tx_id).expect("undo");
        assert!(!outcome.already_rolled_back);
        assert_eq!(outcome.removed.len(), 2);
        assert!(!skill_path.exists());
        assert!(!command_path.exists());
        let _ = fs::remove_dir_all(&home);
    }

    #[test]
    fn project_never_clobbers_user_files_or_locally_edited_managed_files() {
        let home = temp_home("no-clobber");
        let compiler = SkillCompiler::new(&home);
        let user_skill = home.join(".claude/skills/focus-build/SKILL.md");
        fs::create_dir_all(user_skill.parent().expect("parent")).expect("mkdir");
        fs::write(&user_skill, "# My hand-written skill\n").expect("write user file");

        let report = compiler.project(TargetAgent::ClaudeCode).expect("project");
        assert_eq!(report.skipped.len(), 1);
        assert_eq!(
            report.skipped[0].filename,
            ".claude/skills/focus-build/SKILL.md"
        );
        assert_eq!(report.written.len(), 1, "command is still projected");
        assert_eq!(
            fs::read_to_string(&user_skill).expect("read"),
            "# My hand-written skill\n"
        );

        let managed_command = home.join(".claude/commands/check-status.md");
        let tampered = fs::read_to_string(&managed_command)
            .expect("read")
            .replace("Report the current status.", "Report something else.");
        fs::write(&managed_command, &tampered).expect("tamper");

        let report = compiler
            .project_with_options(
                TargetAgent::ClaudeCode,
                &ProjectOptions::new().with_allow_modified_overwrite(false),
            )
            .expect("project");
        assert!(report
            .skipped
            .iter()
            .any(|c| c.filename == ".claude/commands/check-status.md"));
        assert_eq!(
            fs::read_to_string(&managed_command).expect("read"),
            tampered
        );

        let report = compiler
            .project_with_options(
                TargetAgent::ClaudeCode,
                &ProjectOptions::new().with_allow_modified_overwrite(true),
            )
            .expect("forced project");
        assert_eq!(report.written.len(), 1);
        assert_ne!(
            fs::read_to_string(&managed_command).expect("read"),
            tampered
        );
        assert_eq!(
            fs::read_to_string(&user_skill).expect("read"),
            "# My hand-written skill\n"
        );
        let _ = fs::remove_dir_all(&home);
    }

    #[test]
    fn loads_capability_tier_from_frontmatter_and_rejects_bad_slugs() {
        let home = temp_home("tier");
        fs::write(
            home.join(".uiflow/skills/focus-build/SKILL.md"),
            "---\nname: focus-build\ndescription: Focus\ncapability_tier: L3_SHIM\n---\nBody\n",
        )
        .expect("write");
        let compiler = SkillCompiler::new(&home);
        let artifacts = compiler.compile(TargetAgent::ClaudeCode).expect("compile");
        let skill = artifacts
            .iter()
            .find(|a| a.id.contains("skill/"))
            .expect("skill");
        assert_eq!(skill.capability_tier, CapabilityTier::L3Shim);

        fs::create_dir_all(home.join(".uiflow/skills/Bad Slug")).expect("mkdir");
        fs::write(home.join(".uiflow/skills/Bad Slug/SKILL.md"), "Body").expect("write");
        assert!(compiler.load_sources().is_err());
        assert!(validate_slug("good-slug").is_ok());
        assert!(validate_slug("skill2").is_ok());
        for bad in [
            "../evil",
            "",
            "Bad-Slug",
            "bad_slug",
            "bad.slug",
            "bad--slug",
            "-bad",
            "bad-",
            "has space",
            "a/b",
        ] {
            assert!(validate_slug(bad).is_err(), "slug '{bad}' must be rejected");
        }
        let _ = fs::remove_dir_all(&home);
    }

    #[test]
    fn workflow_manifest_compiles_into_a_managed_skill() {
        let home = temp_home("workflow-skill");
        let compiler = SkillCompiler::new(&home);
        let workflow = uiflow_core::testing::sample_workflow();
        let artifact = compiler
            .compile_workflow(TargetAgent::ClaudeCode, &workflow)
            .expect("compile workflow");
        assert_eq!(
            artifact.filename,
            ".claude/skills/focus-build-loop/SKILL.md"
        );
        assert!(artifact.content.starts_with("---\n"));
        assert!(artifact.content.contains("name: focus-build-loop"));
        assert!(artifact.content.contains("on-build-error"));
        assert!(ManagedFile::inspect(&artifact.content).intact);
        let _ = fs::remove_dir_all(&home);
    }
}
