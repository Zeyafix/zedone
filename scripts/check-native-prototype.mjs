import assert from "node:assert/strict";
import { readdirSync, readFileSync } from "node:fs";
import { extname, join, relative, resolve } from "node:path";
import { comments } from "./source-comments.mjs";

const root = resolve(import.meta.dir, "..");
const protoRoot = resolve(root, "prototype/native-ui");
const versions = JSON.parse(readFileSync(resolve(root, "scripts/environment-versions.json"), "utf8"));

const forbiddenGuiCrates = new Set([
  "tauri",
  "tauri-runtime",
  "tauri-runtime-wry",
  "wry",
  "tao",
  "winit",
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
  "webview2-com",
  "skia-safe",
  "jni",
]);

const auditedUnsafeFiles = new Set([
  "prototype/native-ui/android/rust/src/jni.rs",
  "prototype/native-ui/windows/src/accessibility.rs",
  "prototype/native-ui/windows/src/editor.rs",
  "prototype/native-ui/windows/src/renderer.rs",
  "prototype/native-ui/windows/src/window.rs",
]);

const metaProc = Bun.spawnSync(
  [
    "cargo",
    `+${versions.rust}`,
    "metadata",
    "--manifest-path",
    resolve(protoRoot, "Cargo.toml"),
    "--locked",
    "--offline",
    "--format-version",
    "1",
  ],
  { cwd: root, stdout: "pipe", stderr: "pipe" },
);
assert.equal(metaProc.exitCode, 0, metaProc.stderr.toString());
const metadata = JSON.parse(metaProc.stdout.toString());
const crateNames = metadata.packages.map(pkg => pkg.name);
for (const name of crateNames) {
  assert.ok(!forbiddenGuiCrates.has(name), `Forbidden GUI/framework crate in prototype graph: ${name}`);
}

const uiPkg = metadata.packages.find(pkg => pkg.name === "zedone-native-ui");
assert.ok(uiPkg, "Missing zedone-native-ui package");
assert.ok(
  uiPkg.dependencies.every(dep =>
    ["zedone-core", "zedone-storage", "zedone-adapters", "getrandom", "serde", "serde_json", "tokio", "tempfile"].includes(dep.name),
  ),
  `Unexpected dependency in zedone-native-ui: ${uiPkg.dependencies.map(d => d.name).join(", ")}`,
);

const rootCargo = readFileSync(resolve(root, "Cargo.toml"), "utf8");
const tauriCargo = readFileSync(resolve(root, "ui/src-tauri/Cargo.toml"), "utf8");
assert.ok(!rootCargo.includes("zedone-native-"), "Root workspace must remain independent of prototype");
assert.ok(!tauriCargo.includes("zedone-native-"), "Production shell must remain independent of prototype");

const gradleApp = readFileSync(resolve(protoRoot, "android/app/build.gradle.kts"), "utf8");
assert.ok(gradleApp.includes('applicationId = "app.zedone.prototype"'), "Prototype APK must use isolated applicationId");
assert.ok(gradleApp.includes("minSdk = 24"), "Prototype APK must preserve minSdk 24");
const depsMatch = gradleApp.match(/dependencies\s*\{([\s\S]*?)\}/);
assert.ok(depsMatch && depsMatch[1].trim() === "", "Android prototype must have zero third-party Maven/AndroidX/WebView dependencies");

const uiLib = readFileSync(resolve(protoRoot, "ui/src/lib.rs"), "utf8");
assert.ok(uiLib.includes("#![forbid(unsafe_code)]"), "zedone-native-ui must forbid unsafe_code");
const winApp = readFileSync(resolve(protoRoot, "windows/src/app.rs"), "utf8");
assert.ok(winApp.includes("#![forbid(unsafe_code)]"), "Windows safe glue must forbid unsafe_code");

const checkedExtensions = new Set([".rs", ".kt", ".kts", ".xml", ".pro"]);
const ignoredDirs = new Set(["build", ".gradle", ".kotlin", "target", "jniLibs"]);
const foundUnsafe = new Set();
let sourceCount = 0;

function walk(dir) {
  for (const entry of readdirSync(dir, { withFileTypes: true })) {
    if (entry.isDirectory()) {
      if (!ignoredDirs.has(entry.name)) walk(join(dir, entry.name));
      continue;
    }
    const full = join(dir, entry.name);
    const rel = relative(root, full).replaceAll("\\", "/");
    if (checkedExtensions.has(extname(entry.name))) {
      const violations = comments(readFileSync(full, "utf8"), rel);
      assert.equal(violations.length, 0, `Comment policy violation in ${rel}: ${JSON.stringify(violations)}`);
      sourceCount += 1;
    }
    if (extname(entry.name) === ".rs") {
      const text = readFileSync(full, "utf8");
      if (/\bunsafe\b/.test(text) && !text.includes("#![forbid(unsafe_code)]")) {
        foundUnsafe.add(rel);
      }
    }
  }
}

walk(protoRoot);
assert.deepEqual(
  [...foundUnsafe].sort(),
  [...auditedUnsafeFiles].sort(),
  `Unexpected unsafe FFI footprint: ${[...foundUnsafe].sort().join(", ")}`,
);

console.log(
  `Native UI prototype verified: ${crateNames.length} crates (0 GUI frameworks), 0 Android Gradle deps, ${foundUnsafe.size} audited FFI modules, ${sourceCount} comment-free prototype source files.`,
);
