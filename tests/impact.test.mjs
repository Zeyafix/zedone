import { test, expect } from "bun:test";
import { cpSync, existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { sampleCard, summary } from "../scripts/migration-workload.mjs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import {
  buildCargoProbeCommand,
  compareBenchmarks,
  formatYamlDiff,
  parseImpactArgs,
  resolveImpactAxes,
  runBenchmark,
  toYaml,
  verifySnapshots,
} from "../scripts/impact.mjs";
import { nativeScenarios } from "../scripts/check-native-ui.mjs";

const root = resolve(import.meta.dir, "..");

test("migration coverage map covers all API commands, screens and native Android probes", () => {
  const yaml = path => Bun.YAML.parse(readFileSync(resolve(root, path), "utf8"));
  const coverage = yaml("tests/fixtures/migration-coverage.yaml");
  const flows = Object.values(coverage.flows);
  const quality = yaml("impact/quality.yaml");
  const inventory = key => [...new Set(flows.flatMap(flow => flow[key]))].sort();
  expect(inventory("commands")).toEqual(Object.keys(quality.api.commands).map(path => path.split("/").at(-1)).sort());
  expect(inventory("screens")).toEqual(Object.keys(coverage.screen_map).sort());
  expect(inventory("android_probes")).toEqual(Object.keys(coverage.android_probe_map).sort());
  const nativeProbes = readdirSync(resolve(root, "android/app/src/androidTest/java/app/zedone/local")).filter(f => f.endsWith(".kt"));
  expect(nativeProbes.length).toBeGreaterThanOrEqual(4);
});

test("P09 k1 keeps the archived card distribution, edit count and UTF-8 payload", () => {
  const cards = Array.from({ length: 1000 }, (_, i) => sampleCard(i));
  expect(cards.filter(card => card.trash)).toHaveLength(100);
  expect(cards.filter(card => card.edits === 10)).toHaveLength(200);
  expect(cards.filter(card => card.description.split("\n").length === 200)).toHaveLength(100);
  expect(cards.reduce((sum, card) => sum + Buffer.byteLength(card.description), 0)).toBe(4787000);
  expect(new Set(cards.map(card => card.column)).size).toBe(10);
});

test("benchmark summaries reject incomplete observations and retain the measured range", () => {
  expect(summary([12, 1, 8])).toEqual({ min: 1, median: 8, max: 12 });
  expect(summary([2, 4]).median).toBe(3);
  expect(() => summary([])).toThrow();
  expect(() => summary([NaN])).toThrow();
});

test("canonical YAML serializer round-trips all snapshot data shapes", () => {
  const sample = {
    schema_version: 1,
    timestamp: "2026-12-18T15:00:00.000Z",
    empty_str: "",
    bool_like: "true",
    num_like: "42",
    special_key: { "/v1/commands/card.create": "card_create", "--accent": "#315b50" },
    list: ["h1: Пространства", "Переименовать [disabled]", 0, false, null],
    empty_list: [],
    empty_map: {},
    nested_list: [{ a: 1, b: ["x", "y"] }],
  };
  const yaml = toYaml(sample);
  expect(yaml.endsWith("\n")).toBe(true);
  expect(yaml.includes("\r")).toBe(false);
  expect(Bun.YAML.parse(yaml)).toEqual(sample);
});

