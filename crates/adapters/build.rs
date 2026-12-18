fn main() {
    for name in ["ZEDONE_PACKAGE_VERSION", "ZEDONE_PACKAGE_CHANNEL"] {
        println!("cargo:rerun-if-env-changed={name}");
        println!(
            "cargo:rustc-env={name}={}",
            std::env::var(name).unwrap_or_default()
        );
    }
}
