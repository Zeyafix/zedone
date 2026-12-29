import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { copyFileSync, existsSync, mkdirSync, readFileSync, rmSync, statSync } from "node:fs";
import { resolve } from "node:path";
import { parseArgs } from "node:util";
import { androidPackage, assertAndroidReleaseManifest } from "./android-package.mjs";
import { assertCleanNativeApkEntries, assertKotlinSystemApisOnly, assertNoForbiddenCrates } from "./check-native-artifacts.mjs";
import { verifyAndroidNotices } from "./package-notices.mjs";

const root = resolve(import.meta.dir, "..");
const { values, positionals } = parseArgs({
  args: Bun.argv.slice(2),
  options: {
    target: { type: "string", default: "x86_64" },
    release: { type: "boolean", default: false },
    "no-android-test": { type: "boolean", default: false },
    channel: { type: "string" },
    version: { type: "string" },
    signing: { type: "string" },
    output: { type: "string" },
  },
  allowPositionals: false,
});
assert.equal(positionals.length, 0);
assert.ok(["x86_64", "aarch64"].includes(values.target), "Unsupported Android target");
if (values.channel || values.version) {
  assert.ok(values.channel && values.version, "Both --channel and --version are required together");
  assert.ok(values.release, "Channel packages require --release");
}
const identity = values.channel ? androidPackage(values.channel, values.version) : null;
const versions = await Bun.file(resolve(root, "scripts/environment-versions.json")).json();
assert.equal(Bun.version, versions.bun);
for (const key of ["JAVA_HOME", "ANDROID_HOME", "NDK_HOME"]) {
  assert.ok(process.env[key], `${key} required`);
}
assert.ok((await Bun.file(resolve(process.env.NDK_HOME, "source.properties")).text()).includes(versions.android.ndk));

let signingProfile = null;
if (values.signing) {
  assert.ok(values.release && identity && values.output, "--signing requires --release, --channel/--version, and --output");
  for (const key of ["ZEDONE_ANDROID_STORE_PASSWORD", "ZEDONE_ANDROID_KEY_PASSWORD"]) {
    assert.ok(process.env[key], `${key} required`);
  }
  const signing = await Bun.file(resolve(values.signing)).json();
  assert.equal(signing.channel, identity.channel, "Signing identity belongs to another channel");
  assert.deepEqual(Object.keys(signing).sort(), ["alias", "certificate_sha256", "channel", "keystore"]);
  assert.match(signing.certificate_sha256, /^[a-fA-F0-9]{64}$/);
  assert.ok(existsSync(resolve(signing.keystore)), "Keystore not found");
  signingProfile = signing;
}

const isWin = process.platform === "win32";
const exe = name => isWin ? `${name}.exe` : name;
const clangCmd = name => isWin ? `${name}.cmd` : name;
const targetTriple = values.target === "aarch64" ? "aarch64-linux-android" : "x86_64-linux-android";
const abi = values.target === "aarch64" ? "arm64-v8a" : "x86_64";
const ndkBin = resolve(process.env.NDK_HOME, "toolchains/llvm/prebuilt", isWin ? "windows-x86_64" : "linux-x86_64", "bin");
const clang24 = resolve(ndkBin, clangCmd(`${targetTriple}24-clang`));
const llvmAr = resolve(ndkBin, exe("llvm-ar"));
const targetUpper = targetTriple.toUpperCase().replace(/-/g, "_");
const targetUnder = targetTriple.replace(/-/g, "_");
const targetDir = resolve(root, "target");

const env = {
  ...process.env,
  RUSTUP_TOOLCHAIN: versions.rust,
  CARGO_NET_OFFLINE: "true",
  CARGO_TARGET_DIR: targetDir,
  [`CARGO_TARGET_${targetUpper}_LINKER`]: clang24,
  [`CC_${targetUnder}`]: clang24,
  [`AR_${targetUnder}`]: llvmAr,
  ZEDONE_ANDROID_ABI: abi,
  ...(values.release ? { CARGO_PROFILE_RELEASE_STRIP: "symbols", CARGO_PROFILE_RELEASE_LTO: "thin" } : {}),
};
delete env.ZEDONE_ANDROID_STORE_PASSWORD;
delete env.ZEDONE_ANDROID_KEY_PASSWORD;
if (identity) {
  env.ZEDONE_PACKAGE_PLATFORM = "android";
  env.ZEDONE_PACKAGE_CHANNEL = identity.channel;
  env.ZEDONE_PACKAGE_VERSION = identity.version;
  if (signingProfile) {
    env.ZEDONE_PACKAGE_ANDROID_CERTIFICATE_SHA256 = signingProfile.certificate_sha256.toLowerCase();
  } else {
    delete env.ZEDONE_PACKAGE_ANDROID_CERTIFICATE_SHA256;
  }
  if (process.env.ZEDONE_PACKAGE_UPDATE_PUBLIC_KEY) {
    assert.match(process.env.ZEDONE_PACKAGE_UPDATE_PUBLIC_KEY, /^[0-9a-fA-F]{64}$/);
    env.ZEDONE_PACKAGE_UPDATE_PUBLIC_KEY = process.env.ZEDONE_PACKAGE_UPDATE_PUBLIC_KEY.toLowerCase();
  } else {
    delete env.ZEDONE_PACKAGE_UPDATE_PUBLIC_KEY;
  }
} else {
  delete env.ZEDONE_PACKAGE_PLATFORM;
  delete env.ZEDONE_PACKAGE_CHANNEL;
  delete env.ZEDONE_PACKAGE_VERSION;
  delete env.ZEDONE_PACKAGE_ANDROID_CERTIFICATE_SHA256;
  delete env.ZEDONE_PACKAGE_UPDATE_PUBLIC_KEY;
}

