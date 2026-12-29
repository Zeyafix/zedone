import assert from "node:assert/strict";
import { existsSync, readdirSync, readFileSync } from "node:fs";
import { join, relative, resolve } from "node:path";
import { pathToFileURL } from "node:url";
import { parseArgs } from "node:util";

const defaultRoot = resolve(import.meta.dir, "..");
const versions = JSON.parse(readFileSync(resolve(defaultRoot, "scripts/environment-versions.json"), "utf8"));

export const forbiddenNativeCrates = Object.freeze([
  "tauri",
  "tauri-runtime",
  "tauri-runtime-wry",
  "tauri-plugin-opener",
  "tauri-plugin-barcode-scanner",
  "wry",
  "tao",
  "winit",
  "webkit",
  "webview2-com",
  "egui",
  "eframe",
  "epaint",
  "slint",
  "iced",
  "iced_wgpu",
  "gpui",
  "floem",
  "druid",
  "fltk",
  "gtk",
  "gtk4",
  "dioxus",
  "skia-safe",
  "jni",
]);

export function assertNoForbiddenCrates(treeOutput, label = "native target") {
  const forbiddenSet = new Set(forbiddenNativeCrates);
  const found = [];
  for (const raw of String(treeOutput || "").split(/\r?\n/)) {
    const token = raw.trim().split(/\s+/)[0];
    if (!token) continue;
    if (forbiddenSet.has(token) || /^(tauri|wry|tao|webkit|webview2|egui|iced|slint|gpui|flutter)-/.test(token)) {
      found.push(token);
    }
  }
  const unique = [...new Set(found)].sort();
  assert.deepEqual(unique, [], `Forbidden GUI/WebView crates in ${label}: ${unique.join(", ")}`);
  return unique;
}

export function assertKotlinSystemApisOnly(root = defaultRoot) {
  const javaRoot = resolve(root, "android/app/src/main/java");
  assert.ok(existsSync(javaRoot), "Missing android/app/src/main/java");
  const files = [];
  function walk(dir) {
    for (const entry of readdirSync(dir, { withFileTypes: true }).sort((a, b) => a.name.localeCompare(b.name, "en"))) {
      const full = join(dir, entry.name);
      if (entry.isDirectory()) walk(full);
      else if (entry.isFile() && entry.name.endsWith(".kt")) files.push(full);
    }
  }
  walk(javaRoot);
  assert.ok(files.length > 0, "Expected Kotlin sources in android/app/src/main/java");
  const forbiddenImports = [
    /^\s*import\s+androidx\./m,
    /^\s*import\s+android\.webkit\./m,
    /^\s*import\s+com\.google\./m,
    /^\s*import\s+app\.tauri\./m,
    /^\s*import\s+org\.jetbrains\.compose\./m,
  ];
  for (const file of files) {
    const text = readFileSync(file, "utf8");
    const rel = relative(root, file).replaceAll("\\", "/");
    for (const pattern of forbiddenImports) {
      assert.ok(!pattern.test(text), `Kotlin source ${rel} imports non-system UI/WebView API matching ${pattern}`);
    }
  }
  return files.map(file => relative(root, file).replaceAll("\\", "/"));
}

export function parseDumpbinDependents(stdout) {
  const imports = [];
  for (const line of String(stdout || "").split(/\r?\n/)) {
    const match = /^\s+([a-zA-Z0-9_.-]+\.dll)\s*$/i.exec(line);
    if (match) imports.push(match[1].toLowerCase());
  }
  return [...new Set(imports)].sort();
}

export function assertAllowedWindowsDlls(imports, allowedList) {
  assert.ok(Array.isArray(imports) && imports.length > 0, "Expected non-empty Windows DLL import list");
  const allowed = new Set(allowedList.map(name => name.toLowerCase()));
  const unexpected = imports.filter(dll => !allowed.has(dll.toLowerCase()));
  assert.deepEqual(unexpected, [], `Unexpected Windows runtime DLL imports: ${unexpected.join(", ")}`);
  return imports;
}

