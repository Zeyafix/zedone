#![forbid(unsafe_code)]
include!("../../scripts/comment-policy.rs");

fn main() {
    check_source_comments();
    for name in ["ZEDONE_PACKAGE_CHANNEL", "ZEDONE_PACKAGE_VERSION"] {
        println!("cargo:rerun-if-env-changed={name}");
        println!(
            "cargo:rustc-env={name}={}",
            std::env::var(name).unwrap_or_default()
        );
    }
    #[cfg(feature = "android-shell")]
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("android") {
        tauri_build::build();
    }
}