function run(args, options = {}) {
  const result = Bun.spawnSync(args, { cwd: root, env, stdin: "ignore", ...options });
  assert.equal(result.exitCode, 0, `${args.join(" ")} failed:\n${result.stderr?.toString() || ""}`);
  return result.stdout?.toString() || "";
}

const java = resolve(process.env.JAVA_HOME, "bin", exe("java"));
const javaCheck = Bun.spawnSync([java, "-version"], { stdin: "ignore" });
assert.equal(javaCheck.exitCode, 0);
assert.ok(javaCheck.stderr.toString().includes(`"${versions.android.jdk}"`));

const tree = run([
  "cargo", `+${versions.rust}`, "tree",
  "--manifest-path", "shell/Cargo.toml",
  "--target", targetTriple,
  "--prefix", "none", "--format", "{p}",
  "--locked", "--offline",
]);
assertNoForbiddenCrates(tree, `Android native ${targetTriple}`);
assertKotlinSystemApisOnly(root);
if (values.release) verifyAndroidNotices([], root);

run([
  "cargo", `+${versions.rust}`, "build",
  "--manifest-path", "shell/Cargo.toml",
  "--lib", "--target", targetTriple,
  ...(values.release ? ["--release"] : []),
  "--locked", "--offline",
], { stdout: "inherit", stderr: "inherit" });

const profile = values.release ? "release" : "debug";
const builtLib = resolve(targetDir, targetTriple, profile, "libzedone_shell.so");
assert.ok(existsSync(builtLib), `Missing built library ${builtLib}`);

const androidRoot = resolve(root, "android");
const jniRoot = resolve(androidRoot, "app/src/main/jniLibs");
rmSync(jniRoot, { recursive: true, force: true });
const abiDir = resolve(jniRoot, abi);
mkdirSync(abiDir, { recursive: true });
copyFileSync(builtLib, resolve(abiDir, "libzedone_shell.so"));

const gradlew = resolve(androidRoot, isWin ? "gradlew.bat" : "gradlew");
const tasks = values.release
  ? [":app:assembleRelease"]
  : [":app:assembleDebug", ...(values["no-android-test"] ? [] : [":app:assembleDebugAndroidTest"])];
run([gradlew, "--no-configuration-cache", ...tasks], { cwd: androidRoot, stdout: "inherit", stderr: "inherit" });

const buildTools = resolve(process.env.ANDROID_HOME, "build-tools/37.0.0");
const aapt = resolve(buildTools, exe("aapt"));
const rawApk = resolve(
  androidRoot,
  values.release ? "app/build/outputs/apk/release/app-release-unsigned.apk" : "app/build/outputs/apk/debug/app-debug.apk",
);
assert.ok(existsSync(rawApk), `Missing built APK ${rawApk}`);

let finalApk = rawApk;
let signatureText = "";
let certSha256 = "";

