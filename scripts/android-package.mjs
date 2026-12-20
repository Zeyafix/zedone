import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

export const androidChannels = JSON.parse(readFileSync(new URL("../packaging/android/channels.json", import.meta.url), "utf8"));

export function androidPackage(channel, version) {
  assert.ok(Object.hasOwn(androidChannels, channel), "Expected nightly or stable channel");
  assert.match(version, /^(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)$/, "Expected major.minor.patch.build");
  const [major, minor, patch, build] = version.split(".").map(Number);
  assert.ok(major <= 209 && minor <= 99 && patch <= 99 && build <= 999, "Android version component out of range");
  const versionCode = major * 10_000_000 + minor * 100_000 + patch * 1000 + build;
  assert.ok(versionCode > 0 && versionCode <= 2_100_000_000, "Android versionCode out of range");
  return { channel, version, versionCode, ...androidChannels[channel] };
}

export function assertAndroidReleaseManifest(manifest) {
  assert.match(manifest, /android:allowBackup[^\n]*0x0/);
  for (const attribute of ["debuggable", "testOnly"]) {
    assert.ok(!manifest.split("\n").some(line => line.includes(`android:${attribute}`) && !/0x0\s*$/.test(line)), `APK manifest enables ${attribute}`);
  }
  assert.ok(!manifest.includes("androidx.core.content.FileProvider"), "Native APK must not register AndroidX FileProvider");
}
