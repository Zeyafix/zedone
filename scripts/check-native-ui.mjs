import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { pathToFileURL } from "node:url";
import { parseArgs } from "node:util";

const defaultRoot = resolve(import.meta.dir, "..");
const versions = JSON.parse(readFileSync(resolve(defaultRoot, "scripts/environment-versions.json"), "utf8"));

export const nativeScenarios = Object.freeze([
  {
    id: "workspace-crud",
    suite: "shared",
    flow: "spaces",
    kind: "cargo-test",
    args: ["test", "-p", "zedone-ui", "--test", "workspace_flows", "everyday_workspace_crud_tags_search_history_trash_and_warnings", "--locked", "--offline", "--", "--exact"],
  },
  {
    id: "editor-drafts-markdown",
    suite: "shared",
    flow: "editor",
    kind: "cargo-test",
    args: ["test", "-p", "zedone-ui", "--test", "workspace_flows", "editor_failure_preservation_stale_comparison_draft_recovery_and_markdown_links", "--locked", "--offline", "--", "--exact"],
  },
  {
    id: "virtualization-focus",
    suite: "shared",
    flow: "spaces",
    kind: "cargo-test",
    args: ["test", "-p", "zedone-ui", "--test", "workspace_flows", "narrow_layout_font_scaling_focus_scroll_and_k1_virtualization", "--locked", "--offline", "--", "--exact"],
  },
  {
    id: "access-keys",
    suite: "shared",
    flow: "access_sync",
    kind: "cargo-test",
    args: ["test", "-p", "zedone-ui", "--test", "connections", "scoped_key_rotation_revocation_and_stale_actions_match_agent_authorization", "--locked", "--offline", "--", "--exact"],
  },
  {
    id: "pairing-exchange",
    suite: "shared",
    flow: "access_sync",
    kind: "cargo-test",
    args: ["test", "-p", "zedone-ui", "--test", "connections", "manual_cancel_qr_repair_bidirectional_exchange_and_conflict_decisions", "--locked", "--offline", "--", "--exact"],
  },
  {
    id: "sync-conflicts",
    suite: "shared",
    flow: "access_sync",
    kind: "cargo-test",
    args: ["test", "-p", "zedone-ui", "--test", "connections", "concurrent_order_placement_deletion_text_and_tag_choices_survive_reopen", "--locked", "--offline", "--", "--exact"],
  },
  {
    id: "expired-access",
    suite: "shared",
    flow: "access_sync",
    kind: "cargo-test",
    args: ["test", "-p", "zedone-ui", "--test", "connections", "expired_administrator_cannot_manage_devices_or_access_from_ui_or_wire", "--locked", "--offline", "--", "--exact"],
  },
  {
    id: "keyboard-back-focus",
    suite: "shared",
    flow: "shell",
    kind: "cargo-test",
    args: ["test", "-p", "zedone-ui", "--test", "connections", "keyboard_reaches_offscreen_actions_and_back_restores_board", "--locked", "--offline", "--", "--exact"],
  },
  {
    id: "missing-recovery",
    suite: "shared",
    flow: "recovery",
    kind: "cargo-test",
    args: ["test", "-p", "zedone-ui", "--test", "workspace_flows", "missing_recovery_preserves_identity_and_rejects_corruption_duplicate_and_stale_confirmation", "--locked", "--offline", "--", "--exact"],
  },
  {
    id: "updates-licenses-offline",
    suite: "shared",
    flow: "administration",
    kind: "cargo-test",
    args: ["test", "-p", "zedone-ui", "--test", "workspace_flows", "settings_read_authoritative_update_channel_and_offline_failure_without_network", "--locked", "--offline", "--", "--exact"],
  },
  {
    id: "daily-backups",
    suite: "shared",
    flow: "recovery",
    kind: "cargo-test",
    args: ["test", "-p", "zedone-ui", "--test", "workspace_flows", "daily_backup_cancellation_and_deletion_are_visible_in_command_api", "--locked", "--offline", "--", "--exact"],
  },
  {
    id: "backup-folders-catalog",
    suite: "shared",
    flow: "recovery",
    kind: "cargo-test",
    args: ["test", "-p", "zedone-ui", "--test", "workspace_flows", "registering_a_folder_requires_a_separate_move_and_catalog_export_keeps_the_archive", "--locked", "--offline", "--", "--exact"],
  },
  {
    id: "backup-folder-retry",
    suite: "shared",
    flow: "recovery",
    kind: "cargo-test",
    args: ["test", "-p", "zedone-ui", "--test", "workspace_flows", "catalog_retries_missing_folder_without_moving_backups", "--locked", "--offline", "--", "--exact"],
  },
  {
    id: "update-channels",
    suite: "shared",
    flow: "administration",
    kind: "cargo-test",
    args: ["test", "-p", "zedone-ui", "--test", "workspace_flows", "cached_releases_follow_the_channel_selected_in_settings_and_the_command_api", "--locked", "--offline", "--", "--exact"],
  },
  {
    id: "historical-large-archives",
    suite: "shared",
    flow: "recovery",
    kind: "cargo-test",
    args: ["test", "-p", "zedone-ui", "--test", "workspace_flows", "historical_fixtures_and_large_archives_preserve_spaces_and_agree_with_command_api", "--locked", "--offline", "--", "--exact"],
  },
  {
    id: "workflow-guards",
    suite: "shared",
    flow: "shell",
    kind: "cargo-test",
    args: ["test", "-p", "zedone-ui", "--test", "workspace_flows", "workflow_guards::", "--locked", "--offline"],
  },
  {
    id: "qr-and-markdown-units",
    suite: "shared",
    flow: "access_sync",
    kind: "cargo-test",
    args: ["test", "-p", "zedone-ui", "--lib", "--locked", "--offline"],
  },
  {
    id: "system-theme",
    suite: "shared",
    flow: "shell",
    kind: "cargo-test",
    args: ["test", "-p", "zedone-ui", "--test", "workspace_flows", "system_theme_default_live_updates_manual_override_and_return_to_system", "--locked", "--offline", "--", "--exact"],
  },
  {
    id: "in-app-updates",
    suite: "shared",
    flow: "administration",
    kind: "cargo-test",
    args: ["test", "-p", "zedone-ui", "--test", "workspace_flows", "in_app_update_download_cancel_tamper_error_and_install_controls_match_command_api", "--locked", "--offline", "--", "--exact"],
  },
  {
    id: "windows-lifecycle-uia",
    suite: "windows",
    flow: "shell",
    kind: "cargo-test",
    args: ["test", "--manifest-path", "shell/Cargo.toml", "--test", "windows_host", "native_windows_host_lifecycle_tray_focus_keyboard_uia_resize_dpi_and_agent_sync", "--locked", "--offline", "--", "--exact"],
  },
  {
    id: "windows-desktop-cli",
    suite: "windows",
    flow: "shell",
    kind: "cargo-test",
    args: ["test", "--manifest-path", "shell/Cargo.toml", "--test", "windows_host", "desktop_binary_second_launch_no_browser_agent_endpoints_and_clean_shutdown", "--locked", "--offline", "--", "--exact"],
  },
  {
    id: "windows-dialogs-secrets",
    suite: "windows",
    flow: "recovery",
    kind: "cargo-test",
    args: ["test", "--manifest-path", "shell/Cargo.toml", "--test", "windows_host", "native_com_dialogs_persisted_backup_paths_secrets_and_restart_discovery", "--locked", "--offline", "--", "--exact"],
  },
  {
    id: "windows-219-workloads",
    suite: "windows",
    flow: "spaces",
    kind: "cargo-test",
    args: ["test", "--manifest-path", "shell/Cargo.toml", "--test", "windows_host", "native_windows_219_scenarios_virtualization_and_agent_parity", "--locked", "--offline", "--", "--exact"],
  },
  {
    id: "windows-setup-cleanup",
    suite: "windows",
    flow: "administration",
    kind: "cargo-test",
    args: ["test", "--manifest-path", "shell/Cargo.toml", "--test", "windows_host", "native_setup_maintenance_retry_and_cancelled_cleanup_keep_the_same_installation", "--locked", "--offline", "--", "--exact"],
  },
  {
    id: "windows-full-recovery",
    suite: "windows",
    flow: "administration",
    kind: "cargo-test",
    args: ["test", "--manifest-path", "shell/Cargo.toml", "--test", "windows_host", "interrupted_full_recovery_and_rollback_wait_for_owner_after_restart", "--locked", "--offline", "--", "--exact"],
  },
  {
    id: "windows-system-theme",
    suite: "windows",
    flow: "shell",
    kind: "cargo-test",
    args: ["test", "--manifest-path", "shell/Cargo.toml", "--test", "windows_host", "windows_host_follows_system_theme_and_preserves_manual_override", "--locked", "--offline", "--", "--exact"],
  },
  {
    id: "windows-update-handoff",
    suite: "windows",
    flow: "administration",
    kind: "cargo-test",
    args: ["test", "--manifest-path", "shell/Cargo.toml", "--test", "windows_host", "windows_update_staging_validation_rejects_tampered_and_cross_channel_installers", "--locked", "--offline", "--", "--exact"],
  },
  {
    id: "android-secrets-lifecycle",
    suite: "android",
    flow: "access_sync",
    kind: "android-instrument",
    instrumentationArgs: [],
    expectedMarkers: ["INSTRUMENTATION_RESULT: zedone_secrets=passed", "INSTRUMENTATION_RESULT: zedone_lifecycle=passed", "INSTRUMENTATION_CODE: -1"],
  },
  {
    id: "android-snapshot-streams",
    suite: "android",
    flow: "recovery",
    kind: "android-instrument",
    instrumentationArgs: ["-e", "snapshot_streams", "true"],
    expectedMarkers: ["INSTRUMENTATION_RESULT: zedone_snapshot_streams=passed", "INSTRUMENTATION_CODE: -1"],
  },
  {
    id: "android-backup-trees",
    suite: "android",
    flow: "recovery",
    kind: "android-instrument",
    instrumentationArgs: ["-e", "backup_trees_probe", "true"],
    expectedMarkers: ["INSTRUMENTATION_RESULT: zedone_backup_trees=passed", "INSTRUMENTATION_CODE: -1"],
  },
  {
    id: "android-native-host",
    suite: "android",
    flow: "shell",
    kind: "android-instrument",
    instrumentationArgs: ["-e", "native_host_probe", "true"],
    expectedMarkers: ["INSTRUMENTATION_RESULT: zedone_native_host=passed", "INSTRUMENTATION_CODE: -1"],
  },
  {
    id: "native-impact-snapshot",
    suite: "impact",
    flow: "shell",
    kind: "impact-check",
    args: ["scripts/impact.mjs", "--check", "--native"],
  },
]);