export function assertCleanNativeApkEntries(entries, expectedAbi) {
  assert.ok(Array.isArray(entries) && entries.length > 0, "Expected non-empty APK archive entries");
  assert.ok(["x86_64", "arm64-v8a"].includes(expectedAbi), `Unsupported APK ABI: ${expectedAbi}`);
  const normalized = entries.map(entry => String(entry).trim().replaceAll("\\", "/")).filter(Boolean);
  assert.ok(normalized.includes("AndroidManifest.xml"), "APK missing AndroidManifest.xml");
  assert.ok(normalized.includes(`lib/${expectedAbi}/libzedone_shell.so`), `APK missing lib/${expectedAbi}/libzedone_shell.so`);
  const forbiddenPatterns = [
    /^assets\/(index\.html|app\.js|index\.css)$/i,
    /^assets\/.*\.vue$/i,
    /(^|\/)(lib)?bun(\.so|\.exe)?$/i,
    /(^|\/)lib.*webview.*\.so$/i,
    /(^|\/)lib.*tauri.*\.so$/i,
    /androidx[./]/i,
    /com[./]google[./]mlkit/i,
    /app[./]tauri[./]/i,
  ];
  const bad = normalized.filter(entry => forbiddenPatterns.some(pattern => pattern.test(entry)));
  assert.deepEqual(bad, [], `Forbidden web/Tauri/Bun runtime entries in native APK: ${bad.join(", ")}`);
  return { abi: expectedAbi, entry_count: normalized.length, forbidden_entries: 0 };
}

export function inspectCargoTree({ manifestPath, target = null, root = defaultRoot } = {}) {
  const args = [
    "cargo",
    `+${versions.rust}`,
    "tree",
    "--manifest-path",
    manifestPath,
    ...(target ? ["--target", target] : []),
    "--prefix",
    "none",
    "--format",
    "{p}",
    "--locked",
    "--offline",
  ];
  const result = Bun.spawnSync(args, { cwd: root, env: { ...process.env, CARGO_TARGET_DIR: resolve(root, "target") }, stdin: "ignore", stdout: "pipe", stderr: "pipe" });
  assert.equal(result.exitCode, 0, `${args.join(" ")} failed:\n${result.stderr.toString()}`);
  return result.stdout.toString();
}

export function locateWindowsDumpbin() {
  assert.equal(process.platform, "win32", "dumpbin is Windows-only");
  const vswhere = resolve(process.env["ProgramFiles(x86)"] || "C:\\Program Files (x86)", "Microsoft Visual Studio/Installer/vswhere.exe");
  assert.ok(existsSync(vswhere), "Visual Studio vswhere.exe is required");
  const found = Bun.spawnSync([vswhere, "-latest", "-products", "*", "-find", "VC/Tools/MSVC/**/bin/Hostx64/x64/dumpbin.exe"], { stdin: "ignore", stdout: "pipe", stderr: "pipe" });
  assert.equal(found.exitCode, 0, `vswhere failed: ${found.stderr.toString()}`);
  const dumpbin = found.stdout.toString().split(/\r?\n/).map(line => line.trim()).find(Boolean);
  assert.ok(dumpbin && existsSync(dumpbin), "MSVC dumpbin.exe not found");
  return dumpbin;
}

export function verifyWindowsNativeBinary(binaryPath, { root = defaultRoot } = {}) {
  const full = resolve(binaryPath);
  assert.ok(existsSync(full), `Windows native binary not found: ${full}`);
  const tree = inspectCargoTree({ manifestPath: "ui/src-tauri/Cargo.toml", target: "x86_64-pc-windows-msvc", root });
  assertNoForbiddenCrates(tree, "Windows native zedone-desktop");
  const dumpbin = locateWindowsDumpbin();
  const deps = Bun.spawnSync([dumpbin, "/DEPENDENTS", full], { cwd: root, stdin: "ignore", stdout: "pipe", stderr: "pipe" });
  assert.equal(deps.exitCode, 0, `dumpbin failed: ${deps.stderr.toString()}`);
  const allowed = JSON.parse(readFileSync(resolve(root, "packaging/windows/system-dlls.json"), "utf8"));
  const imports = assertAllowedWindowsDlls(parseDumpbinDependents(deps.stdout.toString()), allowed);
  return { binary: full, imports, forbidden_crates: 0 };
}

