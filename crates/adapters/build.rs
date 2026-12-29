include!("../../scripts/comment-policy.rs");

fn main() {
    check_source_comments();
    for name in [
        "ZEDONE_PACKAGE_VERSION",
        "ZEDONE_PACKAGE_CHANNEL",
        "ZEDONE_PACKAGE_UPDATE_PUBLIC_KEY",
        "ZEDONE_PACKAGE_ANDROID_CERTIFICATE_SHA256",
    ] {
        println!("cargo:rerun-if-env-changed={name}");
        println!(
            "cargo:rustc-env={name}={}",
            std::env::var(name).unwrap_or_default()
        );
    }
}
