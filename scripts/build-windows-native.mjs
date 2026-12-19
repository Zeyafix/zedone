import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { existsSync, readFileSync, statSync } from "node:fs";
import { resolve } from "node:path";
import { pathToFileURL } from "node:url";
import { parseArgs } from "node:util";
import {
  assertNoForbiddenCrates,
  inspectCargoTree,
  verifyWindowsNativeBinary,
} from "./check-native-artifacts.mjs";

const root = resolve(import.meta.dir, "..");
const versions = JSON.parse(readFileSync(resolve(root, "scripts/environment-versions.json"), "utf8"));

function run(args, options = {}) {
  const result = Bun.spawnSync(args, { cwd: root, stdin: "ignore", ...options });
  assert.equal(result.exitCode, 0, `${args.join(" ")} failed:\n${result.stderr?.toString() || ""}`);
  return result.stdout?.toString() || "";
}

async function main() {
  assert.equal(Bun.version, versions.bun, "Use pinned Bun");
  assert.equal(process.platform, "win32", "Windows native builds require Windows x64");
  assert.equal(process.arch, "x64", "Windows native builds require Windows x64");

  const { values } = parseArgs({
    args: Bun.argv.slice(2),
    options: {
      release: { type: "boolean", default: false },
      channel: { type: "string" },
      version: { type: "string" },
      compiler: { type: "string" },
      output: { type: "string", default: ".reports/windows-packages" },
    },
    allowPositionals: false,
  });

  if (values.channel || values.version || values.compiler) {
    assert.ok(values.channel && values.version && values.compiler, "--channel, --version and --compiler are required together for installer builds");
    run([
      "pwsh",
      "-NoProfile",
      "-NonInteractive",
      "-File",
      resolve(root, "scripts/build-windows-installer.ps1"),
      "-Channel",
      values.channel,
      "-Version",
      values.version,
      "-Compiler",
      values.compiler,
      "-OutputDirectory",
      values.output,
    ], { stdout: "inherit", stderr: "inherit" });
    return;
  }

  const tree = inspectCargoTree({
    manifestPath: "ui/src-tauri/Cargo.toml",
    noDefaultFeatures: true,
    target: "x86_64-pc-windows-msvc",
    root,
  });
  assertNoForbiddenCrates(tree, "Windows native zedone-desktop");

  const targetDir = resolve(root, "target");
  const env = {
    ...process.env,
    CARGO_TARGET_DIR: targetDir,
    CARGO_NET_OFFLINE: "true",
    ...(values.release ? { CARGO_ENCODED_RUSTFLAGS: `-C${String.fromCharCode(31)}target-feature=+crt-static` } : {}),
  };
  run([
    "cargo",
    `+${versions.rust}`,
    "build",
    "--manifest-path",
    "ui/src-tauri/Cargo.toml",
    "--no-default-features",
    "--bin",
    "zedone-desktop",
    ...(values.release ? ["--release", "--target", "x86_64-pc-windows-msvc"] : []),
    "--locked",
    "--offline",
  ], { env, stdout: "inherit", stderr: "inherit" });

  const profile = values.release ? "release" : "debug";
  const binary = values.release
    ? resolve(targetDir, "x86_64-pc-windows-msvc/release/zedone-desktop.exe")
    : resolve(targetDir, "debug/zedone-desktop.exe");
  assert.ok(existsSync(binary), `Missing built binary ${binary}`);
  const verified = verifyWindowsNativeBinary(binary, { root });
  const summary = {
    binary,
    binary_bytes: statSync(binary).size,
    profile,
    sha256: createHash("sha256").update(readFileSync(binary)).digest("hex"),
    imports: verified.imports,
    forbidden_crates: 0,
  };
  console.log(JSON.stringify(summary, null, 2));
}

if (process.argv[1] && import.meta.url === pathToFileURL(resolve(process.argv[1])).href) {
  await main();
}
