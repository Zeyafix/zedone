import { test, expect } from "bun:test";
import { existsSync, readFileSync } from "node:fs";
import { resolve } from "node:path";
import {
  buildCommandForScenario,
  failureProbes,
  formatFailureDiagnostic,
  nativeScenarios,
  redactSecrets,
  resolveNativeScenarios,
  runNativeScenario,
  runNativeSuite,
} from "../scripts/check-native-ui.mjs";

const root = resolve(import.meta.dir, "..");

test("migration scenario map resolves every #219 workflow to real native tests or explicit web-only retirement", () => {
  const coverage = Bun.YAML.parse(readFileSync(resolve(root, "tests/fixtures/migration-coverage.yaml"), "utf8"));
  const nativeUi = Bun.YAML.parse(readFileSync(resolve(root, "impact/native-ui.yaml"), "utf8"));
  const knownScenarios = new Set(nativeScenarios.map(item => item.id));

  const legacyIds = [...new Set(Object.values(coverage.flows).flatMap(flow => flow.ui_scripts))].sort();
  expect(Object.keys(coverage.scenario_map).sort()).toEqual(legacyIds);

  for (const [id, entry] of Object.entries(coverage.scenario_map)) {
    expect(["replaced", "retired_web_only"]).toContain(entry.status);
    if (entry.status === "replaced") {
      expect(entry.scenarios.length).toBeGreaterThan(0);
      for (const scenarioId of entry.scenarios) {
        expect(knownScenarios.has(scenarioId)).toBe(true);
      }
      expect(entry.native_tests.length).toBeGreaterThan(0);
      for (const ref of entry.native_tests) {
        const [filePath, symbol] = ref.split("::");
        const full = resolve(root, filePath);
        expect(existsSync(full)).toBe(true);
        if (symbol) {
          const text = readFileSync(full, "utf8");
          expect(text).toContain(`fn ${symbol}`);
        }
      }
    } else {
      expect(typeof entry.rationale).toBe("string");
      expect(entry.rationale.trim().length).toBeGreaterThan(10);
      expect(entry.replaced_by_scenarios.length).toBeGreaterThan(0);
      for (const scenarioId of entry.replaced_by_scenarios) {
        expect(knownScenarios.has(scenarioId)).toBe(true);
      }
    }
    expect(id.length).toBeGreaterThan(0);
  }

  for (const [legacyScreen, nativeScreens] of Object.entries(coverage.screen_map)) {
    expect(legacyScreen.length).toBeGreaterThan(0);
    expect(nativeScreens.length).toBeGreaterThan(0);
    for (const target of nativeScreens) {
      expect(nativeUi.screens[target]).toBeDefined();
      expect(nativeUi.screens[target].desktop).toBeDefined();
      expect(nativeUi.screens[target].touch).toBeDefined();
    }
  }

  for (const [legacyProbe, nativeProbePath] of Object.entries(coverage.android_probe_map)) {
    expect(legacyProbe.length).toBeGreaterThan(0);
    expect(existsSync(resolve(root, nativeProbePath))).toBe(true);
  }
});

test("native scenario resolver supports targeted single runs, platform suites and rejects unknown inputs", () => {
  const single = resolveNativeScenarios({ scenarios: ["workflow-guards"] });
  expect(single.map(item => item.id)).toEqual(["workflow-guards"]);

  const deduped = resolveNativeScenarios({ scenarios: ["workspace-crud", "workspace-crud"] });
  expect(deduped).toHaveLength(1);

  expect(() => resolveNativeScenarios({ suite: "shared", scenarios: ["workflow-guards"] })).toThrow();
  expect(() => resolveNativeScenarios({ scenarios: ["nonexistent-scenario"] })).toThrow("Unknown native UI scenario");
  expect(() => resolveNativeScenarios({ suite: "unknown-suite" })).toThrow("Unknown native UI suite");

  const winHost = resolveNativeScenarios({ suite: "host", platform: "win32" });
  const linuxHost = resolveNativeScenarios({ suite: "host", platform: "linux" });
  expect(winHost.some(item => item.suite === "windows")).toBe(true);
  expect(linuxHost.some(item => item.suite === "windows")).toBe(false);
  expect(linuxHost.some(item => item.suite === "shared")).toBe(true);
  expect(linuxHost.some(item => item.suite === "impact")).toBe(true);
  expect(resolveNativeScenarios({ suite: "all" })).toHaveLength(nativeScenarios.length);

  const impactScenario = nativeScenarios.find(item => item.id === "native-impact-snapshot");
  expect(buildCommandForScenario(impactScenario)).toEqual([process.execPath, "scripts/impact.mjs", "--check", "--native"]);
});

