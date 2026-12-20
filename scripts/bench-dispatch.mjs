import assert from "node:assert/strict";
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { cpus, release } from "node:os";
import { dirname, isAbsolute, relative, resolve } from "node:path";
import { pathToFileURL } from "node:url";
import { toYaml } from "./impact.mjs";

const root = resolve(import.meta.dir, "..");
const versions = JSON.parse(readFileSync(resolve(root, "scripts/environment-versions.json"), "utf8"));

export function runDispatchBenchmark({ output = ".reports/dispatch-bench.yaml" } = {}) {
  const reportsRoot = resolve(root, ".reports");
  const targetPath = resolve(root, output);
  const rel = relative(reportsRoot, targetPath);
  assert.ok(rel && !rel.startsWith("..") && !isAbsolute(rel), "Benchmark output must stay inside .reports/");
  mkdirSync(dirname(targetPath), { recursive: true });

  const env = { ...process.env, CARGO_TARGET_DIR: resolve(root, "target") };
  const result = Bun.spawnSync(
    [
      "cargo",
      `+${versions.rust}`,
      "test",
      "-p",
      "zedone-adapters",
      "--test",
      "local_dispatch",
      "--release",
      "--locked",
      "--offline",
      "measure_dispatch_and_encoding_overhead",
      "--",
      "--ignored",
      "--exact",
      "--nocapture",
    ],
    { cwd: root, env, stdin: "ignore", stdout: "pipe", stderr: "pipe" },
  );
  if (result.exitCode !== 0) {
    throw new Error(`Dispatch benchmark failed:\n${result.stderr.toString()}\n${result.stdout.toString()}`);
  }
  const marker = "ZEDONE_DISPATCH_BENCH_JSON:";
  const line = result.stdout
    .toString()
    .split(/\r?\n/)
    .find(entry => entry.startsWith(marker));
  assert.ok(line, `Missing ${marker} output`);
  const payload = JSON.parse(line.slice(marker.length));
  const gitSha = Bun.spawnSync(["git", "rev-parse", "--short", "HEAD"], { cwd: root, stdout: "pipe", stderr: "pipe" }).stdout.toString().trim() || "unknown";

  const report = {
    schema_version: 1,
    kind: "dispatch-overhead-benchmark",
    profile_build: "release",
    environment: {
      platform: process.platform,
      arch: process.arch,
      os: release(),
      cpu: cpus()[0]?.model?.trim() || "unknown",
      bun: Bun.version,
      rust: versions.rust,
      git_sha: gitSha,
      timestamp_utc: new Date().toISOString(),
    },
    workloads: {
      small: payload.small,
      k1: payload.k1,
    },
  };
  const yaml = toYaml(report);
  writeFileSync(targetPath, yaml, "utf8");
  return { path: targetPath, report };
}

if (process.argv[1] && import.meta.url === pathToFileURL(resolve(process.argv[1])).href) {
  let output = ".reports/dispatch-bench.yaml";
  const args = Bun.argv.slice(2);
  for (let i = 0; i < args.length; i++) {
    if (args[i] === "--output") {
      output = args[++i];
      assert.ok(output, "--output requires a path inside .reports/");
    } else {
      throw new Error(`Unknown argument: ${args[i]}`);
    }
  }
  const { path, report } = runDispatchBenchmark({ output });
  console.log(`Dispatch benchmark written to ${relative(root, path).replaceAll("\\", "/")}`);
  console.log(toYaml(report.workloads));
}