test("committed live YAML snapshots parse, omit retired web UI states and enforce core invariants", () => {
  expect(existsSync(resolve(root, "impact/ui-states.yaml"))).toBe(false);
  const quality = Bun.YAML.parse(readFileSync(resolve(root, "impact/quality.yaml"), "utf8"));
  expect(quality.schema_version).toBe(1);
  expect(quality.workspace.unsafe_code_lint).toBe("forbid");
  expect(quality.policies.comment_violations).toBe(0);
  expect(quality.api.command_count).toBe(Object.keys(quality.api.commands).length);
  expect(quality.api.schema_count).toBe(quality.api.schemas.length);
  expect(quality.policies.third_party_components.total).toBeGreaterThan(0);
  expect(quality.policies.third_party_components.npm).toBe(0);
  expect(quality.policies.third_party_components.maven).toBe(0);

  const perf = Bun.YAML.parse(readFileSync(resolve(root, "impact/perf-counters.yaml"), "utf8"));
  expect(perf.schema_version).toBe(1);
  expect(perf.operations.card_list.sqlite_row_writes).toBe(0);
  expect(perf.operations.card_list.receipt_rows_added).toBe(0);
  expect(perf.operations.card_search.sqlite_row_writes).toBe(0);
  expect(perf.operations.card_search.receipt_rows_added).toBe(0);
  expect(perf.operations.space_export.sqlite_row_writes).toBe(0);
  expect(perf.operations.space_export.receipt_rows_added).toBe(0);
  expect(perf.totals_after_workload.sqlite_bytes).toBe(
    perf.totals_after_workload.sqlite_page_size * perf.totals_after_workload.sqlite_pages,
  );

  const nativeUi = Bun.YAML.parse(readFileSync(resolve(root, "impact/native-ui.yaml"), "utf8"));
  expect(nativeUi.schema_version).toBe(1);
  for (const screen of [
    "spaces_list",
    "board",
    "board_scale_125",
    "card_editor",
    "card_editor_preview",
    "connections",
    "search",
    "settings",
    "tags",
    "trash",
  ]) {
    expect(nativeUi.screens[screen].desktop).toBeDefined();
    expect(nativeUi.screens[screen].touch).toBeDefined();
  }
  expect(nativeUi.screens.card_editor_preview.desktop.buttons).toContain("Открыть ссылку: Документация");
  expect(nativeUi.screens.card_editor_preview.desktop.buttons.some(b => b.includes("Блок"))).toBe(false);
  expect(nativeUi.screens.connections.desktop.buttons).toContain("Устройства и сопряжение");
  expect(nativeUi.screens.settings.desktop.buttons).toContain("Резервные копии и восстановление");
  expect(nativeUi.screens.board_scale_125.desktop.font_scale_pct).toBe(125);
  expect(nativeUi.screens.board_scale_125.touch.font_scale_pct).toBe(125);
  for (const profile of ["desktop", "touch"]) {
    const k1 = nativeUi.k1_virtualization[profile];
    expect(k1.total_columns).toBe(10);
    expect(k1.total_cards).toBe(900);
    expect(k1.offscreen_columns_skipped).toBeGreaterThanOrEqual(5);
    expect(k1.offscreen_cards_skipped).toBeGreaterThanOrEqual(850);
    expect(k1.idle_frame_emitted).toBe(false);
  }
});

test("native UI Impact check verifies two-run determinism and reports drift", async () => {
  const committed = readFileSync(resolve(root, "impact/native-ui.yaml"), "utf8").replace(/\r+\n/g, "\n");
  const parsed = Bun.YAML.parse(committed);
  let calls = 0;
  await verifySnapshots(root, ["native-ui"], {
    update: false,
    producers: {
      "native-ui": () => {
        calls++;
        return structuredClone(parsed);
      },
    },
  });
  expect(calls).toBe(2);

  let nonDeterministicCalls = 0;
  await expect(
    verifySnapshots(root, ["native-ui"], {
      update: false,
      producers: {
        "native-ui": () => {
          nonDeterministicCalls++;
          const copy = structuredClone(parsed);
          if (nonDeterministicCalls === 2) copy.k1_virtualization.desktop.idle_frame_emitted = true;
          return copy;
        },
      },
    }),
  ).rejects.toThrow("Non-deterministic Impact snapshot output for native-ui");

  const mutated = committed.replace("idle_frame_emitted: false", "idle_frame_emitted: true");
  const diff = formatYamlDiff("impact/native-ui.yaml", mutated, committed);
  expect(diff).toContain("Impact snapshot drift detected in impact/native-ui.yaml");
  expect(diff).toContain("idle_frame_emitted: false");
});