test("diagnostics redact bearer tokens and 64-hex secrets and Android checks refuse physical devices", () => {
  const secretHex = "a1b2c3d4".repeat(8);
  const redacted = redactSecrets(`Authorization: Bearer secret-token-123 key=${secretHex}`);
  expect(redacted).not.toContain("secret-token-123");
  expect(redacted).not.toContain(secretHex);
  expect(redacted).toContain("Bearer [REDACTED]");
  expect(redacted).toContain("[REDACTED_HEX]");

  const sample = nativeScenarios[0];
  const diag = formatFailureDiagnostic(sample, {
    exitCode: 101,
    signalCode: null,
    elapsedMs: 42,
    output: `panic with Bearer top-secret and ${secretHex}`,
  });
  expect(diag).toContain(`Native UI scenario failed: ${sample.id}`);
  expect(diag).toContain("exit_code: 101");
  expect(diag).not.toContain("top-secret");
  expect(diag).not.toContain(secretHex);

  const androidScenario = nativeScenarios.find(item => item.suite === "android");
  expect(() =>
    buildCommandForScenario(androidScenario, { env: { ANDROID_HOME: "/sdk", ANDROID_SERIAL: "RF8R41PH53X" } }),
  ).toThrow("Explicit Android emulator serial");
  expect(() =>
    runNativeScenario(androidScenario, {
      env: { ANDROID_HOME: "/sdk", ANDROID_SERIAL: "emulator-5554" },
      spawn: () => ({ exitCode: 0, stdout: Buffer.from("0\n"), stderr: Buffer.alloc(0) }),
    }),
  ).toThrow("Refusing non-emulator Android device");

  const missingMarker = runNativeScenario(androidScenario, {
    env: { ANDROID_HOME: "/sdk", ANDROID_SERIAL: "emulator-5554" },
    spawn: args => {
      if (args.includes("getprop")) return { exitCode: 0, stdout: Buffer.from("1\n"), stderr: Buffer.alloc(0) };
      return { exitCode: 0, stdout: Buffer.from("INSTRUMENTATION_RESULT: zedone_secrets=failed\n"), stderr: Buffer.alloc(0) };
    },
  });
  expect(missingMarker.passed).toBe(false);
  expect(missingMarker.diagnostic).toContain("zedone_secrets=failed");

  const suiteRun = runNativeSuite([nativeScenarios[0], nativeScenarios[1]], {
    spawn: () => ({ exitCode: 1, stdout: Buffer.alloc(0), stderr: Buffer.from("synthetic error") }),
    failFast: true,
  });
  expect(suiteRun.passed).toBe(false);
  expect(suiteRun.total).toBe(1);
  expect(suiteRun.failed).toBe(1);

  const shared = resolveNativeScenarios({ suite: "shared" });
  const batchedCalls = [];
  const batchedPass = runNativeSuite(shared, {
    spawn: command => {
      batchedCalls.push(command);
      const sep = command.indexOf("--");
      const filters = sep >= 0 ? command.slice(sep + 1).filter(arg => !arg.startsWith("--")) : [];
      const stdout = filters.length
        ? filters.map(name => `test ${name.endsWith("::") ? `${name}guard_ok` : name} ... ok`).join("\n") + "\n"
        : "test unit_ok ... ok\n";
      return { exitCode: 0, stdout: Buffer.from(stdout), stderr: Buffer.alloc(0) };
    },
  });
  expect(batchedPass.passed).toBe(true);
  expect(batchedPass.total).toBe(shared.length);
  expect(batchedCalls).toHaveLength(3);

  const windowsScenarios = resolveNativeScenarios({ suite: "windows" });
  const batchedMissing = runNativeSuite(windowsScenarios, {
    spawn: command => {
      expect(command).toContain("--test-threads=1");
      expect(command).toContain("--exact");
      return {
        exitCode: 0,
        stdout: Buffer.from("test native_windows_host_lifecycle_tray_focus_keyboard_uia_resize_dpi_and_agent_sync ... ok\n"),
        stderr: Buffer.alloc(0),
      };
    },
  });
  expect(batchedMissing.passed).toBe(false);
  expect(batchedMissing.failed).toBe(windowsScenarios.length - 1);
});

test("native runner demonstrates clear diagnostic failures for broken inverse action, missing accessible control and command mismatch", () => {
  for (const [probeKey, probe] of Object.entries(failureProbes)) {
    const result = Bun.spawnSync(
      [process.execPath, resolve(root, "scripts/check-native-ui.mjs"), "--probe-failure", probeKey, "--json"],
      { cwd: root, env: { ...process.env, CARGO_TARGET_DIR: resolve(root, "target") }, stdout: "pipe", stderr: "pipe" },
    );
    expect(result.exitCode).toBe(1);
    const parsed = JSON.parse(result.stdout.toString());
    expect(parsed.passed).toBe(false);
    expect(parsed.id).toBe(probe.id);
    expect(parsed.diagnostic).toContain(probe.expectedDiagnostic);
  }
}, 120_000);
