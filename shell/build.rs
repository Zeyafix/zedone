#![forbid(unsafe_code)]
include!("../scripts/comment-policy.rs");

use std::{fs, path::PathBuf};

fn push_resource(res: &mut Vec<u8>, type_id: u16, name_id: u16, data: &[u8]) {
    let data_len = u32::try_from(data.len()).expect("resource too large");
    res.extend_from_slice(&data_len.to_le_bytes());
    res.extend_from_slice(&32u32.to_le_bytes());
    res.extend_from_slice(&0xFFFFu16.to_le_bytes());
    res.extend_from_slice(&type_id.to_le_bytes());
    res.extend_from_slice(&0xFFFFu16.to_le_bytes());
    res.extend_from_slice(&name_id.to_le_bytes());
    res.extend_from_slice(&0u32.to_le_bytes());
    res.extend_from_slice(&0x1030u16.to_le_bytes());
    res.extend_from_slice(&0u16.to_le_bytes());
    res.extend_from_slice(&0u32.to_le_bytes());
    res.extend_from_slice(&0u32.to_le_bytes());
    res.extend_from_slice(data);
    let pad = (4 - (data.len() & 3)) & 3;
    res.resize(res.len() + pad, 0);
}

fn build_icon_res(ico: &[u8]) -> Vec<u8> {
    assert!(ico.len() >= 6, "invalid ICO header");
    let reserved = u16::from_le_bytes([ico[0], ico[1]]);
    let icon_type = u16::from_le_bytes([ico[2], ico[3]]);
    let count = usize::from(u16::from_le_bytes([ico[4], ico[5]]));
    assert!(reserved == 0 && icon_type == 1 && count > 0, "invalid ICO");
    let dir_end = 6 + count * 16;
    assert!(ico.len() >= dir_end, "truncated ICO directory");

    let mut res = Vec::with_capacity(ico.len() + (count + 2) * 40);
    res.extend_from_slice(&0u32.to_le_bytes());
    res.extend_from_slice(&32u32.to_le_bytes());
    res.extend_from_slice(&0xFFFFu16.to_le_bytes());
    res.extend_from_slice(&0u16.to_le_bytes());
    res.extend_from_slice(&0xFFFFu16.to_le_bytes());
    res.extend_from_slice(&0u16.to_le_bytes());
    res.extend_from_slice(&0u32.to_le_bytes());
    res.extend_from_slice(&0u16.to_le_bytes());
    res.extend_from_slice(&0u16.to_le_bytes());
    res.extend_from_slice(&0u32.to_le_bytes());
    res.extend_from_slice(&0u32.to_le_bytes());

    let mut group = Vec::with_capacity(6 + count * 14);
    group.extend_from_slice(&ico[0..6]);

    for index in 0..count {
        let entry = &ico[6 + index * 16..6 + (index + 1) * 16];
        let size = usize::try_from(u32::from_le_bytes([
            entry[8], entry[9], entry[10], entry[11],
        ]))
        .expect("icon size overflow");
        let offset = usize::try_from(u32::from_le_bytes([
            entry[12], entry[13], entry[14], entry[15],
        ]))
        .expect("icon offset overflow");
        let end = offset.checked_add(size).expect("icon range overflow");
        assert!(end <= ico.len(), "truncated ICO image payload");
        let id = u16::try_from(index + 1).expect("icon count overflow");
        push_resource(&mut res, 3, id, &ico[offset..end]);
        group.extend_from_slice(&entry[0..12]);
        group.extend_from_slice(&id.to_le_bytes());
    }

    push_resource(&mut res, 14, 1, &group);
    res
}

fn embed_windows_icon() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows")
        || std::env::var("CARGO_CFG_TARGET_ENV").as_deref() != Ok("msvc")
    {
        return;
    }
    let manifest_dir = PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").unwrap());
    let ico_path = manifest_dir.join("../packaging/icons/ZeDone.ico");
    println!("cargo:rerun-if-changed={}", ico_path.display());
    let ico = fs::read(&ico_path).expect("missing packaging/icons/ZeDone.ico");
    let res = build_icon_res(&ico);
    let out_dir = PathBuf::from(std::env::var_os("OUT_DIR").unwrap());
    let res_path = out_dir.join("zedone-icon.res");
    fs::write(&res_path, res).expect("failed to write zedone-icon.res");
    println!(
        "cargo:rustc-link-arg-bin=zedone-desktop={}",
        res_path.display()
    );
}

fn main() {
    check_source_comments();
    for name in ["ZEDONE_PACKAGE_CHANNEL", "ZEDONE_PACKAGE_VERSION"] {
        println!("cargo:rerun-if-env-changed={name}");
        println!(
            "cargo:rustc-env={name}={}",
            std::env::var(name).unwrap_or_default()
        );
    }
    embed_windows_icon();
}