export const failureProbes = Object.freeze({
  "broken-inverse": {
    id: "probe:broken-inverse",
    suite: "shared",
    flow: "shell",
    kind: "cargo-test",
    expectedDiagnostic: "broken inverse action",
    args: ["test", "-p", "zedone-ui", "--test", "workspace_flows", "workflow_guards::probe_broken_inverse_action_fails", "--locked", "--offline", "--", "--ignored", "--exact", "--nocapture"],
  },
  "missing-control": {
    id: "probe:missing-control",
    suite: "shared",
    flow: "shell",
    kind: "cargo-test",
    expectedDiagnostic: "missing accessible control",
    args: ["test", "-p", "zedone-ui", "--test", "workspace_flows", "workflow_guards::probe_missing_accessible_control_fails", "--locked", "--offline", "--", "--ignored", "--exact", "--nocapture"],
  },
  "command-mismatch": {
    id: "probe:command-mismatch",
    suite: "shared",
    flow: "shell",
    kind: "cargo-test",
    expectedDiagnostic: "command mismatch",
    args: ["test", "-p", "zedone-ui", "--test", "workspace_flows", "workflow_guards::probe_command_mismatch_fails", "--locked", "--offline", "--", "--ignored", "--exact", "--nocapture"],
  },
});

export function redactSecrets(text) {
  return String(text || "")
    .replace(/Bearer\s+[A-Za-z0-9._-]+/gi, "Bearer [REDACTED]")
    .replace(/\b[0-9a-f]{64}\b/gi, "[REDACTED_HEX]");
}

