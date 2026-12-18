use crate::{
    command::Command,
    replay::{CommandId, StateVersion},
    wire::{CommandRequest, CommandResponse},
};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum SetupCommand {
    Inspect {},
    Initialize {
        expected: StateVersion,
        confirmed: bool,
    },
    Cancel {
        expected: StateVersion,
        #[schema(schema_with = crate::replay::byte_array_schema::<16>)]
        initialization: CommandId,
    },
}

impl Command for SetupCommand {
    const NAME: &'static str = "installation.setup";
    type Output = SetupView;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum SetupPhase {
    Available,
    Pending,
    Initialized,
    Blocked,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct SetupView {
    pub phase: SetupPhase,
    pub version: StateVersion,
    pub initialization: Option<SetupId>,
    pub pending_expected: Option<StateVersion>,
    pub subject: Option<String>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(transparent)]
pub struct SetupId(pub CommandId);

impl utoipa::PartialSchema for SetupId {
    fn schema() -> utoipa::openapi::RefOr<utoipa::openapi::schema::Schema> {
        crate::replay::byte_array_schema::<16>().into()
    }
}
impl ToSchema for SetupId {}

#[utoipa::path(post, path = "/v1/commands/installation.setup", operation_id = "installation_setup", request_body = CommandRequest<SetupCommand>, responses((status = 200, body = CommandResponse<SetupView>)), security(("access_key" = [])))]
pub fn execute_contract() {}
