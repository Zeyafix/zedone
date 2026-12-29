import { test, expect } from "bun:test";
import { androidPackage, assertAndroidReleaseManifest } from "../scripts/android-package.mjs";
import { mkdtempSync, writeFileSync, existsSync, rmSync, readFileSync, statSync } from "node:fs";
import { tmpdir } from "node:os";
import { resolve } from "node:path";

test("standalone native Android project omits Tauri, WebView and Maven UI dependencies", () => {
  const root = resolve(import.meta.dir, "..");
  expect(existsSync(resolve(root, "ui"))).toBe(false);
  expect(existsSync(resolve(root, "shell/tauri.conf.json"))).toBe(false);
  expect(existsSync(resolve(root, "shell/gen/android"))).toBe(false);
  const gradle = readFileSync(resolve(root, "android/app/build.gradle.kts"), "utf8");
  expect(gradle).toMatch(/dependencies\s*\{\s*\}/);
  const manifest = readFileSync(resolve(root, "android/app/src/main/AndroidManifest.xml"), "utf8");
  expect(manifest).not.toContain("androidx.");
  expect(manifest).not.toContain("FileProvider");
});

test("Android Gradle wrapper needs no source rewrite before packaging", () => {
  const root = resolve(import.meta.dir, "..");
  const wrapper = "android/gradlew";
  const tracked = Bun.spawnSync(["git", "ls-files", "--stage", "--", wrapper], { cwd: root });
  expect(tracked.exitCode).toBe(0);
  expect(tracked.stdout.toString()).toMatch(new RegExp(`^100755 [a-f0-9]{40} 0\\t${wrapper.replaceAll("/", "\\/")}\\s*$`));
  const attributes = Bun.spawnSync(["git", "check-attr", "eol", "--", wrapper], { cwd: root });
  expect(attributes.exitCode).toBe(0);
  expect(attributes.stdout.toString().trim()).toBe(`${wrapper}: eol: lf`);
  expect(readFileSync(resolve(root, wrapper), "utf8")).not.toContain("\r");
  if (process.platform !== "win32") expect(statSync(resolve(root, wrapper)).mode & 0o111).not.toBe(0);
});

test("channels cannot reuse development or each other's installation", () => {
  const stable = androidPackage("stable", "0.1.0.1");
  const nightly = androidPackage("nightly", "0.1.0.1");
  expect(new Set([stable.application_id, nightly.application_id, "app.zedone.local"]).size).toBe(3);
  expect(stable.name).not.toBe(nightly.name);
});

test("invalid signing profiles fail before creating output or invoking tools", () => {
  const directory = mkdtempSync(resolve(tmpdir(), "zedone-apk-negative-"));
  try {
    const signing = resolve(directory, "signing.json");
    const output = resolve(directory, "output");
    const keystore = resolve(directory, "fixture.jks");
    writeFileSync(keystore, "synthetic invalid keystore");
    const secret = "synthetic-secret-must-not-appear-in-output";
    const base = { channel: "nightly", keystore, alias: "fixture", certificate_sha256: "a".repeat(64) };
    for (const profile of [{ ...base, channel: "stable" }, { ...base, certificate_sha256: "invalid" }, { ...base, password: secret }, { ...base, alias: "bad alias" }]) {
      writeFileSync(signing, JSON.stringify(profile));
      const result = Bun.spawnSync([process.execPath, resolve(import.meta.dir, "../scripts/build-android-package.mjs"), "--channel", "nightly", "--version", "0.1.0.1", "--target", "x86_64", "--signing", signing, "--output", output], {
        env: { ...process.env, JAVA_HOME: directory, ANDROID_HOME: directory, NDK_HOME: directory, ZEDONE_ANDROID_STORE_PASSWORD: secret, ZEDONE_ANDROID_KEY_PASSWORD: secret },
      });
      expect(result.exitCode).not.toBe(0);
      expect(existsSync(output)).toBe(false);
      expect(result.stderr.toString() + result.stdout.toString()).not.toContain(secret);
    }
  } finally {
    rmSync(directory, { recursive: true });
  }
});

test("every version component preserves upgrade ordering", () => {
  const versions = ["0.0.0.1", "0.0.0.999", "0.0.1.0", "0.0.99.999", "0.1.0.0", "0.99.99.999", "1.0.0.0", "209.99.99.999"];
  let previous = 0;
  for (const version of versions) {
    const value = androidPackage("nightly", version);
    expect(value.versionCode).toBeGreaterThan(previous);
    expect(value.versionCode).toBeLessThanOrEqual(2_100_000_000);
    previous = value.versionCode;
  }
});

test("ambiguous versions and unknown identities fail before build", () => {
  for (const version of ["0.0.0.0", "1.2.3", "1.2.3.4.5", "01.0.0.1", "0.100.0.1", "0.0.100.1", "0.0.0.1000", "210.0.0.1", "-1.0.0.1", "1.0.0.1\n", "1.0.0.1-beta"]) {
    expect(() => androidPackage("nightly", version)).toThrow();
  }
  for (const channel of ["dev", "__proto__", "constructor", "", "stable "]) expect(() => androidPackage(channel, "0.1.0.1")).toThrow();
});

test("release manifest rejects debug, test-only, cloud-backup and AndroidX FileProvider flags", () => {
  const backupOff = "A: android:allowBackup(0x01010280)=(type 0x12)0x0\n";
  expect(() => assertAndroidReleaseManifest(backupOff)).not.toThrow();
  for (const attribute of ["debuggable", "testOnly"]) {
    expect(() => assertAndroidReleaseManifest(backupOff + `A: android:${attribute}=(type 0x12)0x0\n`)).not.toThrow();
    expect(() => assertAndroidReleaseManifest(backupOff + `A: android:${attribute}=(type 0x12)0xffffffff\n`)).toThrow();
  }
  expect(() => assertAndroidReleaseManifest("A: android:allowBackup=(type 0x12)0xffffffff\n")).toThrow();
  expect(() => assertAndroidReleaseManifest(backupOff + "androidx.core.content.FileProvider\n")).toThrow();
});