export function resolveNativeScenarios({ suite = null, scenarios = [], platform = process.platform } = {}) {
  const byId = new Map(nativeScenarios.map(item => [item.id, item]));
  if (scenarios.length > 0) {
    assert.equal(suite, null, "Specify either --suite or --scenario, not both");
    const unique = [];
    for (const id of scenarios) {
      assert.ok(byId.has(id), `Unknown native UI scenario: ${id}`);
      const item = byId.get(id);
      if (!unique.includes(item)) unique.push(item);
    }
    return unique;
  }
  const selectedSuite = suite || "host";
  if (selectedSuite === "host") {
    return nativeScenarios.filter(item =>
      item.suite === "shared" || item.suite === "impact" || (platform === "win32" && item.suite === "windows"),
    );
  }
  if (selectedSuite === "all") {
    return [...nativeScenarios];
  }
  assert.ok(["shared", "windows", "android", "impact"].includes(selectedSuite), `Unknown native UI suite: ${selectedSuite}`);
  return nativeScenarios.filter(item => item.suite === selectedSuite);
}

export function formatFailureDiagnostic(scenario, { exitCode, signalCode, elapsedMs, output }) {
  const cleaned = redactSecrets(output).trim().split(/\r?\n/).filter(Boolean).slice(-25).join("\n");
  return [
    `Native UI scenario failed: ${scenario.id}`,
    `  suite: ${scenario.suite}`,
    `  flow: ${scenario.flow}`,
    `  runner: ${scenario.kind}`,
    `  exit_code: ${exitCode ?? "null"}`,
    ...(signalCode ? [`  signal: ${signalCode}`] : []),
    `  elapsed_ms: ${elapsedMs}`,
    ...(cleaned ? ["  diagnostic:", ...cleaned.split("\n").map(line => `    ${line}`)] : []),
  ].join("\n");
}

