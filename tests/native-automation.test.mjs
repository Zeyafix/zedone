import { test, expect } from "bun:test";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import {
  assertAllowedWindowsDlls,
  assertCleanNativeApkEntries,
  assertKotlinSystemApisOnly,
  assertNoForbiddenCrates,
  parseDumpbinDependents,
} from "../scripts/check-native-artifacts.mjs";
import { stageArtifact, verifyArtifact } from "../scripts/delivery-artifact.mjs";
import { digest } from "../scripts/package-notices.mjs";

const root = resolve(import.meta.dir, "..");

test("pinned Bun automation keeps native scripts and removes retired web, Vite, Tauri and Playwright deps", () => {
  const pkg = JSON.parse(readFileSync(resolve(root, "package.json"), "utf8"));
  const versions = JSON.parse(readFileSync(resolve(root, "scripts/environment-versions.json"), "utf8"));
  expect(Bun.version).toBe(versions.bun);
  expect(existsSync(resolve(root, "bun.lock"))).toBe(true);
  for (const script of [
    "check:comments",
    "test:comments",
    "check:product",
    "check:types",
    "check:ci-guards",
    "test:scripts",
    "impact:check",
    "impact:update",
    "impact:bench",
    "impact:report",
    "native:check",
    "native:build:windows",
    "native:build:android",
    "native:verify:artifacts",
  ]) {
    expect(typeof pkg.scripts[script]).toBe("string");
    expect(pkg.scripts[script].length).toBeGreaterThan(0);
  }
  expect(pkg.scripts["ui:build"]).toBeUndefined();
  expect(pkg.scripts["ui:check"]).toBeUndefined();
  expect(Object.keys(pkg.dependencies || {})).toEqual([]);
  for (const retired of ["vue", "vite", "playwright", "@tauri-apps/api", "reka-ui", "markdown-it", "dompurify", "postcss"]) {
    expect(pkg.devDependencies?.[retired]).toBeUndefined();
  }
  expect(existsSync(resolve(root, "ui/src"))).toBe(false);
  expect(existsSync(resolve(root, "prototype/native-ui"))).toBe(false);
});