export function verifyAndroidNativeApk(apkPath, expectedAbi, { root = defaultRoot } = {}) {
  const full = resolve(apkPath);
  assert.ok(existsSync(full), `Android native APK not found: ${full}`);
  const targetTriple = expectedAbi === "arm64-v8a" ? "aarch64-linux-android" : "x86_64-linux-android";
  const tree = inspectCargoTree({ manifestPath: "ui/src-tauri/Cargo.toml", target: targetTriple, root });
  assertNoForbiddenCrates(tree, `Android native ${targetTriple}`);
  assertKotlinSystemApisOnly(root);
  assert.ok(process.env.ANDROID_HOME, "ANDROID_HOME required");
  const exe = process.platform === "win32" ? "aapt.exe" : "aapt";
  const aapt = resolve(process.env.ANDROID_HOME, "build-tools/37.0.0", exe);
  assert.ok(existsSync(aapt), `Missing aapt at ${aapt}`);
  const listed = Bun.spawnSync([aapt, "list", full], { cwd: root, stdin: "ignore", stdout: "pipe", stderr: "pipe" });
  assert.equal(listed.exitCode, 0, `aapt list failed: ${listed.stderr.toString()}`);
  const entries = listed.stdout.toString().split(/\r?\n/).filter(Boolean);
  const apkCheck = assertCleanNativeApkEntries(entries, expectedAbi);
  return { apk: full, ...apkCheck, forbidden_crates: 0 };
}

async function main() {
  assert.equal(Bun.version, versions.bun, "Use pinned Bun");
  const { values } = parseArgs({
    args: Bun.argv.slice(2),
    options: {
      windows: { type: "string" },
      apk: { type: "string" },
      abi: { type: "string" },
      "windows-graph": { type: "boolean", default: false },
      "android-graph": { type: "string" },
    },
    allowPositionals: false,
  });
  const report = {};
  if (values["windows-graph"]) {
    const tree = inspectCargoTree({ manifestPath: "ui/src-tauri/Cargo.toml", target: "x86_64-pc-windows-msvc" });
    assertNoForbiddenCrates(tree, "Windows native zedone-desktop");
    report.windows_graph = { forbidden_crates: 0 };
  }
  if (values["android-graph"]) {
    assert.ok(["x86_64", "aarch64"].includes(values["android-graph"]), "Expected --android-graph x86_64|aarch64");
    const triple = values["android-graph"] === "aarch64" ? "aarch64-linux-android" : "x86_64-linux-android";
    const tree = inspectCargoTree({ manifestPath: "ui/src-tauri/Cargo.toml", target: triple });
    assertNoForbiddenCrates(tree, `Android native ${triple}`);
    assertKotlinSystemApisOnly();
    report.android_graph = { target: triple, forbidden_crates: 0 };
  }
  if (values.windows) {
    report.windows = verifyWindowsNativeBinary(values.windows);
  }
  if (values.apk) {
    assert.ok(values.abi, "--abi <x86_64|arm64-v8a> is required with --apk");
    report.android = verifyAndroidNativeApk(values.apk, values.abi);
  }
  assert.ok(Object.keys(report).length > 0, "Specify --windows, --apk --abi, --windows-graph, or --android-graph");
  console.log(JSON.stringify(report, null, 2));
}

if (process.argv[1] && import.meta.url === pathToFileURL(resolve(process.argv[1])).href) {
  await main();
}
