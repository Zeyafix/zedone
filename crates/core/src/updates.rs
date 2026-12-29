use crate::{
    command::Command,
    replay::StateVersion,
    wire::{CommandRequest, CommandResponse},
};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

pub const DAY_MS: u64 = 86_400_000;
pub const MANUAL_DELAY_MS: u64 = 60_000;
pub const MAX_MANIFEST_BYTES: usize = 64 * 1024;
pub const MAX_PACKAGE_BYTES: u64 = 128 * 1024 * 1024;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum UpdateChannel {
    #[default]
    Stable,
    Nightly,
}

impl UpdateChannel {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Stable => "stable",
            Self::Nightly => "nightly",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "stable" => Some(Self::Stable),
            "nightly" => Some(Self::Nightly),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum UpdateTarget {
    WindowsX64,
    AndroidAarch64,
    AndroidX86_64,
}

impl UpdateTarget {
    pub const fn current_platform() -> Option<Self> {
        #[cfg(all(target_os = "windows", target_arch = "x86_64"))]
        {
            Some(Self::WindowsX64)
        }
        #[cfg(all(target_os = "android", target_arch = "aarch64"))]
        {
            Some(Self::AndroidAarch64)
        }
        #[cfg(all(target_os = "android", target_arch = "x86_64"))]
        {
            Some(Self::AndroidX86_64)
        }
        #[cfg(not(any(
            all(target_os = "windows", target_arch = "x86_64"),
            all(target_os = "android", target_arch = "aarch64"),
            all(target_os = "android", target_arch = "x86_64")
        )))]
        {
            None
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::WindowsX64 => "windows_x64",
            Self::AndroidAarch64 => "android_aarch64",
            Self::AndroidX86_64 => "android_x86_64",
        }
    }

    pub const fn is_android(self) -> bool {
        matches!(self, Self::AndroidAarch64 | Self::AndroidX86_64)
    }

    pub fn package_filename(self, channel: UpdateChannel, version: &str) -> String {
        let suffix = match self {
            Self::WindowsX64 => "windows-x64.exe",
            Self::AndroidAarch64 => "android-aarch64.apk",
            Self::AndroidX86_64 => "android-x86_64.apk",
        };
        format!("ZeDone-{}-{version}-{suffix}", channel.as_str())
    }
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
    Download {
        expected: StateVersion,
    },
    CancelDownload {
        expected: StateVersion,
    },
    Install {
        expected: StateVersion,
    },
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

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum UpdateDownloadStatus {
    #[default]
    Idle,
    Downloading,
    Verifying,
    Ready,
    PermissionRequired,
    Installing,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum UpdateFailure {
    Network,
    InvalidFeed,
    RateLimited,
    Interrupted,
    UntrustedSignature,
    ChecksumMismatch,
    ChannelMismatch,
    TargetMismatch,
    DowngradeRejected,
    CertificateMismatch,
    VerificationUnavailable,
    InstallPermissionDenied,
    InstallFailed,
    Cancelled,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct UpdateRelease {
    pub version: String,
    pub channel: UpdateChannel,
    pub url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub manifest_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub signature_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub package_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub package_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub package_bytes: Option<u64>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct UpdateDownload {
    pub status: UpdateDownloadStatus,
    pub version: Option<String>,
    pub channel: Option<UpdateChannel>,
    pub target: Option<UpdateTarget>,
    pub downloaded_bytes: u64,
    pub total_bytes: Option<u64>,
    pub sha256: Option<String>,
    pub failure: Option<UpdateFailure>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct UpdateView {
    pub version: StateVersion,
    pub automatic: bool,
    pub channel: UpdateChannel,
    pub installed_version: String,
    pub installation_channel: String,
    pub target: Option<UpdateTarget>,
    pub status: UpdateStatus,
    pub failure: Option<UpdateFailure>,
    pub last_attempt_ms: Option<u64>,
    pub last_success_ms: Option<u64>,
    pub next_automatic_ms: Option<u64>,
    pub manual_after_ms: u64,
    pub release: Option<UpdateRelease>,
    pub can_download: bool,
    pub download: UpdateDownload,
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
    use super::{UpdateChannel, UpdateTarget, parse_version};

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

    #[test]
    fn update_channel_and_target_filenames_are_canonical() {
        assert_eq!(UpdateChannel::parse("stable"), Some(UpdateChannel::Stable));
        assert_eq!(
            UpdateChannel::parse("nightly"),
            Some(UpdateChannel::Nightly)
        );
        assert_eq!(UpdateChannel::parse("development"), None);
        assert_eq!(
            UpdateTarget::WindowsX64.package_filename(UpdateChannel::Stable, "0.3.0.0"),
            "ZeDone-stable-0.3.0.0-windows-x64.exe"
        );
        assert_eq!(
            UpdateTarget::AndroidAarch64.package_filename(UpdateChannel::Nightly, "0.3.0.1"),
            "ZeDone-nightly-0.3.0.1-android-aarch64.apk"
        );
        assert_eq!(
            UpdateTarget::AndroidX86_64.package_filename(UpdateChannel::Stable, "0.3.0.0"),
            "ZeDone-stable-0.3.0.0-android-x86_64.apk"
        );
    }
}
