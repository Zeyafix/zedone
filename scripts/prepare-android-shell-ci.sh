#!/usr/bin/env bash
set -euo pipefail

[[ ${CI:-} == true ]] || { echo 'This preparation is CI-only.' >&2; exit 1; }
(( $# == 1 )) || { echo 'Expected one Android shell suite.' >&2; exit 1; }
case $1 in
    shell|pairing-standard|pairing-tags|pairing-positions-agent) ;;
    *) echo 'Unknown Android shell suite.' >&2; exit 1 ;;
esac
root=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)
cd "$root"
chmod +x ui/src-tauri/gen/android/gradlew
rust=$(jq -r .rust scripts/environment-versions.json)
if [[ $1 == shell ]]; then
    bun scripts/build-ui-android.mjs x86_64
    CARGO_TARGET_DIR="$PWD/target" cargo "+$rust" build --manifest-path ui/src-tauri/Cargo.toml --example shell-fixture --locked --offline
else
    bun scripts/build-ui-android.mjs x86_64 --no-android-test
    mkdir -p temp
    cp ui/src-tauri/gen/android/app/build/outputs/apk/x86_64/debug/app-x86_64-debug.apk temp/pairing-production-x86_64-debug.apk
    bun scripts/build-ui-android.mjs x86_64 --pairing-acceptance
    CARGO_TARGET_DIR="$PWD/target" cargo "+$rust" test -p zedone-adapters --lib --no-run --locked --offline
    CARGO_TARGET_DIR="$PWD/target" cargo "+$rust" build -p zedone-adapters --bin zedone --locked --offline
fi
