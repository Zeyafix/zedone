import assert from "node:assert/strict";
import { resolve } from "node:path";

const root = resolve(import.meta.dir, "../ui");
const versions = await Bun.file(resolve(root, "../scripts/environment-versions.json")).json();
assert.equal(Bun.version, versions.bun);
const target = Bun.argv[2] || "x86_64";
const release = Bun.argv[3] === "--release";
const acceptance = Bun.argv[3] === "--pairing-acceptance";
const noAndroidTest = Bun.argv[3] === "--no-android-test";
assert.ok(["x86_64", "aarch64"].includes(target) && (Bun.argv.length <= 3 || Bun.argv.length === 4 && (release || acceptance || noAndroidTest)));
for (const name of ["JAVA_HOME", "ANDROID_HOME", "NDK_HOME"]) assert.ok(process.env[name], `${name} required`);
assert.ok((await Bun.file(resolve(process.env.NDK_HOME, "source.properties")).text()).includes(versions.android.ndk));
const env = { ...process.env, RUSTUP_TOOLCHAIN: versions.rust, CARGO_NET_OFFLINE: "true", CARGO_TARGET_DIR: resolve(root, "../target") };
const cli = Bun.spawnSync(["cargo", `+${versions.rust}`, "tauri", "--version"], { cwd: root, env });
assert.equal(cli.exitCode, 0);
assert.equal(cli.stdout.toString().trim(), `tauri-cli ${versions.android.tauri_cli}`);
const java = Bun.spawnSync([resolve(process.env.JAVA_HOME, "bin", process.platform === "win32" ? "java.exe" : "java"), "-version"]);
assert.equal(java.exitCode, 0);
assert.ok(java.stderr.toString().includes(`"${versions.android.jdk}"`));
function run(args, cwd = root) {
  const result = Bun.spawnSync(args, { cwd, env, stdin: "ignore", stdout: "inherit", stderr: "inherit" });
  assert.equal(result.exitCode, 0, args.join(" "));
}
run(["cargo", `+${versions.rust}`, "metadata", "--manifest-path", "src-tauri/Cargo.toml", "--locked", "--offline", "--no-deps", "--format-version", "1"]);
const config = process.env.ZEDONE_ANDROID_TAURI_CONFIG;
assert.ok(!config || release && process.env.ZEDONE_PACKAGE_PLATFORM === "android", "Package config requires an Android release build");
run(["cargo", `+${versions.rust}`, "tauri", "android", "build", ...(release ? [] : ["--debug"]), ...(config ? ["--config", config] : []), "--features", acceptance ? "android-shell,pairing-acceptance" : "android-shell", "--target", target, "--split-per-abi", "--apk", "--ci"]);
const arch = target === "aarch64" ? "arm64" : "x86_64";
const profile = release ? "release" : "debug";
if (!release && !acceptance && !noAndroidTest) {
  const gradleRoot = resolve(root, "src-tauri/gen/android");
  const gradle = resolve(gradleRoot, process.platform === "win32" ? "gradlew.bat" : "gradlew");
  const variant = target === "aarch64" ? "Arm64Debug" : "X86_64Debug";
  run([gradle, `:app:assemble${variant}AndroidTest`, "-x", `:app:rustBuild${variant}`], gradleRoot);
}
const apk = resolve(root, `src-tauri/gen/android/app/build/outputs/apk/${arch}/${profile}/app-${arch}-${profile}${release ? "-unsigned" : ""}.apk`);
const aapt = resolve(process.env.ANDROID_HOME, `build-tools/37.0.0/aapt${process.platform === "win32" ? ".exe" : ""}`);
const manifest = Bun.spawnSync([aapt, "dump", "xmltree", apk, "AndroidManifest.xml"]);
assert.equal(manifest.exitCode, 0);
for (const value of ["app.zedone.local", "MainActivity", "android.intent.category.LAUNCHER", "android.intent.category.DEFAULT"]) {
  assert.ok(manifest.stdout.toString().includes(value), `APK manifest missing ${value}`);
}
assert.match(manifest.stdout.toString(), /android:usesCleartextTraffic[^\n]*0xffffffff/, "Explicit HTTP images must work in debug and release");
console.log("APK manifest identity and launch categories verified.");
