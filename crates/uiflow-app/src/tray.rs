//! Lightweight system-tray menu model and action dispatch.
//!
//! Desktop builds intentionally avoid a native `tray-icon` dependency (Linux CI
//! installs only X11 headers). Instead the daemon exposes its five-item tray
//! menu over IPC (`tray.menu` / `tray.invoke`) and the desktop shell renders
//! those items with whatever native menu surface is available. Every action
//! maps to a daemon operation:
//!
//! * `Pause Overlay` → suspend/resume the companion overlay (`daemon.pause`),
//! * `Switch Mode` → cycle to the next workflow mode (`mode.switch`),
//! * `Open Studio` → focus/open FormaDeck Studio (`studio.open`),
//! * `Undo Last` → roll back the newest committed transaction (`daemon.undo`),
//! * `Quit` → shut the daemon down (`daemon.shutdown`).

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

/// Tray action identifiers (stable IPC values).
pub const TRAY_PAUSE_OVERLAY: &str = "pause_overlay";
pub const TRAY_SWITCH_MODE: &str = "switch_mode";
pub const TRAY_OPEN_STUDIO: &str = "open_studio";
pub const TRAY_UNDO_LAST: &str = "undo_last";
pub const TRAY_QUIT: &str = "quit";

/// Actions available from the tray menu.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TrayAction {
    PauseOverlay,
    SwitchMode,
    OpenStudio,
    UndoLast,
    Quit,
}

impl TrayAction {
    /// Menu order, top to bottom.
    pub const ALL: [TrayAction; 5] = [
        TrayAction::PauseOverlay,
        TrayAction::SwitchMode,
        TrayAction::OpenStudio,
        TrayAction::UndoLast,
        TrayAction::Quit,
    ];

    pub fn id(self) -> &'static str {
        match self {
            Self::PauseOverlay => TRAY_PAUSE_OVERLAY,
            Self::SwitchMode => TRAY_SWITCH_MODE,
            Self::OpenStudio => TRAY_OPEN_STUDIO,
            Self::UndoLast => TRAY_UNDO_LAST,
            Self::Quit => TRAY_QUIT,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::PauseOverlay => "Pause Overlay",
            Self::SwitchMode => "Switch Mode",
            Self::OpenStudio => "Open Studio",
            Self::UndoLast => "Undo Last",
            Self::Quit => "Quit",
        }
    }

    /// Parse an action from its id (snake_case, kebab-case, or case-insensitive label).
    pub fn parse(raw: &str) -> Option<Self> {
        let normalized = raw.trim().to_ascii_lowercase().replace(['-', ' '], "_");
        match normalized.as_str() {
            "pause_overlay" | "pause" | "toggle_pause" | "resume_overlay" => Some(Self::PauseOverlay),
            "switch_mode" | "next_mode" => Some(Self::SwitchMode),
            "open_studio" | "studio" => Some(Self::OpenStudio),
            "undo_last" | "undo" => Some(Self::UndoLast),
            "quit" | "exit" => Some(Self::Quit),
            _ => None,
        }
    }
}

/// One rendered tray menu item.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrayMenuItem {
    pub id: String,
    pub label: String,
    pub enabled: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub checked: Option<bool>,
}

/// Tray menu snapshot returned by `tray.menu`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrayMenu {
    pub items: Vec<TrayMenuItem>,
    pub paused: bool,
    pub mode_id: Option<String>,
    pub mode_label: Option<String>,
    pub can_undo: bool,
}

/// Build the five-item tray menu for the current daemon state.
pub fn tray_menu(paused: bool, mode: Option<(&str, &str)>, can_undo: bool) -> TrayMenu {
    let items = TrayAction::ALL
        .iter()
        .map(|action| {
            let enabled = match action {
                TrayAction::UndoLast => can_undo,
                TrayAction::SwitchMode => mode.is_some(),
                _ => true,
            };
            let checked = match action {
                TrayAction::PauseOverlay => Some(paused),
                _ => None,
            };
            TrayMenuItem {
                id: action.id().to_string(),
                label: action.label().to_string(),
                enabled,
                checked,
            }
        })
        .collect();
    TrayMenu {
        items,
        paused,
        mode_id: mode.map(|(id, _)| id.to_string()),
        mode_label: mode.map(|(_, label)| label.to_string()),
        can_undo,
    }
}

/// Result of invoking a tray action.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TrayInvocation {
    pub action: String,
    pub performed: bool,
    pub message: String,
    pub detail: Value,
}

impl TrayInvocation {
    pub fn to_json(&self) -> Value {
        json!({
            "action": self.action,
            "performed": self.performed,
            "message": self.message,
            "detail": self.detail,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn menu_has_the_five_contract_items_in_order() {
        let menu = tray_menu(false, Some(("writing", "Writing")), true);
        let labels: Vec<&str> = menu.items.iter().map(|item| item.label.as_str()).collect();
        assert_eq!(
            labels,
            vec!["Pause Overlay", "Switch Mode", "Open Studio", "Undo Last", "Quit"]
        );
        assert!(menu.items.iter().all(|item| item.enabled));
        assert_eq!(menu.items[0].checked, Some(false));
        assert_eq!(menu.mode_id.as_deref(), Some("writing"));

        let paused = tray_menu(true, None, false);
        assert_eq!(paused.items[0].checked, Some(true));
        assert!(!paused.items[1].enabled, "switch mode needs an active workflow");
        assert!(!paused.items[3].enabled, "undo needs a committed transaction");
    }

    #[test]
    fn action_ids_round_trip_and_accept_aliases() {
        for action in TrayAction::ALL {
            assert_eq!(TrayAction::parse(action.id()), Some(action));
            assert_eq!(TrayAction::parse(action.label()), Some(action));
        }
        assert_eq!(TrayAction::parse("pause"), Some(TrayAction::PauseOverlay));
        assert_eq!(TrayAction::parse("undo"), Some(TrayAction::UndoLast));
        assert_eq!(TrayAction::parse("bogus"), None);
    }
}
