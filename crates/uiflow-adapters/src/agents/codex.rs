//! Codex CLI adapter: TOML patch for `~/.codex/config.toml` (inline lifecycle
//! hooks + `features.hooks`) and Petdex-compatible sprite sync into
//! `~/.codex/pets/uiflow-active/`.

use std::path::{Component, Path, PathBuf};

use serde_json::{json, Value};
use toml_edit::{value, ArrayOfTables, DocumentMut, Item, Table};
use uiflow_core::{BoxFuture, CoreResult, PatchPlan, TargetAdapter, TargetKind, ThemeManifest};

use super::common::{
    adapter_err, hook_command, is_managed_command, is_managed_hook_command, read_optional_text,
    remove_dir_if_exists, remove_file_if_exists, require_home, resolve_home, tilde,
    write_bytes_atomic, PlanBuilder, SOURCE_CODEX,
};
use super::png::{
    png_dimensions, render_petdex_spritesheet, PET_FRAME_HEIGHT, PET_FRAME_WIDTH, PET_COLUMNS,
    PET_ROWS, PET_SHEET_HEIGHT, PET_SHEET_WIDTH,
};

pub const ADAPTER_ID: &str = "codex-cli";

const HOOK_EVENTS: &[(&str, Option<&str>)] = &[
    ("UserPromptSubmit", None),
    ("PreToolUse", Some("*")),
    ("PermissionRequest", Some("*")),
    ("PostToolUse", Some("*")),
    ("Stop", None),
];

const PET_DIR_NAME: &str = "uiflow-active";

/// Codex CLI coding-agent adapter.
#[derive(Debug, Clone)]
pub struct CodexAdapter {
    home: Option<PathBuf>,
    petdex_source: Option<PathBuf>,
}

impl CodexAdapter {
    pub fn new() -> Self {
        Self {
            home: resolve_home(),
            petdex_source: None,
        }
    }

    pub fn with_home(home: impl Into<PathBuf>) -> Self {
        Self {
            home: Some(home.into()),
            petdex_source: None,
        }
    }

    /// Override the directory searched for a Petdex package (`pet.json` + spritesheet).
    /// Accepts either the package directory itself or a parent directory that
    /// contains a package named after `theme.companion.avatar_id`.
    pub fn with_petdex_source(mut self, source: impl Into<PathBuf>) -> Self {
        self.petdex_source = Some(source.into());
        self
    }

    pub fn config_path(&self) -> CoreResult<PathBuf> {
        Ok(require_home(&self.home, ADAPTER_ID)?
            .join(".codex")
            .join("config.toml"))
    }

    pub fn pets_active_dir(&self) -> CoreResult<PathBuf> {
        Ok(require_home(&self.home, ADAPTER_ID)?
            .join(".codex")
            .join("pets")
            .join(PET_DIR_NAME))
    }

    fn apply_theme_sync(&self, theme: &ThemeManifest) -> CoreResult<PatchPlan> {
        theme.validate()?;
        let home = require_home(&self.home, ADAPTER_ID)?.to_path_buf();
        let config_path = home.join(".codex").join("config.toml");
        let pet_dir = home.join(".codex").join("pets").join(PET_DIR_NAME);

        let before = read_optional_text(&config_path)?.unwrap_or_default();
        let after = patch_codex_config(&before, ADAPTER_ID)?;
        // Resolve and validate the pet assets before writing anything, so an invalid
        // Petdex package never leaves a half-applied config behind.
        let source = self.resolve_pet_source(&home, theme);
        let assets = load_pet_assets(source.as_deref(), theme, ADAPTER_ID)?;

        let mut plan = PlanBuilder::new(ADAPTER_ID, config_path.display().to_string());
        plan.apply_text_file(
            &config_path,
            &tilde(".codex/config.toml"),
            &after,
            false,
        )?;

        plan.apply_text_file(
            &pet_dir.join("pet.json"),
            &tilde(&format!(".codex/pets/{PET_DIR_NAME}/pet.json")),
            &assets.manifest,
            false,
        )?;
        plan.apply_bytes_file(
            &pet_dir.join(&assets.spritesheet_file),
            &tilde(&format!(
                ".codex/pets/{PET_DIR_NAME}/{}",
                assets.spritesheet_file
            )),
            &assets.spritesheet,
        )?;
        for other in ["spritesheet.png", "spritesheet.webp"] {
            if other != assets.spritesheet_file {
                remove_file_if_exists(&pet_dir.join(other))?;
            }
        }
        Ok(plan.finish())
    }