function defaultSpawn(command, options) {
  return Bun.spawnSync(command, options);
}

export function buildCommandForScenario(scenario, { root = defaultRoot, env = process.env, platform = process.platform, androidSerial = null } = {}) {
  const suffix = platform === "win32" ? ".exe" : "";
  if (scenario.kind === "cargo-test") {
    return ["cargo", `+${versions.rust}`, ...scenario.args];
  }
  if (scenario.kind === "impact-check") {
    return [process.execPath, ...scenario.args];
  }
  if (scenario.kind === "android-instrument") {
    const serial = androidSerial || env.ANDROID_SERIAL;
    assert.match(serial || "", /^emulator-\d+$/, "Explicit Android emulator serial (emulator-<port>) required");
    assert.ok(env.ANDROID_HOME, "ANDROID_HOME required for Android native UI scenarios");
    const adb = resolve(env.ANDROID_HOME, `platform-tools/adb${suffix}`);
    return [
      adb,
      "-s",
      serial,
      "shell",
      "am",
      "instrument",
      "-w",
      ...scenario.instrumentationArgs,
      "app.zedone.local.test/app.zedone.local.SecretStoreInstrumentation",
    ];
  }
  throw new Error(`Unsupported scenario kind: ${scenario.kind}`);
}

export function runNativeScenario(scenario, { root = defaultRoot, env = process.env, platform = process.platform, androidSerial = null, spawn = defaultSpawn } = {}) {
  const runEnv = { ...env, CARGO_TARGET_DIR: env.CARGO_TARGET_DIR || resolve(root, "target") };
  const suffix = platform === "win32" ? ".exe" : "";
  const started = performance.now();
  if (scenario.kind === "android-instrument") {
    const serial = androidSerial || runEnv.ANDROID_SERIAL;
    assert.match(serial || "", /^emulator-\d+$/, "Explicit Android emulator serial (emulator-<port>) required");
    assert.ok(runEnv.ANDROID_HOME, "ANDROID_HOME required for Android native UI scenarios");
    const adb = resolve(runEnv.ANDROID_HOME, `platform-tools/adb${suffix}`);
    const qemu = spawn([adb, "-s", serial, "shell", "getprop", "ro.kernel.qemu"], { cwd: root, env: runEnv, stdin: "ignore", stdout: "pipe", stderr: "pipe" });
    assert.equal(qemu.exitCode, 0, "Failed to query Android emulator property");
    assert.equal(qemu.stdout.toString().trim(), "1", "Refusing non-emulator Android device");
  }
  const command = buildCommandForScenario(scenario, { root, env: runEnv, platform, androidSerial });
  const result = spawn(command, { cwd: root, env: runEnv, stdin: "ignore", stdout: "pipe", stderr: "pipe" });
  const elapsedMs = Math.round((performance.now() - started) * 100) / 100;
  const combined = `${result.stdout?.toString() || ""}\n${result.stderr?.toString() || ""}`;
  let passed = !result.signalCode && result.exitCode === 0;
  if (passed && scenario.expectedMarkers) {
    passed = scenario.expectedMarkers.every(marker => combined.includes(marker));
  }
  const outcome = {
    id: scenario.id,
    suite: scenario.suite,
    flow: scenario.flow,
    kind: scenario.kind,
    passed,
    exitCode: result.exitCode,
    signalCode: result.signalCode || null,
    elapsedMs,
    diagnostic: passed ? null : formatFailureDiagnostic(scenario, { exitCode: result.exitCode, signalCode: result.signalCode, elapsedMs, output: combined }),
  };
  return outcome;
}