test("API surface drift fails quality impact check and recovers reversibly after update", async () => {
  const temp = mkdtempSync(join(tmpdir(), "zedone-impact-quality-"));
  try {
    for (const rel of [
      "Cargo.toml",
      "Cargo.lock",
      "package.json",
      "bun.lock",
      "api/openapi.json",
      "crates/core/Cargo.toml",
      "crates/storage/Cargo.toml",
      "crates/adapters/Cargo.toml",
      "crates/ui/Cargo.toml",
      "shell/Cargo.toml",
      "shell/Cargo.lock",
      "android/app/build.gradle.kts",
      "android/build.gradle.kts",
      "packaging/legal/components.json",
      "packaging/legal/THIRD_PARTY_NOTICES.txt",
    ]) {
      mkdirSync(dirname(join(temp, rel)), { recursive: true });
      cpSync(resolve(root, rel), join(temp, rel));
    }
    for (const dir of [
      "crates/core/src",
      "crates/storage/src",
      "crates/adapters/src",
      "crates/ui/src",
      "shell/src/windows_host",
      "shell/src/android_host",
      "android/app/src/main/java",
      "client",
      "tests",
      "scripts",
    ]) {
      mkdirSync(join(temp, dir), { recursive: true });
    }
    writeFileSync(join(temp, "crates/core/src/lib.rs"), "pub fn ok() {}\n");
    writeFileSync(join(temp, "crates/storage/src/lib.rs"), "pub fn ok() {}\n");
    writeFileSync(join(temp, "crates/adapters/src/lib.rs"), "pub fn ok() {}\n");
    writeFileSync(join(temp, "crates/ui/src/lib.rs"), "pub fn ok() {}\n");
    writeFileSync(join(temp, "client/commands.ts"), "export const ok = true;\n");

    await verifySnapshots(temp, ["quality"], { update: true });
    await verifySnapshots(temp, ["quality"], { update: false });
    const baselineYaml = readFileSync(join(temp, "impact/quality.yaml"), "utf8");

    const apiPath = join(temp, "api/openapi.json");
    const originalApi = readFileSync(apiPath, "utf8");
    const mutated = JSON.parse(originalApi);
    mutated.paths["/v1/commands/synthetic.probe"] = { post: { operationId: "synthetic_probe" } };
    writeFileSync(apiPath, JSON.stringify(mutated));

    await expect(verifySnapshots(temp, ["quality"], { update: false })).rejects.toThrow("synthetic.probe");

    await verifySnapshots(temp, ["quality"], { update: true });
    await verifySnapshots(temp, ["quality"], { update: false });
    expect(readFileSync(join(temp, "impact/quality.yaml"), "utf8")).toContain("synthetic.probe");

    writeFileSync(apiPath, originalApi);
    await verifySnapshots(temp, ["quality"], { update: true });
    expect(readFileSync(join(temp, "impact/quality.yaml"), "utf8")).toBe(baselineYaml);
  } finally {
    rmSync(temp, { recursive: true, force: true });
  }
});

test("SQL counter and native UI state drift produce exact diffs", () => {
  const perfBaseline = readFileSync(resolve(root, "impact/perf-counters.yaml"), "utf8");
  const perfMutated = perfBaseline.replace("sqlite_row_writes: 0", "sqlite_row_writes: 1");
  const perfDiff = formatYamlDiff("impact/perf-counters.yaml", perfBaseline, perfMutated);
  expect(perfDiff).toContain("- L");
  expect(perfDiff).toContain("sqlite_row_writes: 1");

  const uiBaseline = readFileSync(resolve(root, "impact/native-ui.yaml"), "utf8");
  const uiMutated = uiBaseline.replace("- Создать колонку", "- Новая кнопка");
  const uiDiff = formatYamlDiff("impact/native-ui.yaml", uiBaseline, uiMutated);
  expect(uiDiff).toContain("Создать колонку");
  expect(uiDiff).toContain("Новая кнопка");
});