    fn reset_sync(&self) -> CoreResult<()> {
        let config_path = self.config_path()?;
        if let Some(before) = read_optional_text(&config_path)? {
            if !before.trim().is_empty() {
                if let Some(after) = reset_codex_config(&before, ADAPTER_ID)? {
                    if after != before {
                        write_bytes_atomic(&config_path, after.as_bytes(), false)?;
                    }
                }
            }
        }
        remove_dir_if_exists(&self.pets_active_dir()?)?;
        Ok(())
    }

    fn resolve_pet_source(&self, home: &Path, theme: &ThemeManifest) -> Option<PathBuf> {
        let avatar_id = theme.companion.avatar_id.as_deref()?;
        let safe_name = safe_component(avatar_id)?;

        let mut candidates = Vec::new();
        if let Some(source) = &self.petdex_source {
            candidates.push(source.join(&safe_name));
            candidates.push(source.clone());
        }
        candidates.push(home.join(".uiflow").join("pets").join(&safe_name));
        candidates.push(home.join(".petdex").join("pets").join(&safe_name));
        candidates
            .into_iter()
            .find(|candidate| candidate.join("pet.json").is_file())
    }
}

impl Default for CodexAdapter {
    fn default() -> Self {
        Self::new()
    }
}

impl TargetAdapter for CodexAdapter {
    fn id(&self) -> &str {
        ADAPTER_ID
    }

    fn display_name(&self) -> &str {
        "Codex CLI"
    }

    fn kind(&self) -> TargetKind {
        TargetKind::Agent
    }

    fn detect(&self) -> BoxFuture<'_, CoreResult<bool>> {
        let home = self.home.clone();
        Box::pin(async move {
            Ok(home.is_some_and(|home| home.join(".codex").is_dir()))
        })
    }

    fn apply_theme(&self, theme: &ThemeManifest) -> BoxFuture<'_, CoreResult<PatchPlan>> {
        let theme = theme.clone();
        Box::pin(async move { self.apply_theme_sync(&theme) })
    }

    fn reset(&self) -> BoxFuture<'_, CoreResult<()>> {
        Box::pin(async move { self.reset_sync() })
    }
}

fn safe_component(input: &str) -> Option<String> {
    if input.is_empty() || input == "." || input == ".." {
        return None;
    }
    let valid = input
        .chars()
        .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_' | '.'));
    if valid {
        Some(input.to_string())
    } else {
        None
    }
}

fn new_codex_hook_group(event: &str, matcher: Option<&str>) -> Table {
    let mut group = Table::new();
    if let Some(matcher) = matcher {
        group["matcher"] = value(matcher);
    }
    let mut handlers = ArrayOfTables::new();
    let mut handler = Table::new();
    handler["type"] = value("command");
    handler["command"] = value(hook_command(SOURCE_CODEX, event));
    handlers.push(handler);
    group["hooks"] = Item::ArrayOfTables(handlers);
    group
}

fn codex_event_is_current(aot: &ArrayOfTables, event: &str) -> bool {
    let expected = hook_command(SOURCE_CODEX, event);
    let mut managed_count = 0usize;
    let mut exact = false;
    for group in aot.iter() {
        let Some(handlers) = group.get("hooks").and_then(Item::as_array_of_tables) else {
            continue;
        };
        for handler in handlers.iter() {
            let Some(command) = handler.get("command").and_then(Item::as_str) else {
                continue;
            };
            if is_managed_hook_command(command, SOURCE_CODEX, event) {
                managed_count += 1;
                if command == expected {
                    exact = true;
                }
            }
        }
    }
    managed_count == 1 && exact
}

fn merge_codex_event(
    doc: &mut DocumentMut,
    event: &str,
    matcher: Option<&str>,
    adapter: &str,
) -> CoreResult<()> {
    if doc.get("hooks").is_none() {
        doc.insert("hooks", Item::Table(Table::new()));
    }
    let hooks = doc
        .get_mut("hooks")
        .and_then(Item::as_table_mut)
        .ok_or_else(|| adapter_err(adapter, "`hooks` must be a table"))?;

    let Some(item) = hooks.get_mut(event) else {
        let mut aot = ArrayOfTables::new();
        aot.push(new_codex_hook_group(event, matcher));
        hooks.insert(event, Item::ArrayOfTables(aot));
        return Ok(());
    };
    let aot = item.as_array_of_tables_mut().ok_or_else(|| {
        adapter_err(
            adapter,
            format!("`hooks.{event}` must be an array of tables ([[hooks.{event}]])"),
        )
    })?;
    if codex_event_is_current(aot, event) {
        return Ok(());
    }

    let current_command = hook_command(SOURCE_CODEX, event);
    let mut fresh_handler_used = false;
    let mut rebuilt = ArrayOfTables::new();
    for group in aot.iter() {
        let mut group = group.clone();
        let mut drop_group = false;
        if let Some(handlers_item) = group.get_mut("hooks") {
            let handlers = handlers_item.as_array_of_tables_mut().ok_or_else(|| {
                adapter_err(
                    adapter,
                    format!("`hooks.{event}[].hooks` must be an array of tables"),
                )
            })?;
            let original_len = handlers.len();
            let mut kept = ArrayOfTables::new();
            for handler in handlers.iter() {
                let command = handler
                    .get("command")
                    .and_then(Item::as_str)
                    .unwrap_or_default();
                if is_managed_hook_command(command, SOURCE_CODEX, event) {
                    if !fresh_handler_used {
                        let mut fresh = Table::new();
                        fresh["type"] = value("command");
                        fresh["command"] = value(current_command.as_str());
                        kept.push(fresh);
                        fresh_handler_used = true;
                    }
                } else {
                    kept.push(handler.clone());
                }
            }
            if original_len > 0 && kept.is_empty() {
                drop_group = true;
            } else {
                *handlers = kept;
            }
        }
        if !drop_group {
            rebuilt.push(group);
        }
    }
    if !fresh_handler_used {
        rebuilt.push(new_codex_hook_group(event, matcher));
    }
    *aot = rebuilt;
    Ok(())
}

