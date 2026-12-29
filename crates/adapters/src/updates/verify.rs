use ring::signature::{ED25519, UnparsedPublicKey};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, fs, io::Read, path::Path};
use zedone_core::updates::{
    MAX_MANIFEST_BYTES, MAX_PACKAGE_BYTES, UpdateChannel, UpdateFailure, UpdateTarget,
    parse_version,
};

pub const MAX_SIGNATURE_BYTES: usize = 256;

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ManifestPackage {
    pub file: String,
    pub bytes: u64,
    pub sha256: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub certificate_sha256: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct SignedManifest {
    pub schema: u32,
    pub repository: String,
    pub channel: UpdateChannel,
    pub version: String,
    pub tag: String,
    pub source: String,
    pub tree: String,
    pub packages: BTreeMap<String, ManifestPackage>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExpectedUpdate {
    pub installed_version: String,
    pub release_version: String,
    pub channel: UpdateChannel,
    pub target: UpdateTarget,
    pub android_certificate_sha256: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerifiedPackage {
    pub version: String,
    pub channel: UpdateChannel,
    pub target: UpdateTarget,
    pub file: String,
    pub bytes: u64,
    pub sha256: String,
    pub certificate_sha256: Option<String>,
}

pub fn decode_hex_fixed<const N: usize>(value: &str) -> Option<[u8; N]> {
    let trimmed = value.trim();
    if trimmed.len() != N * 2 {
        return None;
    }
    if !trimmed
        .bytes()
        .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    {
        return None;
    }
    let mut out = [0u8; N];
    for (idx, slot) in out.iter_mut().enumerate() {
        *slot = u8::from_str_radix(&trimmed[idx * 2..idx * 2 + 2], 16).ok()?;
    }
    Some(out)
}

fn is_lower_hex(value: &str, expected_len: usize) -> bool {
    value.len() == expected_len
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn valid_tag_for(channel: UpdateChannel, version: &str, tag: &str) -> bool {
    match channel {
        UpdateChannel::Stable => {
            if let Some(short) = version.strip_suffix(".0") {
                tag == format!("v{short}") || tag == format!("v{version}")
            } else {
                tag == format!("v{version}")
            }
        }
        UpdateChannel::Nightly => tag == format!("nightly-v{version}"),
    }
}

pub fn verify_manifest(
    manifest_bytes: &[u8],
    signature_bytes: &[u8],
    public_key: &[u8; 32],
    expected: &ExpectedUpdate,
) -> Result<VerifiedPackage, UpdateFailure> {
    if manifest_bytes.is_empty() || manifest_bytes.len() > MAX_MANIFEST_BYTES {
        return Err(UpdateFailure::InvalidFeed);
    }
    if signature_bytes.is_empty() || signature_bytes.len() > MAX_SIGNATURE_BYTES {
        return Err(UpdateFailure::UntrustedSignature);
    }
    let signature_text =
        std::str::from_utf8(signature_bytes).map_err(|_| UpdateFailure::UntrustedSignature)?;
    let signature =
        decode_hex_fixed::<64>(signature_text).ok_or(UpdateFailure::UntrustedSignature)?;

    let verifier = UnparsedPublicKey::new(&ED25519, public_key);
    verifier
        .verify(manifest_bytes, &signature)
        .map_err(|_| UpdateFailure::UntrustedSignature)?;

    let manifest: SignedManifest =
        serde_json::from_slice(manifest_bytes).map_err(|_| UpdateFailure::InvalidFeed)?;

    if manifest.schema != 1
        || manifest.repository != "Zeyafix/zedone"
        || !is_lower_hex(&manifest.source, 40)
        || !is_lower_hex(&manifest.tree, 40)
    {
        return Err(UpdateFailure::InvalidFeed);
    }
    if manifest.channel != expected.channel {
        return Err(UpdateFailure::ChannelMismatch);
    }

    let installed =
        parse_version(&expected.installed_version).ok_or(UpdateFailure::DowngradeRejected)?;
    let candidate = parse_version(&manifest.version).ok_or(UpdateFailure::InvalidFeed)?;
    if candidate <= installed {
        return Err(UpdateFailure::DowngradeRejected);
    }
    if manifest.version != expected.release_version {
        return Err(UpdateFailure::InvalidFeed);
    }
    if !valid_tag_for(manifest.channel, &manifest.version, &manifest.tag) {
        return Err(UpdateFailure::InvalidFeed);
    }

    let package = manifest
        .packages
        .get(expected.target.as_str())
        .ok_or(UpdateFailure::TargetMismatch)?;

    let expected_filename = expected
        .target
        .package_filename(manifest.channel, &manifest.version);
    if package.file != expected_filename
        || package.file.contains(['/', '\\', '\r', '\n', '\0'])
        || package.bytes == 0
        || package.bytes > MAX_PACKAGE_BYTES
    {
        return Err(UpdateFailure::TargetMismatch);
    }
    if !is_lower_hex(&package.sha256, 64) {
        return Err(UpdateFailure::InvalidFeed);
    }

    let verified_cert = if expected.target.is_android() {
        let Some(expected_cert) = expected.android_certificate_sha256.as_deref() else {
            return Err(UpdateFailure::VerificationUnavailable);
        };
        let Some(manifest_cert) = package.certificate_sha256.as_deref() else {
            return Err(UpdateFailure::CertificateMismatch);
        };
        let expected_bytes =
            decode_hex_fixed::<32>(expected_cert).ok_or(UpdateFailure::VerificationUnavailable)?;
        let manifest_bytes =
            decode_hex_fixed::<32>(manifest_cert).ok_or(UpdateFailure::CertificateMismatch)?;
        if expected_bytes != manifest_bytes {
            return Err(UpdateFailure::CertificateMismatch);
        }
        Some(manifest_cert.to_owned())
    } else {
        if package.certificate_sha256.is_some() {
            return Err(UpdateFailure::InvalidFeed);
        }
        None
    };

    Ok(VerifiedPackage {
        version: manifest.version,
        channel: manifest.channel,
        target: expected.target,
        file: package.file.clone(),
        bytes: package.bytes,
        sha256: package.sha256.clone(),
        certificate_sha256: verified_cert,
    })
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut out = String::with_capacity(64);
    for b in digest {
        use std::fmt::Write as _;
        let _ = write!(out, "{b:02x}");
    }
    out
}

pub fn is_safe_regular_file(path: &Path) -> bool {
    let Ok(meta) = fs::symlink_metadata(path) else {
        return false;
    };
    #[cfg(windows)]
    let redirected = {
        use std::os::windows::fs::MetadataExt;
        meta.file_attributes() & 0x400 != 0
    };
    #[cfg(not(windows))]
    let redirected = meta.file_type().is_symlink();
    !redirected && meta.is_file()
}

pub fn verify_file_sha256_and_size(
    path: &Path,
    expected_bytes: u64,
    expected_sha256: &str,
) -> Result<(), UpdateFailure> {
    if expected_bytes == 0 || expected_bytes > MAX_PACKAGE_BYTES {
        return Err(UpdateFailure::ChecksumMismatch);
    }
    let expected_digest =
        decode_hex_fixed::<32>(expected_sha256).ok_or(UpdateFailure::ChecksumMismatch)?;
    if !is_safe_regular_file(path) {
        return Err(UpdateFailure::ChecksumMismatch);
    }
    let mut file = fs::File::open(path).map_err(|_| UpdateFailure::ChecksumMismatch)?;
    let mut hasher = Sha256::new();
    let mut total: u64 = 0;
    let mut buf = [0u8; 64 * 1024];
    loop {
        let read = file
            .read(&mut buf)
            .map_err(|_| UpdateFailure::ChecksumMismatch)?;
        if read == 0 {
            break;
        }
        total = total.saturating_add(read as u64);
        if total > expected_bytes {
            return Err(UpdateFailure::ChecksumMismatch);
        }
        hasher.update(&buf[..read]);
    }
    if total != expected_bytes {
        return Err(UpdateFailure::ChecksumMismatch);
    }
    let actual: [u8; 32] = hasher.finalize().into();
    if actual != expected_digest {
        return Err(UpdateFailure::ChecksumMismatch);
    }
    Ok(())
}
