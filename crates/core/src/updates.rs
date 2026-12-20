use crate::{
    command::Command,
    replay::StateVersion,
    wire::{CommandRequest, CommandResponse},
};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

pub const DAY_MS: u64 = 86_400_000;
pub const MANUAL_DELAY_MS: u64 = 60_000;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum UpdateChannel {
    #[default]
    Stable,
    Nightly,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum UpdateCommand {
    Inspect {},
    Configure {
        automatic: bool,
        channel: UpdateChannel,
        expected: StateVersion,
    },
    Check {},
}
impl Command for UpdateCommand {
    const NAME: &'static str = "updates.execute";
    type Output = UpdateView;
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum UpdateStatus {
    Never,
    Checking,
    Current,
    Available,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum UpdateFailure {
    Network,
    InvalidFeed,
    RateLimited,
    Interrupted,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct UpdateRelease {
    pub version: String,
    pub channel: UpdateChannel,
    pub url: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct UpdateView {
    pub version: StateVersion,
    pub automatic: bool,
    pub channel: UpdateChannel,
    pub installed_version: String,
    pub installation_channel: String,
    pub status: UpdateStatus,
    pub failure: Option<UpdateFailure>,
    pub last_attempt_ms: Option<u64>,
    pub last_success_ms: Option<u64>,
    pub next_automatic_ms: Option<u64>,
    pub manual_after_ms: u64,
    pub release: Option<UpdateRelease>,
}

pub fn parse_version(value: &str) -> Option<[u16; 4]> {
    let values = value
        .split('.')
        .map(|part| {
            if part.is_empty()
                || part.len() > 1 && part.starts_with('0')
                || !part.bytes().all(|c| c.is_ascii_digit())
            {
                return None;
            }
            part.parse().ok()
        })
        .collect::<Option<Vec<_>>>()?;
    values.try_into().ok()
}

#[utoipa::path(post, path = "/v1/commands/updates.execute", operation_id = "updates_execute", request_body = CommandRequest<UpdateCommand>, responses((status = 200, body = CommandResponse<UpdateView>)), security(("access_key" = [])))]
pub fn execute_contract() {}

#[cfg(test)]
mod tests {
    use super::parse_version;

    #[test]
    fn parse_version_enforces_four_canonical_u16_components() {
        assert_eq!(parse_version("0.0.0.0"), Some([0, 0, 0, 0]));
        assert_eq!(parse_version("0.1.0.0"), Some([0, 1, 0, 0]));
        assert_eq!(parse_version("0.2.0.1"), Some([0, 2, 0, 1]));
        assert_eq!(
            parse_version("65535.65535.65535.65535"),
            Some([u16::MAX, u16::MAX, u16::MAX, u16::MAX])
        );
        for invalid in [
            "",
            "0.1.0",
            "0.1.0.0.0",
            "01.2.3.4",
            "0.01.0.0",
            "0.1.0.00",
            "0.1.0.-1",
            "+0.1.0.0",
            "0.1.0.65536",
            "v0.1.0.0",
            "0.1.0.0 ",
            " 0.1.0.0",
            "0.1..0",
            "0.1.a.0",
        ] {
            assert_eq!(parse_version(invalid), None, "{invalid}");
        }
    }
}