export function parseCargoTestScenario(scenario) {
  if (scenario.kind !== "cargo-test") return null;
  const sep = scenario.args.indexOf("--");
  const before = sep >= 0 ? scenario.args.slice(0, sep) : scenario.args;
  const after = sep >= 0 ? scenario.args.slice(sep + 1) : [];
  const flags = [];
  const positionals = [];
  for (let i = 0; i < before.length; i++) {
    const arg = before[i];
    if (i === 0 && arg === "test") continue;
    if (arg === "--locked" || arg === "--offline") continue;
    if (arg === "-p" || arg === "--manifest-path" || arg === "--test") {
      if (i + 1 >= before.length) return null;
      flags.push(arg, before[++i]);
    } else if (arg === "--lib") {
      flags.push(arg);
    } else {
      positionals.push(arg);
    }
  }
  if (positionals.length !== 1) return null;
  return {
    groupKey: flags.join("\0"),
    flags,
    filter: positionals[0],
    exact: after.includes("--exact"),
  };
}

export function buildBatchedCargoCommand(entries) {
  assert.ok(entries.length >= 2, "Batched Cargo run requires at least two scenarios");
  const harnessArgs = [];
  if (entries.every(item => item.scenario.suite === "windows")) harnessArgs.push("--test-threads=1");
  if (entries.every(item => item.parsed.exact)) harnessArgs.push("--exact");
  return [
    "cargo",
    `+${versions.rust}`,
    "test",
    ...entries[0].parsed.flags,
    "--locked",
    "--offline",
    "--",
    ...harnessArgs,
    ...entries.map(item => item.parsed.filter),
  ];
}

function runCargoBatch(entries, { root = defaultRoot, env = process.env, spawn = defaultSpawn } = {}) {
  const runEnv = { ...env, CARGO_TARGET_DIR: env.CARGO_TARGET_DIR || resolve(root, "target") };
  const command = buildBatchedCargoCommand(entries);
  const started = performance.now();
  const result = spawn(command, { cwd: root, env: runEnv, stdin: "ignore", stdout: "pipe", stderr: "pipe" });
  const totalElapsedMs = Math.round((performance.now() - started) * 100) / 100;
  const stdout = result.stdout?.toString() || "";
  const stderr = result.stderr?.toString() || "";
  const combined = `${stdout}\n${stderr}`;
  const observed = [...stdout.matchAll(/^test\s+(\S+)\s+\.\.\.\s+(ok|FAILED|ignored)/gm)].map(match => ({
    name: match[1],
    status: match[2],
  }));
  const perScenarioMs = Math.round((totalElapsedMs / entries.length) * 100) / 100;
  return entries.map(({ scenario, parsed }) => {
    const matched = parsed.exact
      ? observed.filter(item => item.name === parsed.filter)
      : observed.filter(item => item.name.startsWith(parsed.filter) && item.status !== "ignored");
    const passed = !result.signalCode && result.exitCode === 0 && matched.length > 0 && matched.every(item => item.status === "ok");
    return {
      id: scenario.id,
      suite: scenario.suite,
      flow: scenario.flow,
      kind: scenario.kind,
      passed,
      exitCode: result.exitCode,
      signalCode: result.signalCode || null,
      elapsedMs: perScenarioMs,
      diagnostic: passed ? null : formatFailureDiagnostic(scenario, { exitCode: result.exitCode, signalCode: result.signalCode, elapsedMs: totalElapsedMs, output: combined }),
    };
  });
}

export function runNativeSuite(scenarios, options = {}) {
  if (options.failFast || options.batch === false || scenarios.length <= 1) {
    const results = [];
    for (const scenario of scenarios) {
      const outcome = runNativeScenario(scenario, options);
      results.push(outcome);
      if (!outcome.passed && options.failFast) break;
    }
    return {
      passed: results.every(item => item.passed),
      total: results.length,
      failed: results.filter(item => !item.passed).length,
      results,
    };
  }
  const groups = new Map();
  const parsedList = scenarios.map((scenario, index) => {
    const parsed = parseCargoTestScenario(scenario);
    if (parsed) {
      if (!groups.has(parsed.groupKey)) groups.set(parsed.groupKey, []);
      groups.get(parsed.groupKey).push({ scenario, parsed, index });
    }
    return { scenario, parsed, index };
  });
  const ordered = new Array(scenarios.length);
  const completedGroups = new Set();
  for (const item of parsedList) {
    const group = item.parsed ? groups.get(item.parsed.groupKey) : null;
    if (group && group.length >= 2) {
      if (completedGroups.has(item.parsed.groupKey)) continue;
      completedGroups.add(item.parsed.groupKey);
      const batchOutcomes = runCargoBatch(group, options);
      for (let i = 0; i < group.length; i++) ordered[group[i].index] = batchOutcomes[i];
    } else {
      ordered[item.index] = runNativeScenario(item.scenario, options);
    }
  }
  return {
    passed: ordered.every(item => item.passed),
    total: ordered.length,
    failed: ordered.filter(item => !item.passed).length,
    results: ordered,
  };
}