fn ensure_features_hooks(doc: &mut DocumentMut, adapter: &str) -> CoreResult<()> {
    if doc.get("features").is_none() {
        doc.insert("features", Item::Table(Table::new()));
    }
    let features = doc
        .get_mut("features")
        .and_then(Item::as_table_mut)
        .ok_or_else(|| adapter_err(adapter, "`features` must be a table"))?;
    if features.get("hooks").and_then(Item::as_bool) != Some(true) {
        features["hooks"] = value(true);
    }
    Ok(())
}

/// Patch Codex `config.toml` text with inline lifecycle hooks.
pub(crate) fn patch_codex_config(original: &str, adapter: &str) -> CoreResult<String> {
    let mut doc: DocumentMut = if original.trim().is_empty() {
        DocumentMut::new()
    } else {
        original
            .parse()
            .map_err(|err| adapter_err(adapter, format!("invalid TOML: {err}")))?
    };

    if let Some(item) = doc.get("hooks") {
        if item.as_table().is_none() {
            return Err(adapter_err(adapter, "`hooks` must be a table"));
        }
    }
    if let Some(item) = doc.get("features") {
        if item.as_table().is_none() {
            return Err(adapter_err(adapter, "`features` must be a table"));
        }
    }

    for &(event, matcher) in HOOK_EVENTS {
        merge_codex_event(&mut doc, event, matcher, adapter)?;
    }
    ensure_features_hooks(&mut doc, adapter)?;

    let mut out = doc.to_string();
    if !out.ends_with('\n') {
        out.push('\n');
    }
    Ok(out)
}

fn reset_codex_config(original: &str, adapter: &str) -> CoreResult<Option<String>> {
    let mut doc: DocumentMut = original
        .parse()
        .map_err(|err| adapter_err(adapter, format!("invalid TOML: {err}")))?;

    let (changed, hooks_empty) = {
        let Some(hooks) = doc.get_mut("hooks").and_then(Item::as_table_mut) else {
            return Ok(None);
        };
        let event_names: Vec<String> = hooks.iter().map(|(key, _)| key.to_string()).collect();
        let mut changed = false;
        for event in event_names {
            let Some(item) = hooks.get_mut(&event) else {
                continue;
            };
            let Some(aot) = item.as_array_of_tables_mut() else {
                continue;
            };
            let mut rebuilt = ArrayOfTables::new();
            let mut event_changed = false;
            for group in aot.iter() {
                let mut group = group.clone();
                let mut drop_group = false;
                if let Some(handlers_item) = group.get_mut("hooks") {
                    let Some(handlers) = handlers_item.as_array_of_tables_mut() else {
                        rebuilt.push(group);
                        continue;
                    };
                    let original_len = handlers.len();
                    let mut kept = ArrayOfTables::new();
                    for handler in handlers.iter() {
                        let command = handler
                            .get("command")
                            .and_then(Item::as_str)
                            .unwrap_or_default();
                        if is_managed_command(command, SOURCE_CODEX) {
                            event_changed = true;
                        } else {
                            kept.push(handler.clone());
                        }
                    }
                    if original_len > 0 && kept.is_empty() {
                        drop_group = true;
                    } else {
                        *handlers = kept;
                    }
                }
                if !drop_group {
                    rebuilt.push(group);
                }
            }
            if event_changed {
                changed = true;
                if rebuilt.is_empty() {
                    hooks.remove(&event);
                } else {
                    *aot = rebuilt;
                }
            }
        }
        (changed, hooks.is_empty())
    };

    if !changed {
        return Ok(None);
    }
    if hooks_empty {
        doc.remove("hooks");
    }
    let mut text = doc.to_string();
    if !text.ends_with('\n') {
        text.push('\n');
    }
    if text == original {
        Ok(None)
    } else {
        Ok(Some(text))
    }
}

