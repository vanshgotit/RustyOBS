//! Configurable studio hotkey bindings (Phase 9).

use serde::{Deserialize, Serialize};

/// Actions that can be triggered via global or window hotkeys.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum HotkeyAction {
    ToggleRecording,
    ToggleStreaming,
    ToggleCapture,
    SaveReplayBuffer,
    NextScene,
    ToggleMuteMic,
}

/// Platform-agnostic key shortcut descriptor.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HotkeyBinding {
    pub action: HotkeyAction,
    pub key: String,
    pub cmd_or_ctrl: bool,
    pub shift: bool,
}

/// Collection of active studio hotkey bindings.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HotkeyMap {
    bindings: Vec<HotkeyBinding>,
}

impl Default for HotkeyMap {
    fn default() -> Self {
        Self {
            bindings: vec![
                HotkeyBinding {
                    action: HotkeyAction::ToggleRecording,
                    key: "r".to_owned(),
                    cmd_or_ctrl: true,
                    shift: false,
                },
                HotkeyBinding {
                    action: HotkeyAction::ToggleStreaming,
                    key: "s".to_owned(),
                    cmd_or_ctrl: true,
                    shift: true,
                },
                HotkeyBinding {
                    action: HotkeyAction::ToggleCapture,
                    key: "k".to_owned(),
                    cmd_or_ctrl: true,
                    shift: false,
                },
                HotkeyBinding {
                    action: HotkeyAction::SaveReplayBuffer,
                    key: "b".to_owned(),
                    cmd_or_ctrl: true,
                    shift: false,
                },
                HotkeyBinding {
                    action: HotkeyAction::ToggleMuteMic,
                    key: "m".to_owned(),
                    cmd_or_ctrl: true,
                    shift: false,
                },
                HotkeyBinding {
                    action: HotkeyAction::NextScene,
                    key: "n".to_owned(),
                    cmd_or_ctrl: true,
                    shift: true,
                },
            ],
        }
    }
}

impl HotkeyMap {
    /// Returns all configured bindings.
    #[inline]
    #[must_use]
    pub fn bindings(&self) -> &[HotkeyBinding] {
        &self.bindings
    }

    /// Resolves a key press against registered bindings.
    #[must_use]
    pub fn match_key(&self, key: &str, cmd_or_ctrl: bool, shift: bool) -> Option<HotkeyAction> {
        let normalized = key.to_ascii_lowercase();
        self.bindings
            .iter()
            .find(|b| b.key == normalized && b.cmd_or_ctrl == cmd_or_ctrl && b.shift == shift)
            .map(|b| b.action)
    }
}