async function main() {
  assert.equal(Bun.version, versions.bun, "Use pinned Bun");
  const { values } = parseArgs({
    args: Bun.argv.slice(2),
    options: {
      list: { type: "boolean", default: false },
      json: { type: "boolean", default: false },
      suite: { type: "string" },
      scenario: { type: "string", multiple: true },
      "probe-failure": { type: "string" },
      "android-serial": { type: "string" },
      "install-debug": { type: "boolean", default: false },
      "fail-fast": { type: "boolean", default: false },
    },
    allowPositionals: false,
  });

  if (values.list) {
    const items = nativeScenarios.map(({ id, suite, flow, kind }) => ({ id, suite, flow, kind }));
    if (values.json) console.log(JSON.stringify({ scenarios: items, failure_probes: Object.keys(failureProbes) }, null, 2));
    else {
      for (const item of items) console.log(`${item.id} [${item.suite}] flow=${item.flow} (${item.kind})`);
    }
    return;
  }

  if (values["probe-failure"]) {
    const probe = failureProbes[values["probe-failure"]];
    assert.ok(probe, `Unknown failure probe: ${values["probe-failure"]}`);
    const outcome = runNativeScenario(probe, { androidSerial: values["android-serial"] });
    if (values.json) console.log(JSON.stringify(outcome, null, 2));
    else if (outcome.diagnostic) console.error(outcome.diagnostic);
    process.exit(outcome.passed ? 0 : 1);
  }

  const selected = resolveNativeScenarios({ suite: values.suite || null, scenarios: values.scenario || [] });
  if (values["install-debug"]) {
    const serial = values["android-serial"] || process.env.ANDROID_SERIAL;
    assert.match(serial || "", /^emulator-\d+$/, "Explicit Android emulator serial (emulator-<port>) required");
    assert.ok(process.env.ANDROID_HOME, "ANDROID_HOME required for Android native UI installation");
    const suffix = process.platform === "win32" ? ".exe" : "";
    const adb = resolve(process.env.ANDROID_HOME, `platform-tools/adb${suffix}`);
    const qemu = defaultSpawn([adb, "-s", serial, "shell", "getprop", "ro.kernel.qemu"], { cwd: defaultRoot, env: process.env, stdin: "ignore", stdout: "pipe", stderr: "pipe" });
    assert.equal(qemu.exitCode, 0, "Failed to query Android emulator property");
    assert.equal(qemu.stdout.toString().trim(), "1", "Refusing non-emulator Android device");
    for (const relApk of [
      "android/app/build/outputs/apk/debug/app-debug.apk",
      "android/app/build/outputs/apk/androidTest/debug/app-debug-androidTest.apk",
    ]) {
      const install = defaultSpawn([adb, "-s", serial, "install", "-r", resolve(defaultRoot, relApk)], { cwd: defaultRoot, env: process.env, stdin: "ignore", stdout: "inherit", stderr: "inherit" });
      assert.equal(install.exitCode, 0, `Failed to install ${relApk}`);
    }
  }
  const summary = runNativeSuite(selected, {
    androidSerial: values["android-serial"],
    failFast: values["fail-fast"],
  });
  if (values.json) {
    console.log(JSON.stringify(summary, null, 2));
  } else {
    for (const item of summary.results) {
      if (item.passed) console.log(`PASS ${item.id} [${item.suite}] (${item.elapsedMs} ms)`);
      else console.error(item.diagnostic);
    }
    console.log(`Native UI scenarios: ${summary.total - summary.failed}/${summary.total} passed.`);
  }
  if (!summary.passed) process.exit(1);
}

if (process.argv[1] && import.meta.url === pathToFileURL(resolve(process.argv[1])).href) {
  await main();
}
