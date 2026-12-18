use crate::{
    command::Command,
    replay::StateVersion,
    wire::{CommandRequest, CommandResponse},
};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct CleanupSelection {
    pub working_data: bool,
    pub automatic_copies: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum CleanupCommand {
    Inspect {},
    Prepare {
        selection: CleanupSelection,
        expected: StateVersion,
    },
    Apply {
        plan: String,
        expected: StateVersion,
        confirm_final_loss: bool,
    },
    Continue {
        plan: String,
        expected: StateVersion,
        confirm_final_loss: bool,
    },
    Cancel {
        plan: String,
        expected: StateVersion,
    },
}
impl CleanupCommand {
    pub fn expected(&self) -> Option<StateVersion> {
        match self {
            Self::Inspect {} => None,
            Self::Prepare { expected, .. }
            | Self::Apply { expected, .. }
            | Self::Continue { expected, .. }
            | Self::Cancel { expected, .. } => Some(*expected),
        }
    }
}
impl Command for CleanupCommand {
    const NAME: &'static str = "installation.cleanup";
    type Output = CleanupView;
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum CleanupPhase {
    Preparing,
    Prepared,
    Applying,
    Completed,
    Cancelled,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct CleanupItem {
    pub kind: String,
    pub location: String,
    pub files: Vec<String>,
    pub bytes: u64,
}
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct CleanupPlan {
    pub id: String,
    pub selection: CleanupSelection,
    pub phase: CleanupPhase,
    pub items: Vec<CleanupItem>,
    pub removed_files: usize,
    pub total_bytes: u64,
    pub preserved_unknown_files: usize,
}
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct CleanupView {
    pub version: StateVersion,
    pub normal_ready: bool,
    pub plan: Option<CleanupPlan>,
    pub reset_epoch: Option<String>,
}
#[utoipa::path(post, path = "/v1/commands/installation.cleanup", operation_id = "installation_cleanup", request_body = CommandRequest<CleanupCommand>, responses((status = 200, body = CommandResponse<CleanupView>)), security(("access_key" = [])))]
pub fn execute_contract() {}