struct PetAssets {
    manifest: String,
    spritesheet_file: String,
    spritesheet: Vec<u8>,
}

fn load_pet_assets(
    source: Option<&Path>,
    theme: &ThemeManifest,
    adapter: &str,
) -> CoreResult<PetAssets> {
    if let Some(dir) = source {
        return load_source_pet(dir, theme, adapter);
    }
    Ok(generate_placeholder_pet(theme))
}

fn load_source_pet(dir: &Path, theme: &ThemeManifest, adapter: &str) -> CoreResult<PetAssets> {
    let manifest_path = dir.join("pet.json");
    let raw = read_optional_text(&manifest_path)?
        .ok_or_else(|| adapter_err(adapter, format!("missing pet.json in {}", dir.display())))?;
    let mut manifest: Value = serde_json::from_str(&raw).map_err(|err| {
        adapter_err(adapter, format!("invalid pet.json in {}: {err}", dir.display()))
    })?;
    let object = manifest.as_object_mut().ok_or_else(|| {
        adapter_err(adapter, format!("pet.json in {} must be an object", dir.display()))
    })?;

    let spritesheet_rel = object
        .get("spritesheetPath")
        .and_then(Value::as_str)
        .unwrap_or("spritesheet.webp")
        .to_string();
    let spritesheet_file = safe_spritesheet_name(&spritesheet_rel).ok_or_else(|| {
        adapter_err(
            adapter,
            format!("pet.json spritesheetPath must be a single relative file: {spritesheet_rel}"),
        )
    })?;
    let spritesheet_path = dir.join(&spritesheet_file);
    let spritesheet = std::fs::read(&spritesheet_path).map_err(|err| {
        adapter_err(
            adapter,
            format!(
                "cannot read Petdex spritesheet {}: {err}",
                spritesheet_path.display()
            ),
        )
    })?;
    if spritesheet_file.ends_with(".png") {
        match png_dimensions(&spritesheet) {
            Some((width, height)) => {
                if width != PET_SHEET_WIDTH || height != PET_SHEET_HEIGHT {
                    return Err(adapter_err(
                        adapter,
                        format!(
                            "Petdex spritesheet must be {PET_SHEET_WIDTH}x{PET_SHEET_HEIGHT}, got {width}x{height}"
                        ),
                    ));
                }
            }
            None => {
                return Err(adapter_err(adapter, "Petdex spritesheet PNG is invalid"));
            }
        }
    }

    object.insert("id".into(), Value::String(PET_DIR_NAME.into()));
    if object
        .get("displayName")
        .and_then(Value::as_str)
        .is_none_or(str::is_empty)
    {
        object.insert(
            "displayName".into(),
            Value::String(format!("FormaDeck {}", theme.name)),
        );
    }
    object.insert(
        "spritesheetPath".into(),
        Value::String(spritesheet_file.clone()),
    );

    let mut manifest_text = serde_json::to_string_pretty(&manifest)?;
    manifest_text.push('\n');
    Ok(PetAssets {
        manifest: manifest_text,
        spritesheet_file,
        spritesheet,
    })
}

fn safe_spritesheet_name(relative: &str) -> Option<String> {
    let mut components = Path::new(relative).components();
    match (components.next(), components.next()) {
        (Some(Component::Normal(name)), None) => {
            let name = name.to_str()?.to_string();
            if name == "pet.json" {
                None
            } else {
                Some(name)
            }
        }
        _ => None,
    }
}

fn generate_placeholder_pet(theme: &ThemeManifest) -> PetAssets {
    let manifest = json!({
        "id": PET_DIR_NAME,
        "displayName": format!("FormaDeck {}", theme.name),
        "description": format!(
            "Active FormaDeck companion for theme '{}' ({}). Place a Petdex package in ~/.uiflow/pets/{}/ to replace the generated spritesheet.",
            theme.id,
            theme.name,
            theme.companion.avatar_id.as_deref().unwrap_or("avatar")
        ),
        "spritesheetPath": "spritesheet.png",
        "frame": {
            "width": PET_FRAME_WIDTH,
            "height": PET_FRAME_HEIGHT,
            "columns": PET_COLUMNS,
            "rows": PET_ROWS
        },
        "spriteVersionNumber": 1
    });
    let mut manifest_text = serde_json::to_string_pretty(&manifest).unwrap_or_default();
    manifest_text.push('\n');
    PetAssets {
        manifest: manifest_text,
        spritesheet_file: "spritesheet.png".into(),
        spritesheet: render_petdex_spritesheet(theme),
    }
}