if (signingProfile) {
  const signing = signingProfile;

  const signerEnv = {
    ...env,
    ZEDONE_ANDROID_STORE_PASSWORD: process.env.ZEDONE_ANDROID_STORE_PASSWORD,
    ZEDONE_ANDROID_KEY_PASSWORD: process.env.ZEDONE_ANDROID_KEY_PASSWORD,
  };
  const keytool = resolve(process.env.JAVA_HOME, "bin", exe("keytool"));
  const certResult = Bun.spawnSync(
    [keytool, "-exportcert", "-keystore", resolve(signing.keystore), "-alias", signing.alias, "-storepass:env", "ZEDONE_ANDROID_STORE_PASSWORD"],
    { env: signerEnv, stdin: "ignore" },
  );
  assert.equal(certResult.exitCode, 0, "Unable to read signing certificate");
  certSha256 = createHash("sha256").update(certResult.stdout).digest("hex");
  assert.equal(certSha256, signing.certificate_sha256.toLowerCase(), "Signing certificate mismatch");

  const output = resolve(values.output);
  assert.ok(!existsSync(output), "Output directory already exists; use a new directory");
  mkdirSync(output, { recursive: true });
  const aligned = resolve(output, "aligned-unsigned.apk");
  finalApk = resolve(output, `ZeDone-${identity.channel}-${identity.version}-android-${values.target}.apk`);
  const zipalign = resolve(buildTools, exe("zipalign"));
  const signer = [java, "-jar", resolve(buildTools, "lib/apksigner.jar")];
  run([zipalign, "-P", "16", "-f", "4", rawApk, aligned]);
  run([
    ...signer, "sign",
    "--ks", resolve(signing.keystore),
    "--ks-key-alias", signing.alias,
    "--ks-pass", "env:ZEDONE_ANDROID_STORE_PASSWORD",
    "--key-pass", "env:ZEDONE_ANDROID_KEY_PASSWORD",
    "--v1-signing-enabled", "false",
    "--v2-signing-enabled", "true",
    "--v3-signing-enabled", "true",
    "--v4-signing-enabled", "false",
    "--out", finalApk,
    aligned,
  ], { env: signerEnv });
  signatureText = run([...signer, "verify", "--verbose", "--print-certs", finalApk]);
  assert.match(signatureText, /^Number of signers: 1\s*$/m);
  const fingerprints = [...signatureText.matchAll(/certificate SHA-256 digest: ([a-f0-9]{64})/g)].map(m => m[1]);
  assert.deepEqual(fingerprints, [certSha256], "APK signer differs");
  assert.match(signatureText, /Verified using v2 scheme[^\n]*true/);
  assert.match(signatureText, /Verified using v3 scheme[^\n]*true/);
  run([zipalign, "-c", "-P", "16", "4", finalApk]);
} else if (values.output) {
  const output = resolve(values.output);
  mkdirSync(output, { recursive: true });
  const name = identity
    ? `ZeDone-native-${identity.channel}-${identity.version}-android-${values.target}-unsigned.apk`
    : `ZeDone-native-${profile}-android-${values.target}.apk`;
  finalApk = resolve(output, name);
  copyFileSync(rawApk, finalApk);
}

const metadata = run([aapt, "dump", "badging", finalApk]);
const manifest = run([aapt, "dump", "xmltree", finalApk, "AndroidManifest.xml"]);
const entries = run([aapt, "list", finalApk]).split(/\r?\n/).filter(Boolean);
const apkHygiene = assertCleanNativeApkEntries(entries, abi);
const expectedAppId = identity ? identity.application_id : "app.zedone.local";
const expectedLabel = identity ? identity.name : "ZeDone";
assert.ok(metadata.includes(`package: name='${expectedAppId}'`), `Expected applicationId ${expectedAppId}`);
assert.ok(metadata.includes(`application-label:'${expectedLabel}'`), `Expected label ${expectedLabel}`);
assert.ok(metadata.includes("sdkVersion:'24'"), "Expected minSdk 24");
assert.ok(metadata.includes("launchable-activity: name='app.zedone.local.MainActivity'"));
assert.ok(metadata.includes(`native-code: '${abi}'`), `Expected ABI ${abi}`);
assert.ok(manifest.includes("android.intent.category.LAUNCHER") && manifest.includes("android.intent.category.DEFAULT"));
assert.match(manifest, /android:usesCleartextTraffic[^\n]*0xffffffff/);
if (identity) {
  assert.ok(metadata.includes(`versionCode='${identity.versionCode}' versionName='${identity.version}'`), "APK version mismatch");
}
if (values.release) {
  assert.ok(!metadata.includes("application-debuggable") && !metadata.includes("application-testOnly"));
  assertAndroidReleaseManifest(manifest);
}

const apkBytes = statSync(finalApk).size;
const summary = {
  apk: finalApk,
  apk_bytes: apkBytes,
  abi,
  target: values.target,
  profile,
  channel: identity?.channel,
  application_id: expectedAppId,
  version: identity?.version ?? "1.0",
  version_code: identity?.versionCode ?? 1,
  sha256: createHash("sha256").update(readFileSync(finalApk)).digest("hex"),
  certificate_sha256: certSha256 || undefined,
  source: run(["git", "rev-parse", "HEAD"]).trim(),
  source_tree: run(["git", "rev-parse", "HEAD^{tree}"]).trim(),
  source_status: run(["git", "status", "--porcelain"]).trim(),
  forbidden_crates: 0,
  forbidden_entries: apkHygiene.forbidden_entries,
  entry_count: apkHygiene.entry_count,
};
if (values.output) {
  const output = resolve(values.output);
  await Bun.write(resolve(output, "receipt.json"), JSON.stringify(summary, null, 2));
  await Bun.write(resolve(output, "metadata.txt"), metadata);
  await Bun.write(resolve(output, "manifest.txt"), manifest);
  if (signatureText) await Bun.write(resolve(output, "signature.txt"), signatureText);
}
console.log(JSON.stringify(summary, null, 2));
