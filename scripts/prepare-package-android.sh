#!/usr/bin/env bash
set -euo pipefail
versions=scripts/environment-versions.json
sdk="${RUNNER_TEMP:?}/zedone-package-sdk"
tools="$sdk/cmdline-tools/$(jq -er .android.command_line_tools "$versions")"
mkdir -p "$sdk/cmdline-tools"
curl --fail --location --retry 3 "https://dl.google.com/android/repository/$(jq -er .android.linux_archive "$versions")" -o "$RUNNER_TEMP/package-sdk.zip"
echo "$(jq -er .android.linux_sha256 "$versions")  $RUNNER_TEMP/package-sdk.zip" | sha256sum --check
unzip -q "$RUNNER_TEMP/package-sdk.zip" -d "$RUNNER_TEMP/package-sdk-tools"
mv "$RUNNER_TEMP/package-sdk-tools/cmdline-tools" "$tools"
cli=$(jq -er .android.cli "$versions")
curl --fail --location --retry 3 "https://dl.google.com/android/cli/$cli/linux_x86_64/android-cli" -o "$RUNNER_TEMP/package-android-cli"
echo "$(jq -er .android.linux_cli_sha256 "$versions")  $RUNNER_TEMP/package-android-cli" | sha256sum --check
chmod +x "$RUNNER_TEMP/package-android-cli"
mv "$RUNNER_TEMP/package-android-cli" "$tools/bin/android"
"$tools/bin/android" --no-metrics --version
test "$("$tools/bin/android" --no-metrics --version)" = "$cli"
printf 'y\n%.0s' {1..200} > "$RUNNER_TEMP/package-license-answers"
while IFS= read -r package; do
    "$tools/bin/android" --no-metrics "--sdk=$sdk" sdk install "$package" < "$RUNNER_TEMP/package-license-answers"
done < <(jq -er '.android.packages[] | select(startswith("platforms/") or startswith("build-tools/") or startswith("ndk/"))' "$versions")
curl --fail --location --retry 3 "https://dl.google.com/android/repository/$(jq -er .android.linux_platform_tools_archive "$versions")" -o "$RUNNER_TEMP/package-platform-tools.zip"
echo "$(jq -er .android.linux_platform_tools_sha256 "$versions")  $RUNNER_TEMP/package-platform-tools.zip" | sha256sum --check
unzip -q "$RUNNER_TEMP/package-platform-tools.zip" -d "$sdk"
{
    echo "ANDROID_HOME=$sdk"
    echo "ANDROID_SDK_ROOT=$sdk"
    echo "NDK_HOME=$sdk/ndk/$(jq -er .android.ndk "$versions")"
} >> "$GITHUB_ENV"
