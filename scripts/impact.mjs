import assert from "node:assert/strict";
import { existsSync, mkdirSync, readdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, isAbsolute, join, relative, resolve } from "node:path";
import { pathToFileURL } from "node:url";
import { checkSources } from "./source-comments.mjs";
import { verifyNotices } from "./package-notices.mjs";
import { nativeScenarios } from "./check-native-ui.mjs";

const defaultRoot = resolve(import.meta.dir, "..");
const versions = JSON.parse(readFileSync(resolve(defaultRoot, "scripts/environment-versions.json"), "utf8"));

function normalizeText(text) {
  return text.replace(/\r+\n/g, "\n");
}

function needsQuotes(text) {
  if (text.length === 0) return true;
  if (/^\s|\s$/.test(text)) return true;
  if (/^(true|false|null|~|yes|no|on|off)$/i.test(text)) return true;
  if (/^[+-]?(\d+(\.\d+)?|\.\d+)([eE][+-]?\d+)?$/.test(text)) return true;
  if (/^0[xXoObB][0-9a-fA-F_]+$/.test(text)) return true;
  if (/^\d{4}-\d{2}-\d{2}/.test(text)) return true;
  if (/^[-?:,[\]{}#&*!|>'"%@`]/.test(text)) return true;
  if (/[:#]\s|\s#|[\n\r\t]/.test(text)) return true;
  if (/[[\]{},]/.test(text)) return true;
  return false;
}

function formatScalar(value) {
  if (value === null || value === undefined) return "null";
  if (typeof value === "boolean" || typeof value === "number") return String(value);
  const text = String(value);
  return needsQuotes(text) ? JSON.stringify(text) : text;
}

function formatKey(key) {
  return /^[A-Za-z_][A-Za-z0-9_.-]*$/.test(key) && !/^(true|false|null|yes|no|on|off)$/i.test(key)
    ? key
    : JSON.stringify(key);
}

export function toYaml(value, indent = 0) {
  const rendered = renderNode(value, indent);
  return indent === 0 ? `${rendered}\n` : rendered;
}

function renderNode(value, indent) {
  const pad = " ".repeat(indent);
  if (Array.isArray(value)) {
    if (value.length === 0) return "[]";
    return value
      .map(item => {
        if (item !== null && typeof item === "object") {
          if (Array.isArray(item) && item.length === 0) return `${pad}- []`;
          if (!Array.isArray(item) && Object.keys(item).length === 0) return `${pad}- {}`;
          const nested = renderNode(item, indent + 2);
          const firstLine = nested.slice(indent + 2);
          return `${pad}- ${firstLine}`;
        }
        return `${pad}- ${formatScalar(item)}`;
      })
      .join("\n");
  }
  if (value !== null && typeof value === "object") {
    const entries = Object.entries(value);
    if (entries.length === 0) return "{}";
    return entries
      .map(([key, item]) => {
        const k = formatKey(key);
        if (item !== null && typeof item === "object") {
          if (Array.isArray(item) && item.length === 0) return `${pad}${k}: []`;
          if (!Array.isArray(item) && Object.keys(item).length === 0) return `${pad}${k}: {}`;
          return `${pad}${k}:\n${renderNode(item, indent + 2)}`;
        }
        return `${pad}${k}: ${formatScalar(item)}`;
      })
      .join("\n");
  }
  return `${pad}${formatScalar(value)}`;
}

export function formatYamlDiff(label, expectedText, actualText) {
  const expectedLines = normalizeText(expectedText).split("\n");
  const actualLines = normalizeText(actualText).split("\n");
  const max = Math.max(expectedLines.length, actualLines.length);
  const diff = [`Impact snapshot drift detected in ${label}:`];
  let shown = 0;
  for (let i = 0; i < max; i++) {
    const left = expectedLines[i];
    const right = actualLines[i];
    if (left !== right) {
      if (left !== undefined) diff.push(`  - L${i + 1}: ${left}`);
      if (right !== undefined) diff.push(`  + L${i + 1}: ${right}`);
      shown++;
      if (shown >= 40) {
        diff.push("  ... diff truncated (run bun scripts/impact.mjs --update and inspect git diff)");
        break;
      }
    }
  }
  return diff.join("\n");
}

function walkFiles(dir, predicate, base = dir) {
  if (!existsSync(dir)) return [];
  const results = [];
  for (const entry of readdirSync(dir, { withFileTypes: true }).sort((a, b) => a.name.localeCompare(b.name, "en"))) {
    const full = join(dir, entry.name);
    if (entry.isDirectory()) {
      results.push(...walkFiles(full, predicate, base));
    } else if (entry.isFile()) {
      const rel = relative(base, full).replaceAll("\\", "/");
      if (predicate(rel)) results.push(rel);
    }
  }
  return results;
}

function sortedObject(entries) {
  return Object.fromEntries(entries.sort(([a], [b]) => a.localeCompare(b, "en")));
}

export function collectQuality(root = defaultRoot) {
  const openapi = JSON.parse(readFileSync(resolve(root, "api/openapi.json"), "utf8"));
  const commands = sortedObject(
    Object.entries(openapi.paths || {}).map(([path, spec]) => [path, spec?.post?.operationId || ""]),
  );
  const schemas = Object.keys(openapi.components?.schemas || {}).sort((a, b) => a.localeCompare(b, "en"));
  const errorCodes = [...(openapi.components?.schemas?.ErrorCode?.enum || [])].sort((a, b) => a.localeCompare(b, "en"));

  const rootManifest = Bun.TOML.parse(readFileSync(resolve(root, "Cargo.toml"), "utf8"));
  const memberPaths = [...(rootManifest.workspace?.members || [])].sort((a, b) => a.localeCompare(b, "en"));
  const crates = {};
  for (const member of memberPaths) {
    const crateDir = resolve(root, member);
    const manifest = Bun.TOML.parse(readFileSync(resolve(crateDir, "Cargo.toml"), "utf8"));
    const srcDir = resolve(crateDir, "src");
    const rsFiles = walkFiles(srcDir, rel => rel.endsWith(".rs"));
    const topModules = readdirSync(srcDir, { withFileTypes: true })
      .filter(entry => entry.isDirectory() || (entry.isFile() && entry.name.endsWith(".rs")))
      .map(entry => (entry.isDirectory() ? entry.name : entry.name.slice(0, -3)))
      .filter(name => !name.endsWith("_tests") && name !== "tests" && name !== "bin")
      .sort((a, b) => a.localeCompare(b, "en"));
    const dependencies = Object.keys(manifest.dependencies || {}).sort((a, b) => a.localeCompare(b, "en"));
    const targetDependencies = sortedObject(
      Object.entries(manifest.target || {})
        .filter(([, cfg]) => cfg && cfg.dependencies && Object.keys(cfg.dependencies).length > 0)
        .map(([target, cfg]) => [target, Object.keys(cfg.dependencies).sort((a, b) => a.localeCompare(b, "en"))]),
    );
    const integrationTests = walkFiles(resolve(crateDir, "tests"), rel => rel.endsWith(".rs") && !rel.includes("/"));
    crates[manifest.package.name] = {
      path: member,
      source_files: rsFiles.length,
      modules: [...new Set(topModules)],
      dependencies,
      target_dependencies: targetDependencies,
      integration_tests: integrationTests,
    };
  }

  const nativeUiRust = walkFiles(resolve(root, "crates/ui/src"), rel => rel.endsWith(".rs"));
  const windowsHostRust = walkFiles(resolve(root, "shell/src/windows_host"), rel => rel.endsWith(".rs"));
  const androidHostRust = walkFiles(resolve(root, "shell/src/android_host"), rel => rel.endsWith(".rs"));
  const androidKotlin = walkFiles(resolve(root, "android/app/src/main/java"), rel => rel.endsWith(".kt"));
  const clientTs = walkFiles(resolve(root, "client"), rel => rel.endsWith(".ts"));

  const checkedSources = checkSources(root);
  const noticeCatalog = verifyNotices(root);
  const byEcosystem = { cargo: 0, npm: 0, maven: 0 };
  for (const component of noticeCatalog.components) {
    const prefix = component.id.split(":")[0];
    if (Object.hasOwn(byEcosystem, prefix)) byEcosystem[prefix]++;
  }

  const bunTests = walkFiles(resolve(root, "tests"), rel => /\.test\.(mjs|ts)$/.test(rel));
  const behavioralFixtures = walkFiles(resolve(root, "tests/fixtures"), rel => rel.endsWith(".yaml"));

  return {
    schema_version: 1,
    api: {
      openapi_version: openapi.openapi,
      command_response_timeout_ms: openapi["x-command-response-timeout-ms"],
      command_count: Object.keys(commands).length,
      commands,
      schema_count: schemas.length,
      schemas,
      error_codes: errorCodes,
    },
    workspace: {
      unsafe_code_lint: rootManifest.workspace?.lints?.rust?.unsafe_code || "unspecified",
      crates,
    },
    ui: {
      native_rust_modules: nativeUiRust,
      windows_host_modules: windowsHostRust,
      android_host_modules: androidHostRust,
      android_kotlin_modules: androidKotlin,
      client_modules: clientTs,
    },
    policies: {
      comment_policy_files: checkedSources.length,
      comment_violations: 0,
      third_party_components: {
        total: noticeCatalog.components.length,
        cargo: byEcosystem.cargo,
        npm: byEcosystem.npm,
        maven: byEcosystem.maven,
      },
    },
    test_suites: {
      bun_tests: bunTests,
      behavioral_yaml_fixtures: behavioralFixtures,
      native_ui_scenarios: nativeScenarios.map(item => item.id),
    },
  };
}

export function resolveImpactAxes(scope = "all") {
  if (scope === "all") return ["quality", "perf-counters", "native-ui"];
  if (scope === "core") return ["quality", "perf-counters"];
  if (scope === "native") return ["native-ui"];
  throw new Error(`Unknown impact scope: ${scope}`);
}

export function buildCargoProbeCommand(probe) {
  const specs = {
    "perf-counters": {
      targetArgs: ["--workspace", "--all-features"],
      testName: "impact_counters::emit_impact_counters_json",
      marker: "ZEDONE_IMPACT_COUNTERS_JSON:",
    },
    "storage-bench": {
      targetArgs: ["--workspace", "--all-features"],
      testName: "impact_counters::emit_impact_bench_json",
      marker: "ZEDONE_IMPACT_BENCH_JSON:",
    },
    "native-ui": {
      targetArgs: ["-p", "zedone-ui", "--test", "workspace_flows"],
      testName: "emit_native_ui_impact_json",
      marker: "ZEDONE_NATIVE_UI_IMPACT_JSON:",
    },
  };
  assert.ok(Object.hasOwn(specs, probe), `Unknown Rust impact probe: ${probe}`);
  const spec = specs[probe];
  return {
    command: [
      "cargo",
      `+${versions.rust}`,
      "test",
      ...spec.targetArgs,
      "--locked",
      "--offline",
      spec.testName,
      "--",
      "--ignored",
      "--exact",
      "--nocapture",
    ],
    testName: spec.testName,
    marker: spec.marker,
  };
}

function runCargoProbe(root, probe) {
  const { command, testName, marker } = buildCargoProbeCommand(probe);
  const env = { ...process.env, CARGO_TARGET_DIR: resolve(root, "target") };
  const result = Bun.spawnSync(command, { cwd: root, env, stdin: "ignore", stdout: "pipe", stderr: "pipe" });
  if (result.exitCode !== 0) {
    throw new Error(`Rust impact probe ${testName} failed:\n${result.stderr.toString()}\n${result.stdout.toString()}`);
  }
  const line = result.stdout
    .toString()
    .split(/\r?\n/)
    .find(entry => entry.startsWith(marker));
  assert.ok(line, `Missing ${marker} output from ${testName}`);
  return JSON.parse(line.slice(marker.length));
}

export function collectPerfCounters(root = defaultRoot) {
  const report = runCargoProbe(root, "perf-counters");
  assert.equal(report.schema_version, 1);
  return report;
}

export function collectNativeUi(root = defaultRoot) {
  const report = runCargoProbe(root, "native-ui");
  assert.equal(report.schema_version, 1);
  return report;
}

export function compareBenchmarks(beforeReport, afterReport) {
  const compareGroup = (beforeObj, afterObj) => {
    const out = {};
    for (const key of Object.keys(afterObj || {}).sort((a, b) => a.localeCompare(b, "en"))) {
      const a = beforeObj?.[key];
      const b = afterObj[key];
      if (typeof a === "number" && typeof b === "number") {
        const delta = Math.round((b - a) * 100) / 100;
        const deltaPct = a === 0 ? 0 : Math.round(((b - a) / a) * 10000) / 100;
        out[key] = { before: a, after: b, delta, delta_pct: deltaPct };
      }
    }
    return out;
  };
  return {
    baseline_git_sha: beforeReport.environment?.git_sha || "unknown",
    current_git_sha: afterReport.environment?.git_sha || "unknown",
    storage_timings_ms: compareGroup(beforeReport.storage_timings_ms, afterReport.storage_timings_ms),
    native_ui_timings_ms: compareGroup(beforeReport.native_ui_timings_ms, afterReport.native_ui_timings_ms),
  };
}

export function runBenchmark(root = defaultRoot, { output = null, compare = null } = {}) {
  const reportsRoot = resolve(root, ".reports");
  const targetPath = resolve(root, output || ".reports/impact-bench.yaml");
  const rel = relative(reportsRoot, targetPath);
  assert.ok(rel && !rel.startsWith("..") && !isAbsolute(rel), "Benchmark output must stay inside .reports/");
  mkdirSync(dirname(targetPath), { recursive: true });

  const gitSha = Bun.spawnSync(["git", "rev-parse", "--short", "HEAD"], { cwd: root, stdout: "pipe", stderr: "pipe" }).stdout.toString().trim() || "unknown";
  const storageBench = runCargoProbe(root, "storage-bench");

  const uiStart = performance.now();
  collectNativeUi(root);
  const nativeUiSnapshotMs = Math.round((performance.now() - uiStart) * 100) / 100;
  const mem = process.memoryUsage();

  const report = {
    schema_version: 1,
    kind: "environment-benchmark",
    environment: {
      platform: process.platform,
      arch: process.arch,
      bun: Bun.version,
      rust: versions.rust,
      git_sha: gitSha,
      timestamp_utc: new Date().toISOString(),
    },
    storage_timings_ms: {
      workload_total_ms: storageBench.workload_total_ms,
      batch_create_200_cards_ms: storageBench.batch_create_200_cards_ms,
      card_list_200_ms: storageBench.card_list_200_ms,
      card_search_200_ms: storageBench.card_search_200_ms,
      space_export_200_ms: storageBench.space_export_200_ms,
    },
    storage_payload_bytes: {
      export_200_archive_bytes: storageBench.export_200_archive_bytes,
    },
    native_ui_timings_ms: {
      snapshot_probe_ms: nativeUiSnapshotMs,
    },
    runner_memory_bytes: {
      rss: mem.rss,
      heap_total: mem.heapTotal,
      heap_used: mem.heapUsed,
    },
  };

  if (compare) {
    const baseline = Bun.YAML.parse(readFileSync(resolve(root, compare), "utf8"));
    report.comparison = compareBenchmarks(baseline, report);
  }

  const yaml = toYaml(report);
  writeFileSync(targetPath, yaml, "utf8");
  return { path: targetPath, report, yaml };
}

export async function verifySnapshots(
  root = defaultRoot,
  selected = ["quality", "perf-counters", "native-ui"],
  { update = false, producers: customProducers = {} } = {},
) {
  const impactDir = resolve(root, "impact");
  mkdirSync(impactDir, { recursive: true });
  const producers = {
    quality: () => collectQuality(root),
    "perf-counters": () => collectPerfCounters(root),
    "native-ui": () => collectNativeUi(root),
    ...customProducers,
  };
  const failures = [];
  for (const name of selected) {
    assert.ok(Object.hasOwn(producers, name), `Unknown impact axis: ${name}`);
    const file = resolve(impactDir, `${name}.yaml`);
    const data = await producers[name]();
    const actual = toYaml(data);
    assert.deepEqual(Bun.YAML.parse(actual), data, `YAML round-trip mismatch for ${name}`);
    if (update) {
      writeFileSync(file, actual, "utf8");
      console.log(`Updated impact/${name}.yaml (${Buffer.byteLength(actual, "utf8")} bytes).`);
    } else {
      if (name === "native-ui") {
        const secondData = await producers[name]();
        const secondActual = toYaml(secondData);
        if (secondActual !== actual) {
          failures.push(`Non-deterministic Impact snapshot output for ${name}:\n${formatYamlDiff(`impact/${name}.yaml`, actual, secondActual)}`);
          continue;
        }
      }
      if (!existsSync(file)) {
        failures.push(`Missing impact/${name}.yaml (run bun scripts/impact.mjs --update)`);
        continue;
      }
      const expected = normalizeText(readFileSync(file, "utf8"));
      if (expected !== actual) {
        failures.push(formatYamlDiff(`impact/${name}.yaml`, expected, actual));
      } else {
        console.log(`Impact snapshot verified: impact/${name}.yaml`);
      }
    }
  }
  if (failures.length > 0) {
    throw new Error(`${failures.join("\n\n")}\n\nRun: bun scripts/impact.mjs --update`);
  }
}

export function parseImpactArgs(args) {
  let mode = null;
  let scope = null;
  let output = null;
  let compare = null;
  for (let i = 0; i < args.length; i++) {
    const arg = args[i];
    if (["--check", "--update", "--bench"].includes(arg)) {
      assert.ok(!mode, "Specify only one mode: --check, --update, or --bench");
      mode = arg;
    } else if (arg === "--core") {
      assert.ok(!scope, "Specify at most one scope: --core or --native");
      scope = "core";
    } else if (arg === "--native") {
      assert.ok(!scope, "Specify at most one scope: --core or --native");
      scope = "native";
    } else if (arg === "--output") {
      output = args[++i];
      assert.ok(output, "--output requires a path inside .reports/");
    } else if (arg === "--compare") {
      compare = args[++i];
      assert.ok(compare, "--compare requires a baseline YAML path");
    } else {
      throw new Error(`Unknown argument: ${arg}`);
    }
  }
  assert.ok(mode, "Usage: bun scripts/impact.mjs <--check|--update|--bench> [--core|--native] [--output PATH] [--compare PATH]");
  if (mode === "--bench") {
    assert.equal(scope, null, "--bench does not accept --core or --native");
  } else {
    assert.ok(!output && !compare, "--output and --compare are only supported with --bench");
  }
  return { mode, scope: scope || "all", output, compare };
}

async function main() {
  const { mode, scope, output, compare } = parseImpactArgs(Bun.argv.slice(2));

  if (mode === "--bench") {
    const result = runBenchmark(defaultRoot, { output, compare });
    console.log(`Benchmark report written to ${relative(defaultRoot, result.path).replaceAll("\\", "/")}`);
    if (result.report.comparison) {
      console.log(toYaml({ comparison: result.report.comparison }));
    }
    return;
  }

  await verifySnapshots(defaultRoot, resolveImpactAxes(scope), { update: mode === "--update" });
}

if (process.argv[1] && import.meta.url === pathToFileURL(resolve(process.argv[1])).href) {
  await main();
}