test("Kotlin host files stay confined to Android system APIs", () => {
  const files = assertKotlinSystemApisOnly(root);
  expect(files.length).toBeGreaterThan(0);
  const dir = mkdtempSync(join(tmpdir(), "zedone-kotlin-boundary-"));
  try {
    mkdirSync(join(dir, "android/app/src/main/java/app/zedone/local"), { recursive: true });
    writeFileSync(join(dir, "android/app/src/main/java/app/zedone/local/Bad.kt"), "package app.zedone.local\nimport android.webkit.WebView\n");
    expect(() => assertKotlinSystemApisOnly(dir)).toThrow("non-system UI/WebView API");
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test("native crate graph validator rejects Tauri, WebView and GUI frameworks", () => {
  const cleanGraph = [
    "zedone-shell v0.0.0",
    "zedone-ui v0.0.0",
    "zedone-adapters v0.0.0",
    "zedone-storage v0.0.0",
    "zedone-core v0.0.0",
    "windows v0.62.2",
  ].join("\n");
  expect(assertNoForbiddenCrates(cleanGraph, "clean")).toEqual([]);

  for (const badCrate of ["tauri v2.12.5", "wry v0.50.0", "tao v0.32.0", "webview2-com v0.37.0", "egui v0.31.0", "iced v0.13.0", "slint v1.9.0", "jni v0.21.1"]) {
    expect(() => assertNoForbiddenCrates(`${cleanGraph}\n${badCrate}`, "bad")).toThrow("Forbidden GUI/WebView crates");
  }
});

test("Windows DLL validator allows system allowlist and rejects WebView2, Bun and unknown runtimes", () => {
  const allowed = JSON.parse(readFileSync(resolve(root, "packaging/windows/system-dlls.json"), "utf8"));
  const dumpbinSample = [
    "Dump of file zedone-desktop.exe",
    "",
    "  Image has the following dependencies:",
    "",
    "    KERNEL32.dll",
    "    USER32.dll",
    "    d2d1.dll",
    "    dwrite.dll",
    "    UIAutomationCore.dll",
  ].join("\r\n");
  const parsed = parseDumpbinDependents(dumpbinSample);
  expect(parsed).toEqual(["d2d1.dll", "dwrite.dll", "kernel32.dll", "uiautomationcore.dll", "user32.dll"]);
  expect(assertAllowedWindowsDlls(parsed, allowed)).toEqual(parsed);

  for (const unexpected of ["WebView2Loader.dll", "bun.dll", "node.dll", "vcruntime140.dll"]) {
    expect(() => assertAllowedWindowsDlls([...parsed, unexpected], allowed)).toThrow("Unexpected Windows runtime DLL imports");
  }
  expect(() => assertAllowedWindowsDlls([], allowed)).toThrow();
});

test("Android APK entry validator accepts clean native APK and rejects web bundle, Tauri, WebView and Bun entries", () => {
  const cleanEntries = [
    "AndroidManifest.xml",
    "classes.dex",
    "resources.arsc",
    "lib/arm64-v8a/libzedone_shell.so",
    "META-INF/MANIFEST.MF",
  ];
  expect(assertCleanNativeApkEntries(cleanEntries, "arm64-v8a")).toEqual({
    abi: "arm64-v8a",
    entry_count: 5,
    forbidden_entries: 0,
  });

  expect(() => assertCleanNativeApkEntries(cleanEntries, "x86_64")).toThrow("missing lib/x86_64/libzedone_shell.so");
  for (const forbidden of [
    "assets/index.html",
    "assets/app.js",
    "assets/index.css",
    "lib/arm64-v8a/libbun.so",
    "lib/arm64-v8a/libwebviewchromium.so",
    "META-INF/androidx.core_core.version",
    "app/tauri/plugin/Bridge.class",
  ]) {
    expect(() => assertCleanNativeApkEntries([...cleanEntries, forbidden], "arm64-v8a")).toThrow("Forbidden web/Tauri/Bun runtime entries");
  }
});

test("CI gate rejects a failed native scenario and delivery verification rejects tampered native artifacts", () => {
  const probe = Bun.spawnSync(
    [process.execPath, resolve(root, "scripts/check-native-ui.mjs"), "--probe-failure", "missing-control", "--json"],
    { cwd: root, env: { ...process.env, CARGO_TARGET_DIR: resolve(root, "target") }, stdout: "pipe", stderr: "pipe" },
  );
  expect(probe.exitCode).toBe(1);
  const bash = process.platform === "win32" ? join(process.env.ProgramFiles || "C:/Program Files", "Git/bin/bash.exe") : "bash";
  const gate = Bun.spawnSync([bash, "scripts/ci-gate.sh"], {
    cwd: root,
    env: { ...process.env, ROUTING: "success", REQUIRED: "true", RESULT: probe.exitCode === 0 ? "success" : "failure" },
  });
  expect(gate.exitCode).not.toBe(0);

  const dir = mkdtempSync(join(tmpdir(), "zedone-native-delivery-"));
  try {
    const head = "e".repeat(40);
    const tree = "f".repeat(40);
    const apk = join(dir, "ZeDone-nightly-0.2.0.1-android-aarch64.apk");
    writeFileSync(apk, "native-apk-fixture");
    const provenance = {
      schema: 1,
      repository: "Zeyafix/zedone",
      channel: "nightly",
      version: "0.2.0.1",
      source: head,
      tree,
      tag: null,
      checks: [
        { name: "check (ubuntu-24.04)", path: ".github/workflows/prototype-foundation.yml", check: 1, run: 1, attempt: 1 },
        { name: "check (windows-2025)", path: ".github/workflows/prototype-foundation.yml", check: 2, run: 2, attempt: 1 },
        { name: "android", path: ".github/workflows/android-environment.yml", check: 3, run: 3, attempt: 1 },
        { name: "environment (windows-2025)", path: ".github/workflows/windows-environment.yml", check: 4, run: 4, attempt: 1 },
      ],
    };
    const receipt = {
      channel: "nightly",
      version: "0.2.0.1",
      target: "aarch64",
      sha256: digest(readFileSync(apk)),
      certificate_sha256: "9".repeat(64),
      source: head,
      source_tree: tree,
      source_status: "",
    };
    const staged = join(dir, "staged");
    stageArtifact({ provenance, receipt, binary: apk, platform: "android", target: "aarch64", output: staged });
    expect(verifyArtifact(staged).platform).toBe("android");

    writeFileSync(join(staged, "ZeDone-nightly-0.2.0.1-android-aarch64.apk"), "tampered-apk");
    expect(() => verifyArtifact(staged)).toThrow();
    mkdirSync(join(dir, "dirty-out"), { recursive: true });
    expect(() =>
      stageArtifact({ provenance, receipt: { ...receipt, source_status: " M dirty.rs" }, binary: apk, platform: "android", target: "aarch64", output: join(dir, "dirty-stage") }),
    ).toThrow("clean checkout");
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
}, 120_000);
