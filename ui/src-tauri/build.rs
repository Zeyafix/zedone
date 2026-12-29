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
}
