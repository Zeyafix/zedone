import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { mkdtemp, mkdir, writeFile, readFile, rm, chmod } from "node:fs/promises";
import { tmpdir } from "node:os";
import { resolve, dirname, basename } from "node:path";
import { runInNewContext } from "node:vm";

const root = resolve(import.meta.dir, "..");

export async function checkCiToolCaches() {
const host = Bun.YAML.parse(await Bun.file(resolve(root, ".github/actions/prepare-host-check/action.yml")).text()).runs.steps;
const android = Bun.YAML.parse(await Bun.file(resolve(root, ".github/workflows/android-environment.yml")).text()).jobs["android-checks"];
const sdkRestore = android.steps.find(s => s.id === "sdk-cache");
const sdkInstall = android.steps.find(s => s.name === "Install pinned Android build SDK");
const emulatorRestore = android.steps.find(s => s.id === "emulator-cache");
const emulatorInstall = android.steps.find(s => s.name === "Install pinned Android emulator layer");
const sdkVerify = android.steps.find(s => s.name === "Verify SDK identity and install pinned Rust targets");
const sdkSave = android.steps.find(s => s.name === "Save verified Android build SDK");
const emulatorSave = android.steps.find(s => s.name === "Save verified Android emulator layer");
const rustCache = android.steps.find(s => s.name === "Restore Rust dependencies and Android build cache");
assert.equal(rustCache.uses, "Swatinem/rust-cache@d1527c8f67ef9af357290475d4af4b0fab8f12e0");
assert.equal(rustCache.env.RUSTUP_TOOLCHAIN, "${{ steps.versions.outputs.rust }}");
assert.equal(rustCache.with["prefix-key"], "zedone-rust-v2");
assert.equal(rustCache.with["shared-key"], "${{ steps.versions.outputs.rust-cache-key }}");
assert.equal(rustCache.with.workspaces, "${{ steps.versions.outputs.rust-workspaces }}");
assert.equal(rustCache.with["cache-bin"], false);
for (const input of ["cache-on-failure", "cache-all-crates", "cache-workspace-crates", "add-rust-environment-hash-key"]) assert.equal(rustCache.with[input], undefined);
const androidWriters = ["product-native", "product-arm64", "native-android", "native-arm64"];
const androidNamespace = suite => suite === "product-native" ? "android-product-native"
  : suite === "product-arm64" ? "android-product-arm64"
  : suite === "native-arm64" ? "android-native-arm64"
  : "android-native-x86_64";
for (const ref of ["refs/heads/main", "refs/heads/nightly", "refs/heads/feature", "refs/pull/109/merge"]) {
  const integration = ["refs/heads/main", "refs/heads/nightly"].includes(ref);
  const writersByNamespace = new Map();
  for (const suite of android.strategy.matrix.suite) {
    const context = { matrix: { suite }, github: { ref } };
    const writer = runInNewContext(rustCache.with["save-if"].replace(/^\$\{\{\s*|\s*\}\}$/g, ""), context);
    assert.equal(writer, integration && androidWriters.includes(suite));
    const ns = androidNamespace(suite);
    writersByNamespace.set(ns, (writersByNamespace.get(ns) || 0) + Number(writer));
  }
  for (const [ns, count] of writersByNamespace) {
    assert.equal(count, integration ? 1 : 0, `Namespace ${ns} must have a single writer on integration branches`);
  }
}
const splitPaths = raw => String(raw || "").split(/\r?\n/).map(line => line.trim()).filter(Boolean);
const buildSdkPaths = splitPaths(sdkRestore.with.path);
const emulatorSdkPaths = splitPaths(emulatorRestore.with.path);
assert.ok(buildSdkPaths.length >= 5, "Build SDK cache must list build subdirectories explicitly");
assert.ok(emulatorSdkPaths.length >= 3, "Emulator SDK cache must list emulator subdirectories explicitly");
assert.deepEqual(buildSdkPaths.filter(path => emulatorSdkPaths.includes(path)), [], "Build SDK and emulator cache layers must be disjoint");
assert.equal(sdkSave.with.path, sdkRestore.with.path);
assert.equal(sdkSave.with.key, "${{ steps.sdk-cache.outputs.cache-primary-key }}");
assert.equal(sdkRestore.with["restore-keys"], undefined);
assert.equal(emulatorSave.with.path, emulatorRestore.with.path);
assert.equal(emulatorSave.with.key, "${{ steps.emulator-cache.outputs.cache-primary-key }}");
assert.equal(emulatorRestore.with["restore-keys"], undefined);
for (const pin of [".android.linux_sha256", ".android.linux_cli_sha256", ".android.linux_platform_tools_archive", ".android.linux_platform_tools_sha256", ".android.build_packages[]"]) assert.ok(sdkInstall.run.includes(pin));
assert.ok(sdkInstall.run.includes("if [[ $package == platform-tools@* ]]; then continue; fi"));
for (const pin of [".android.linux_emulator_archive", ".android.linux_emulator_sha256", ".android.emulator_packages[]"]) assert.ok(emulatorInstall.run.includes(pin));
for (const part of ["runner.os", "runner.arch", "scripts/environment-versions.json", ".github/workflows/android-environment.yml", "scripts/check-android-sdk.sh"]) {
  assert.ok(sdkRestore.with.key.includes(part));
  assert.ok(emulatorRestore.with.key.includes(part));
}
assert.equal(sdkVerify.if, undefined, "SDK validation and Rust installation run on both cold and hit paths");
assert.ok(android.steps.indexOf(sdkVerify) > android.steps.indexOf(emulatorInstall));
assert.ok(android.steps.indexOf(sdkSave) > android.steps.findIndex(s => s.name === "Check rejection and cleanup on compiler failure"));
assert.ok(android.steps.indexOf(emulatorSave) > android.steps.findIndex(s => s.name === "Check rejection and cleanup on compiler failure"));
assert.equal(host.find(s => s.id === "browser-cache"), undefined, "Playwright browser cache must be retired");
assert.equal(host.find(s => s.uses?.startsWith("actions/setup-node@")), undefined, "Node setup must be retired");

const versionsConfig = await Bun.file(resolve(root, "scripts/environment-versions.json")).json();
assert.ok(!versionsConfig.android.build_packages.some(pkg => pkg.includes("android-36") || pkg.includes("36.0.0")), "Unused API 36 build packages must stay removed");
assert.ok(!versionsConfig.android.emulator_packages.some(pkg => pkg.includes("android-36") || pkg.includes("36.0.0")), "Unused API 36 packages must stay removed");

const condition = (source, context) => runInNewContext(source
  .replaceAll("steps.sdk-cache.outputs.cache-hit", "sdkHit")
  .replaceAll("steps.sdk-cache.outputs.cache-primary-key", "sdkKey")
  .replaceAll("steps.emulator-cache.outputs.cache-hit", "emuHit")
  .replaceAll("steps.emulator-cache.outputs.cache-primary-key", "emuKey"), context);
for (const sdkHit of ["", "false", "true"]) for (const emuHit of ["", "false", "true"]) for (const key of ["", "exact-key"]) for (const passed of [false, true]) {
  for (const suite of android.strategy.matrix.suite) {
    const needsEmulator = ["product-native", "native-android"].includes(suite);
    const context = { sdkHit, emuHit, sdkKey: key, emuKey: key, matrix: { suite }, success: () => passed };
    assert.equal(condition(sdkInstall.if, context), sdkHit !== "true");
    assert.equal(condition(emulatorRestore.if, context), needsEmulator);
    assert.equal(condition(emulatorInstall.if, context), needsEmulator && emuHit !== "true");
    assert.equal(condition(sdkSave.if, context), passed && suite === "product-native" && sdkHit !== "true" && key !== "");
    assert.equal(condition(emulatorSave.if, context), passed && suite === "product-native" && emuHit !== "true" && key !== "");
  }
}
const fetch = host.find(s => s.name === "Fetch locked Rust dependencies");
assert.ok(fetch.run.includes('rustc "+$env:RUST_VERSION" -vV'));
assert.ok(fetch.run.includes("fetch --locked --target $hostTarget --manifest-path $manifest"));
const bash = process.platform === "win32" ? resolve(process.env.ProgramFiles || "C:/Program Files", "Git/bin/bash.exe") : "bash";
const posix = value => value.replaceAll("\\", "/").replace(/^([A-Za-z]):/, (_, drive) => `/${drive.toLowerCase()}`);
const jqScript = 'const q=Bun.argv.at(-2);const data=await Bun.file(Bun.argv.at(-1)).json();if(q===".android.build_packages[]")for(const p of data.android.build_packages)console.log(p);else if(q===".android.build_packages[], .android.emulator_packages[]")for(const p of [...data.android.build_packages,...data.android.emulator_packages])console.log(p);else console.log(q.slice(1).split(".").reduce((v,k)=>v[k],data));\n';
const temporary = await mkdtemp(resolve(tmpdir(), "zedone-ci-tool-cache-"));
try {
  const archiveStart = sdkInstall.run.indexOf("platform_tools_archive=");
  const archiveEnd = sdkInstall.run.indexOf("printf 'y", archiveStart);
  assert.ok(archiveStart > 0 && archiveEnd > archiveStart);
  const archiveInstall = sdkInstall.run.slice(archiveStart, archiveEnd);
  for (const mode of ["valid", "download-failure", "corrupt-archive", "wrong-revision", "missing-properties"]) {
    const directory = resolve(temporary, `platform-tools-${mode}`), bin = resolve(directory, "bin");
    const sdk = resolve(directory, "sdk"), runner = resolve(directory, "runner");
    await mkdir(bin, { recursive: true }); await mkdir(sdk); await mkdir(runner);
    const archive = resolve(directory, "platform-tools.zip");
    const python = process.platform === "win32" ? "python" : "python3";
    const zip = Bun.spawnSync([python, "-c", 'import sys,zipfile\nwith zipfile.ZipFile(sys.argv[1],"w") as z:\n z.writestr("platform-tools/adb","fixture")\n if sys.argv[2]!="missing-properties": z.writestr("platform-tools/source.properties","Pkg.Revision="+("0.0.0" if sys.argv[2]=="wrong-revision" else "37.0.3")+"\\n")', archive, mode], { stdout: "pipe", stderr: "pipe", timeout: 30000 });
    assert.equal(zip.exitCode, 0, zip.stderr.toString());
    const bytes = await readFile(archive);
    const versions = resolve(directory, "versions.json");
    await writeFile(versions, JSON.stringify({ android: { linux_platform_tools_archive: "pinned-platform-tools.zip", linux_platform_tools_sha256: mode === "corrupt-archive" ? "0".repeat(64) : createHash("sha256").update(bytes).digest("hex"), build_packages: ["platform-tools@37.0.3"], emulator_packages: [] } }));
    await writeFile(resolve(directory, "jq.mjs"), jqScript);
    await writeFile(resolve(bin, "jq"), '#!/usr/bin/env bash\nexec "$TEST_BUN" "$FAKE_JQ" "$@"\n'); await chmod(resolve(bin, "jq"), 0o755);
    await writeFile(resolve(bin, "curl"), '#!/usr/bin/env bash\nset -euo pipefail\n[[ $# == 7 && $1 == --fail && $2 == --location && $3 == --retry && $4 == 3 && $5 == https://dl.google.com/android/repository/pinned-platform-tools.zip && $6 == -o ]]\nif [[ $DOWNLOAD_STATUS != 0 ]]; then exit "$DOWNLOAD_STATUS"; fi\ncp "$FIXTURE_ARCHIVE" "$7"\n'); await chmod(resolve(bin, "curl"), 0o755);
    if (process.platform === "win32") {
      const unzip = resolve(bin, "unzip");
      await writeFile(unzip, '#!/usr/bin/env bash\nset -euo pipefail\n[[ $# == 4 && $1 == -q && $2 == "$RUNNER_TEMP/android-platform-tools.zip" && $3 == -d && $4 == "$sdk" ]]\nexec python -m zipfile -e "$2" "$4"\n');
      await chmod(unzip, 0o755);
    }
    const script = resolve(directory, "install.sh"); await writeFile(script, "set -euo pipefail\n" + archiveInstall);
    const result = Bun.spawnSync([bash, "-c", 'export PATH="$1:$2:/usr/bin:$PATH"; exec /usr/bin/bash "$3"', "_", posix(bin), posix(resolve(root, "temp/ci-tools")), posix(script)], {
      cwd: directory, env: { ...process.env, versions: posix(versions), sdk: posix(sdk), RUNNER_TEMP: posix(runner), TEST_BUN: posix(process.execPath), FAKE_JQ: posix(resolve(directory, "jq.mjs")), FIXTURE_ARCHIVE: posix(archive), DOWNLOAD_STATUS: mode === "download-failure" ? "23" : "0" }, stdin: "ignore", stdout: "pipe", stderr: "pipe", timeout: 30000,
    });
    assert.ok(!result.signalCode, `${mode}: platform-tools installation interrupted`);
    assert.equal(result.exitCode === 0, mode === "valid", `${mode}: ${result.stderr}`);
    if (mode === "download-failure") assert.equal(result.exitCode, 23);
    if (mode === "corrupt-archive") assert.equal(await Bun.file(resolve(sdk, "platform-tools/adb")).exists(), false, "Checksum failure must prevent extraction");
    if (["valid", "wrong-revision", "missing-properties"].includes(mode)) {
      assert.equal(await Bun.file(resolve(sdk, "platform-tools/adb")).text(), "fixture", `${mode}: archive must be extracted before checking the revision`);
    }
    if (mode === "valid") assert.equal(await Bun.file(resolve(sdk, "platform-tools/source.properties")).text(), "Pkg.Revision=37.0.3\n");
  }
  const sdkSource = await Bun.file(resolve(root, "scripts/check-android-sdk.sh")).text();
  for (const [mode, suite, expectedTargets] of [
    ["valid", "product-native", ["aarch64-linux-android", "x86_64-linux-android"]],
    ["valid", "product-arm64", ["aarch64-linux-android"]],
    ["valid", "native-arm64", ["aarch64-linux-android"]],
    ["valid", "native-android", ["x86_64-linux-android"]],
    ["build-only-without-emulator", "product-arm64", ["aarch64-linux-android"]],
    ["build-only-without-emulator", "native-arm64", ["aarch64-linux-android"]],
    ["needs-initialization", "product-native", ["aarch64-linux-android", "x86_64-linux-android"]],
    ["corrupt-cli", "product-native", []],
    ["wrong-cli-version", "product-native", []],
    ["missing-package", "product-native", []],
    ["missing-build-package", "product-arm64", []],
    ["wrong-package-version", "product-native", []],
    ["rustup-failure", "product-native", ["aarch64-linux-android", "x86_64-linux-android"]],
  ]) {
    const directory = resolve(temporary, `${mode}-${suite}`), bin = resolve(directory, "bin");
    const sdk = resolve(directory, "runner/zedone-android-sdk");
    await mkdir(bin, { recursive: true }); await mkdir(resolve(directory, "scripts"), { recursive: true });
    await mkdir(resolve(sdk, "cmdline-tools/24.0/bin"), { recursive: true });
    const cli = '#!/usr/bin/env bash\n' + (mode === "needs-initialization" ? 'if [[ ! -f "$CLI_INIT" ]]; then touch "$CLI_INIT"; echo "Unpacking embedded installation"; exit 0; fi\n' : "")
      + "echo " + (mode === "wrong-cli-version" ? "0.0.0" : "1.2.3") + "\n";
    const cliPath = resolve(sdk, "cmdline-tools/24.0/bin/android");
    await writeFile(cliPath, cli + (mode === "corrupt-cli" ? "\n" : "")); await chmod(cliPath, 0o755);
    const buildPackages = ["platform-tools@37.0.3", "ndk/30.0.0@30.0.0"];
    const emulatorPackages = ["emulator@37.3.10"];
    for (const entry of [...buildPackages, ...emulatorPackages]) {
      const [name, revision] = entry.split("@");
      if (mode === "build-only-without-emulator" && name === "emulator") continue;
      if (mode === "missing-package" && name === "emulator") continue;
      if (mode === "missing-build-package" && name === "ndk/30.0.0") continue;
      await mkdir(resolve(sdk, name), { recursive: true });
      await writeFile(resolve(sdk, name, "source.properties"), `Pkg.Revision = ${mode === "wrong-package-version" && name === "emulator" ? "0.0.0" : revision}\n`);
    }
    await writeFile(resolve(directory, "scripts/environment-versions.json"), JSON.stringify({ rust: "1.101.0", android: { command_line_tools: "24.0", cli: "1.2.3", ndk: "30.0.0", build_packages: buildPackages, emulator_packages: emulatorPackages, linux_cli_sha256: createHash("sha256").update(cli).digest("hex") } }));
    await writeFile(resolve(directory, "scripts/check-android-sdk.sh"), sdkSource);
    await writeFile(resolve(directory, "verify.sh"), sdkVerify.run);
    await writeFile(resolve(directory, "jq.mjs"), jqScript);
    await writeFile(resolve(bin, "jq"), '#!/usr/bin/env bash\nexec "$TEST_BUN" "$FAKE_JQ" "$@"\n'); await chmod(resolve(bin, "jq"), 0o755);
    await writeFile(resolve(bin, "rustup"), '#!/usr/bin/env bash\nprintf "%s\\n" "$*" >> "$RUSTUP_RECORD"\nexit "${RUSTUP_STATUS:-0}"\n'); await chmod(resolve(bin, "rustup"), 0o755);
    await writeFile(resolve(bin, "shellcheck"), "#!/usr/bin/env bash\nexit 0\n"); await chmod(resolve(bin, "shellcheck"), 0o755);
    const output = resolve(directory, "github-env"), record = resolve(directory, "rustup-calls");
    const result = Bun.spawnSync([bash, "-c", 'export PATH="$1:$2:/usr/bin:$PATH"; exec /usr/bin/bash -e -o pipefail "$3"', "_", posix(bin), posix(resolve(root, "temp/ci-tools")), posix(resolve(directory, "verify.sh"))], {
      cwd: directory, env: { ...process.env, SUITE: suite, CLI_INIT: posix(resolve(directory, "initialized")), TEST_BUN: posix(process.execPath), FAKE_JQ: posix(resolve(directory, "jq.mjs")), GITHUB_WORKSPACE: posix(directory), RUNNER_TEMP: posix(resolve(directory, "runner")), GITHUB_ENV: posix(output), RUSTUP_RECORD: posix(record), RUSTUP_STATUS: mode === "rustup-failure" ? "23" : "0" },
      stdin: "ignore", stdout: "pipe", stderr: "pipe", timeout: 30000,
    });
    assert.ok(!result.signalCode, `${mode}/${suite}: SDK fixture interrupted`);
    const shouldPass = ["valid", "needs-initialization", "build-only-without-emulator"].includes(mode);
    assert.equal(result.exitCode, shouldPass ? 0 : mode === "rustup-failure" ? 23 : 1, `${mode}/${suite}: ${result.stderr}`);
    if (shouldPass || mode === "rustup-failure") {
      const call = await readFile(record, "utf8");
      for (const target of expectedTargets) assert.ok(call.includes(`--target ${target}`), `${suite} missing ${target}`);
      assert.equal([...call.matchAll(/--target /g)].length, expectedTargets.length, `${suite} unexpected extra targets`);
      const env = await readFile(output, "utf8"); assert.ok(env.includes(`ANDROID_HOME=${posix(sdk)}`)); assert.ok(env.includes(`NDK_HOME=${posix(sdk)}/ndk/30.0.0`));
    } else assert.equal(await Bun.file(record).exists(), false, "Bad SDK must fail before Rust installation/build");
  }
} finally {
  assert.equal(dirname(temporary), resolve(tmpdir())); assert.ok(basename(temporary).startsWith("zedone-ci-tool-cache-"));
  await rm(temporary, { recursive: true });
}
console.log("CI tool caches: two-layer build/emulator SDK caches, pinned platform-tools archive/hash/revision failures, exact keys/single owners, 64-bit per-suite targets, cold/hit validation, CLI hash/version, package missing/mismatch and Rust failure propagation passed.");
}

if (import.meta.main) {
  await checkCiToolCaches();
}