test("benchmark comparison computes exact deltas and rejects outputs outside .reports/", () => {
  const cmp = compareBenchmarks(
    {
      environment: { git_sha: "aaaa1111" },
      storage_timings_ms: { workload_total_ms: 200, card_list_200_ms: 10 },
      native_ui_timings_ms: { snapshot_probe_ms: 1000 },
    },
    {
      environment: { git_sha: "bbbb2222" },
      storage_timings_ms: { workload_total_ms: 150, card_list_200_ms: 12 },
      native_ui_timings_ms: { snapshot_probe_ms: 800 },
    },
  );
  expect(cmp.baseline_git_sha).toBe("aaaa1111");
  expect(cmp.current_git_sha).toBe("bbbb2222");
  expect(cmp.storage_timings_ms.workload_total_ms).toEqual({ before: 200, after: 150, delta: -50, delta_pct: -25 });
  expect(cmp.storage_timings_ms.card_list_200_ms).toEqual({ before: 10, after: 12, delta: 2, delta_pct: 20 });
  expect(cmp.native_ui_timings_ms.snapshot_probe_ms).toEqual({ before: 1000, after: 800, delta: -200, delta_pct: -20 });
  expect(() => runBenchmark(root, { output: "impact/forbidden.yaml" })).toThrow(".reports/");
});

test("core and native impact scopes partition all axes without overlap and match probe targets", () => {
  const core = resolveImpactAxes("core");
  const native = resolveImpactAxes("native");
  const all = resolveImpactAxes("all");

  expect(core).toEqual(["quality", "perf-counters"]);
  expect(native).toEqual(["native-ui"]);
  expect(all).toEqual(["quality", "perf-counters", "native-ui"]);
  expect(core.filter(axis => native.includes(axis))).toEqual([]);
  expect([...core, ...native].sort()).toEqual([...all].sort());
  expect(() => resolveImpactAxes("unknown")).toThrow("Unknown impact scope");

  expect(parseImpactArgs(["--check"])).toEqual({ mode: "--check", scope: "all", output: null, compare: null });
  expect(parseImpactArgs(["--check", "--core"])).toEqual({ mode: "--check", scope: "core", output: null, compare: null });
  expect(parseImpactArgs(["--update", "--native"])).toEqual({ mode: "--update", scope: "native", output: null, compare: null });
  expect(parseImpactArgs(["--bench", "--output", ".reports/a.yaml", "--compare", ".reports/b.yaml"])).toEqual({
    mode: "--bench",
    scope: "all",
    output: ".reports/a.yaml",
    compare: ".reports/b.yaml",
  });
  for (const invalid of [
    [],
    ["--check", "--update"],
    ["--check", "--core", "--native"],
    ["--update", "--native", "--core"],
    ["--bench", "--core"],
    ["--bench", "--native"],
    ["--check", "--output", ".reports/a.yaml"],
    ["--update", "--compare", ".reports/b.yaml"],
    ["--check", "--unknown"],
  ]) {
    expect(() => parseImpactArgs(invalid)).toThrow();
  }

  const perfProbe = buildCargoProbeCommand("perf-counters");
  expect(perfProbe.command).toContain("--workspace");
  expect(perfProbe.command).toContain("--all-features");
  expect(perfProbe.command).toContain("impact_counters::emit_impact_counters_json");

  const benchProbe = buildCargoProbeCommand("storage-bench");
  expect(benchProbe.command).toContain("--workspace");
  expect(benchProbe.command).toContain("--all-features");
  expect(benchProbe.command).toContain("impact_counters::emit_impact_bench_json");

  const nativeProbe = buildCargoProbeCommand("native-ui");
  expect(nativeProbe.command).toContain("-p");
  expect(nativeProbe.command).toContain("zedone-ui");
  expect(nativeProbe.command).toContain("--test");
  expect(nativeProbe.command).toContain("workspace_flows");
  expect(nativeProbe.command).not.toContain("--workspace");
  expect(nativeProbe.command).not.toContain("--all-features");
  expect(nativeProbe.command).toContain("emit_native_ui_impact_json");
  expect(() => buildCargoProbeCommand("unknown")).toThrow("Unknown Rust impact probe");

  const nativeImpactScenario = nativeScenarios.find(item => item.id === "native-impact-snapshot");
  expect(nativeImpactScenario).toBeDefined();
  expect(nativeImpactScenario.args).toEqual(["scripts/impact.mjs", "--check", "--native"]);
});
