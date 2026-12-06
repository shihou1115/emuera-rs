use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReloadErbMode {
    /// Swap changed function bodies and keep VM and variable state. Falls back to `Full` if unsafe.
    #[default]
    Differential,
    /// Full reboot (`AppSession::reboot_game`).
    Full,
}
