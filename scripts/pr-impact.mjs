import assert from "node:assert/strict";
import { appendFileSync, existsSync, mkdirSync, readdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, isAbsolute, join, relative, resolve } from "node:path";
import { pathToFileURL } from "node:url";
import { githubRequest } from "./release-source.mjs";

const defaultRoot = resolve(import.meta.dir, "..");

export const impactCommentMarker = "<!-- zedone-impact-report -->";
export const maxYamlBytes = 512 * 1024;
export const maxCommentChars = 60_000;
const maxListItems = 25;
const maxFixtureFiles = 50;
const maxCommentPages = 10;
const shaPattern = /^[a-f0-9]{40}$/;
const repositoryPattern = /^[A-Za-z0-9_.-]+\/[A-Za-z0-9_.-]+$/;
const fixtureFilePattern = /^[A-Za-z0-9_.-]+\.yaml$/;
const allowedBaseBranches = new Set(["main", "nightly"]);
const trustedBotLogins = new Set(["github-actions[bot]"]);
const readOnlyOperations = new Set(["card_list", "card_search", "space_export"]);
const uiListFields = ["buttons", "headings", "cards", "dialogs", "inputs"];
const uiNumericFields = [
  "font_scale_pct",
  "total_columns",
  "visible_columns",
  "offscreen_columns_skipped",
  "total_cards",
  "visible_cards",
  "offscreen_cards_skipped",
  "draw_commands",
  "semantic_nodes",
];
const uiModuleGroups = [
  ["native_rust_modules", "Native UI Rust"],
  ["windows_host_modules", "Windows host Rust"],
  ["android_host_modules", "Android host Rust"],
  ["android_kotlin_modules", "Android Kotlin"],
  ["client_modules", "Client TS"],
];
const snapshotFiles = [
  ["quality", "impact/quality.yaml"],
  ["perfCounters", "impact/perf-counters.yaml"],
  ["nativeUi", "impact/native-ui.yaml"],
];

function normalizeText(text) {
  return String(text).replace(/\r+\n/g, "\n");
}

function sanitizeText(value, limit = 160) {
  const cleaned = String(value ?? "")
    .replace(/[\x00-\x1f\x7f]+/g, " ")
    .replace(/\s+/g, " ")
    .trim();
  if (cleaned.length <= limit) return cleaned;
  return `${cleaned.slice(0, Math.max(0, limit - 3))}...`;
}

export function escapeMarkdown(value, limit = 160) {
  return sanitizeText(value, limit).replace(/([\\`*_[\]()<>|!#~])/g, "\\$1");
}

export function inlineCode(value, { inTable = false, limit = 160 } = {}) {
  const safe = sanitizeText(value, limit);
  const body = inTable ? safe.replaceAll("|", "\\|") : safe;
  let longestRun = 0;
  for (const match of body.matchAll(/`+/g)) {
    if (match[0].length > longestRun) longestRun = match[0].length;
  }
  const fence = "`".repeat(longestRun + 1);
  const needsPad = body.startsWith("`") || body.endsWith("`") || (body.startsWith(" ") && body.endsWith(" ") && body.trim().length > 0);
  return needsPad ? `${fence} ${body} ${fence}` : `${fence}${body}${fence}`;
}

function formatNumber(value) {
  return typeof value === "number" && Number.isFinite(value) ? value.toLocaleString("en-US") : escapeMarkdown(value);
}

function formatDelta(before, after, unit = "") {
  if (typeof before !== "number" || typeof after !== "number" || !Number.isFinite(before) || !Number.isFinite(after)) {
    return "changed";
  }
  const delta = after - before;
  if (delta === 0) return "0";
  const sign = delta > 0 ? "+" : "";
  const formatted = `${sign}${delta.toLocaleString("en-US")}`;
  return unit ? `${formatted} ${unit}` : formatted;
}

function formatTransition(before, after, unit = "") {
  if (before === after) {
    return unit ? `${formatNumber(after)} ${unit}` : `${formatNumber(after)}`;
  }
  const suffix = unit ? ` ${unit}` : "";
  const delta = typeof before === "number" && typeof after === "number" ? ` (${formatDelta(before, after, unit)})` : "";
  return `${formatNumber(before)}${suffix} → ${formatNumber(after)}${suffix}${delta}`;
}

function sortedKeys(object) {
  return Object.keys(object || {}).sort((a, b) => a.localeCompare(b, "en"));
}

function diffStringLists(beforeList = [], afterList = []) {
  const beforeSet = new Set(Array.isArray(beforeList) ? beforeList.map(String) : []);
  const afterSet = new Set(Array.isArray(afterList) ? afterList.map(String) : []);
  const added = [...afterSet].filter(item => !beforeSet.has(item)).sort((a, b) => a.localeCompare(b, "en"));
  const removed = [...beforeSet].filter(item => !afterSet.has(item)).sort((a, b) => a.localeCompare(b, "en"));
  return { added, removed };
}

export function parseSnapshotYaml(entry) {
  if (!entry || entry.missing) return { status: "missing", data: null, raw: null };
  if (entry.oversized) return { status: "oversized", data: null, raw: null, error: "file exceeds size limit" };
  const raw = typeof entry.raw === "string" ? entry.raw : "";
  if (Buffer.byteLength(raw, "utf8") > maxYamlBytes) {
    return { status: "oversized", data: null, raw: null, error: "file exceeds size limit" };
  }
  try {
    const parsed = Bun.YAML.parse(raw);
    if (!parsed || typeof parsed !== "object" || Array.isArray(parsed)) {
      return { status: "invalid", data: null, raw: normalizeText(raw), error: "root YAML value must be a mapping" };
    }
    return { status: "ok", data: parsed, raw: normalizeText(raw) };
  } catch {
    return { status: "invalid", data: null, raw: normalizeText(raw), error: "YAML parse error" };
  }
}

function describePresenceStatus(baseEntry, headEntry) {
  if (headEntry.status === "invalid" || headEntry.status === "oversized") {
    return { status: "Invalid", summary: `Head snapshot unreadable (${headEntry.error})` };
  }
  if (baseEntry.status === "missing" && headEntry.status === "missing") {
    return { status: "Absent", summary: "Not present in base or head" };
  }
  if (baseEntry.status === "missing" && headEntry.status === "ok") {
    return { status: "Added", summary: null };
  }
  if (baseEntry.status === "ok" && headEntry.status === "missing") {
    return { status: "Removed", summary: "Snapshot removed from head" };
  }
  if (baseEntry.status === "invalid" || baseEntry.status === "oversized") {
    return { status: "Changed", summary: `Base snapshot unreadable (${baseEntry.error}); head valid` };
  }
  if (baseEntry.raw === headEntry.raw) {
    return { status: "Unchanged", summary: null };
  }
  return { status: "Changed", summary: null };
}

function summarizeQualityState(data) {
  const commands = data?.api?.command_count ?? sortedKeys(data?.api?.commands).length;
  const schemas = data?.api?.schema_count ?? (Array.isArray(data?.api?.schemas) ? data.api.schemas.length : 0);
  const crates = sortedKeys(data?.workspace?.crates).length;
  const unsafeLint = data?.workspace?.unsafe_code_lint ?? "unspecified";
  const violations = data?.policies?.comment_violations ?? 0;
  const deps = data?.policies?.third_party_components ?? {};
  const totalDeps = deps.total ?? 0;
  const cargoDeps = deps.cargo ?? 0;
  const npmDeps = deps.npm ?? 0;
  const mavenDeps = deps.maven ?? 0;
  const testsCount = Array.isArray(data?.test_suites?.bun_tests) ? data.test_suites.bun_tests.length : 0;
  const scenariosCount = Array.isArray(data?.test_suites?.native_ui_scenarios) ? data.test_suites.native_ui_scenarios.length : 0;
  return `Commands ${formatNumber(commands)}, Schemas ${formatNumber(schemas)}, Crates ${formatNumber(crates)}, Unsafe ${inlineCode(unsafeLint, { inTable: true })}, Comments ${formatNumber(violations)}, Third-party ${formatNumber(totalDeps)} (cargo ${formatNumber(cargoDeps)}, npm ${formatNumber(npmDeps)}, maven ${formatNumber(mavenDeps)}), Bun tests ${formatNumber(testsCount)}, Native scenarios ${formatNumber(scenariosCount)}`;
}

function compareQuality(baseEntry, headEntry) {
  const warnings = [];
  const presence = describePresenceStatus(baseEntry, headEntry);
  if (headEntry.status === "ok") {
    const d = headEntry.data;
    if (d?.workspace?.unsafe_code_lint !== "forbid") {
      warnings.push(`API & Quality: \`workspace.unsafe_code_lint\` is ${inlineCode(d?.workspace?.unsafe_code_lint ?? "unspecified")} (expected \`forbid\`).`);
    }
    if ((d?.policies?.comment_violations ?? 0) > 0) {
      warnings.push(`API & Quality: \`policies.comment_violations\` is ${formatNumber(d.policies.comment_violations)} (expected \`0\`).`);
    }
    if ((d?.policies?.third_party_components?.npm ?? 0) > 0 || (d?.policies?.third_party_components?.maven ?? 0) > 0) {
      warnings.push(`API & Quality: third-party runtime components include non-Cargo entries (npm ${formatNumber(d.policies.third_party_components.npm ?? 0)}, maven ${formatNumber(d.policies.third_party_components.maven ?? 0)}).`);
    }
  } else if (presence.status === "Invalid" || presence.status === "Removed") {
    warnings.push(`API & Quality: \`impact/quality.yaml\` is ${presence.status.toLowerCase()}.`);
  }

  if (presence.status === "Unchanged") {
    return { status: "Unchanged", summary: summarizeQualityState(headEntry.data), metricRows: [], listSections: [], warnings };
  }
  if (presence.status === "Added") {
    return { status: "Added", summary: `Added (${summarizeQualityState(headEntry.data)})`, metricRows: [], listSections: [], warnings };
  }
  if (presence.status !== "Changed" || baseEntry.status !== "ok" || headEntry.status !== "ok") {
    return { status: presence.status, summary: presence.summary || presence.status, metricRows: [], listSections: [], warnings };
  }

  const before = baseEntry.data;
  const after = headEntry.data;
  const metricSpecs = [
    ["OpenAPI version", before?.api?.openapi_version, after?.api?.openapi_version],
    ["Command timeout (ms)", before?.api?.command_response_timeout_ms, after?.api?.command_response_timeout_ms],
    ["API commands", before?.api?.command_count ?? sortedKeys(before?.api?.commands).length, after?.api?.command_count ?? sortedKeys(after?.api?.commands).length],
    ["API schemas", before?.api?.schema_count ?? (before?.api?.schemas?.length ?? 0), after?.api?.schema_count ?? (after?.api?.schemas?.length ?? 0)],
    ["Error codes", before?.api?.error_codes?.length ?? 0, after?.api?.error_codes?.length ?? 0],
    ["Workspace crates", sortedKeys(before?.workspace?.crates).length, sortedKeys(after?.workspace?.crates).length],
    ["unsafe_code lint", before?.workspace?.unsafe_code_lint ?? "unspecified", after?.workspace?.unsafe_code_lint ?? "unspecified"],
    ["Comment policy files", before?.policies?.comment_policy_files ?? 0, after?.policies?.comment_policy_files ?? 0],
    ["Comment violations", before?.policies?.comment_violations ?? 0, after?.policies?.comment_violations ?? 0],
    ["Third-party total", before?.policies?.third_party_components?.total ?? 0, after?.policies?.third_party_components?.total ?? 0],
    ["Third-party cargo", before?.policies?.third_party_components?.cargo ?? 0, after?.policies?.third_party_components?.cargo ?? 0],
    ["Third-party npm", before?.policies?.third_party_components?.npm ?? 0, after?.policies?.third_party_components?.npm ?? 0],
    ["Third-party maven", before?.policies?.third_party_components?.maven ?? 0, after?.policies?.third_party_components?.maven ?? 0],
    ["Bun test suites", before?.test_suites?.bun_tests?.length ?? 0, after?.test_suites?.bun_tests?.length ?? 0],
    ["Behavioral YAML fixtures", before?.test_suites?.behavioral_yaml_fixtures?.length ?? 0, after?.test_suites?.behavioral_yaml_fixtures?.length ?? 0],
    ["Native UI scenarios", before?.test_suites?.native_ui_scenarios?.length ?? 0, after?.test_suites?.native_ui_scenarios?.length ?? 0],
  ];

  const metricRows = [];
  for (const [label, b, a] of metricSpecs) {
    if (b !== a) {
      metricRows.push({ label, before: b, after: a, delta: formatDelta(b, a) });
    }
  }

  const listSections = [];
  const pushDiff = (title, diff) => {
    if (diff.added.length > 0 || diff.removed.length > 0) {
      listSections.push({ title, added: diff.added, removed: diff.removed });
    }
  };

  const beforeCommands = before?.api?.commands || {};
  const afterCommands = after?.api?.commands || {};
  const cmdKeys = diffStringLists(Object.keys(beforeCommands), Object.keys(afterCommands));
  const changedOpIds = sortedKeys(afterCommands)
    .filter(k => Object.hasOwn(beforeCommands, k) && beforeCommands[k] !== afterCommands[k])
    .map(k => `${k}: ${beforeCommands[k]} -> ${afterCommands[k]}`);
  if (cmdKeys.added.length || cmdKeys.removed.length || changedOpIds.length) {
    listSections.push({ title: "API commands", added: cmdKeys.added, removed: cmdKeys.removed, changed: changedOpIds });
  }
  pushDiff("API schemas", diffStringLists(before?.api?.schemas, after?.api?.schemas));
  pushDiff("Error codes", diffStringLists(before?.api?.error_codes, after?.api?.error_codes));

  const beforeCrates = before?.workspace?.crates || {};
  const afterCrates = after?.workspace?.crates || {};
  pushDiff("Workspace crates", diffStringLists(Object.keys(beforeCrates), Object.keys(afterCrates)));
  for (const crate of sortedKeys(afterCrates)) {
    if (!Object.hasOwn(beforeCrates, crate)) continue;
    const bc = beforeCrates[crate] || {};
    const ac = afterCrates[crate] || {};
    if ((bc.source_files ?? 0) !== (ac.source_files ?? 0)) {
      metricRows.push({
        label: `Crate ${crate} source files`,
        before: bc.source_files ?? 0,
        after: ac.source_files ?? 0,
        delta: formatDelta(bc.source_files ?? 0, ac.source_files ?? 0),
      });
    }
    pushDiff(`Crate ${crate} modules`, diffStringLists(bc.modules, ac.modules));
    pushDiff(`Crate ${crate} dependencies`, diffStringLists(bc.dependencies, ac.dependencies));
    pushDiff(`Crate ${crate} integration tests`, diffStringLists(bc.integration_tests, ac.integration_tests));
    const allTargets = [...new Set([...sortedKeys(bc.target_dependencies), ...sortedKeys(ac.target_dependencies)])].sort((a, b) => a.localeCompare(b, "en"));
    for (const target of allTargets) {
      pushDiff(`Crate ${crate} target ${target} dependencies`, diffStringLists(bc.target_dependencies?.[target], ac.target_dependencies?.[target]));
    }
  }

  for (const [key, label] of uiModuleGroups) {
    pushDiff(`${label} modules`, diffStringLists(before?.ui?.[key], after?.ui?.[key]));
  }
  pushDiff("Bun test suites", diffStringLists(before?.test_suites?.bun_tests, after?.test_suites?.bun_tests));
  pushDiff("Behavioral YAML fixtures", diffStringLists(before?.test_suites?.behavioral_yaml_fixtures, after?.test_suites?.behavioral_yaml_fixtures));
  pushDiff("Native UI scenarios", diffStringLists(before?.test_suites?.native_ui_scenarios, after?.test_suites?.native_ui_scenarios));

  const summaryParts = metricRows.slice(0, 4).map(row => `${escapeMarkdown(row.label)} ${formatTransition(row.before, row.after)}`);
  if (summaryParts.length === 0 && listSections.length > 0) {
    summaryParts.push(...listSections.slice(0, 3).map(sec => `${escapeMarkdown(sec.title)} (+${sec.added.length}/-${sec.removed.length})`));
  }
  const summary = summaryParts.length > 0 ? summaryParts.join(", ") : "Metadata updated";
  return { status: "Changed", summary, metricRows, listSections, warnings };
}

function summarizePerfState(data) {
  const totals = data?.totals_after_workload || {};
  const pages = totals.sqlite_pages ?? 0;
  const bytes = totals.sqlite_bytes ?? 0;
  const archive = totals.export_archive_bytes ?? 0;
  const syncBytes = totals.sync_page_json_bytes ?? 0;
  const readWrites = [...readOnlyOperations].reduce((sum, op) => sum + (data?.operations?.[op]?.sqlite_row_writes ?? 0), 0);
  return `SQLite ${formatNumber(pages)} pages (${formatNumber(bytes)} B), export ${formatNumber(archive)} B, sync page ${formatNumber(syncBytes)} B, read writes ${formatNumber(readWrites)}`;
}

function comparePerfCounters(baseEntry, headEntry) {
  const warnings = [];
  const presence = describePresenceStatus(baseEntry, headEntry);
  if (headEntry.status === "ok") {
    for (const op of readOnlyOperations) {
      const stats = headEntry.data?.operations?.[op];
      if ((stats?.sqlite_row_writes ?? 0) > 0 || (stats?.receipt_rows_added ?? 0) > 0) {
        warnings.push(`Storage & Sync: read-only operation \`${op}\` recorded SQLite writes (${formatNumber(stats.sqlite_row_writes ?? 0)}) or receipts (${formatNumber(stats.receipt_rows_added ?? 0)}).`);
      }
    }
  } else if (presence.status === "Invalid" || presence.status === "Removed") {
    warnings.push(`Storage & Sync: \`impact/perf-counters.yaml\` is ${presence.status.toLowerCase()}.`);
  }

  if (presence.status === "Unchanged") {
    return { status: "Unchanged", summary: summarizePerfState(headEntry.data), rows: [], warnings };
  }
  if (presence.status === "Added") {
    return { status: "Added", summary: `Added (${summarizePerfState(headEntry.data)})`, rows: [], warnings };
  }
  if (presence.status !== "Changed" || baseEntry.status !== "ok" || headEntry.status !== "ok") {
    return { status: presence.status, summary: presence.summary || presence.status, rows: [], warnings };
  }

  const before = baseEntry.data;
  const after = headEntry.data;
  const rows = [];
  const compareFlat = (group, bObj, aObj) => {
    const keys = [...new Set([...sortedKeys(bObj), ...sortedKeys(aObj)])].sort((a, b) => a.localeCompare(b, "en"));
    for (const key of keys) {
      const b = bObj?.[key];
      const a = aObj?.[key];
      if (b !== a) {
        const unit = key.endsWith("_bytes") ? "B" : "";
        rows.push({ group, metric: key, before: b ?? "none", after: a ?? "none", delta: formatDelta(b, a, unit) });
      }
    }
  };

  compareFlat("scenario", before?.scenario, after?.scenario);
  const ops = [...new Set([...sortedKeys(before?.operations), ...sortedKeys(after?.operations)])].sort((a, b) => a.localeCompare(b, "en"));
  for (const op of ops) {
    compareFlat(op, before?.operations?.[op], after?.operations?.[op]);
  }
  compareFlat("totals", before?.totals_after_workload, after?.totals_after_workload);

  const changedOps = new Set(rows.filter(r => r.group !== "scenario" && r.group !== "totals").map(r => r.group));
  const totalChanges = rows.filter(r => r.group === "totals");
  const summaryParts = [];
  if (changedOps.size > 0) summaryParts.push(`${changedOps.size} op${changedOps.size === 1 ? "" : "s"} changed`);
  if (totalChanges.length > 0) {
    summaryParts.push(...totalChanges.slice(0, 3).map(r => `${inlineCode(r.metric, { inTable: true })} ${formatTransition(r.before, r.after, r.metric.endsWith("_bytes") ? "B" : "")}`));
  }
  if (summaryParts.length === 0) summaryParts.push(`${rows.length} counter${rows.length === 1 ? "" : "s"} changed`);
  return { status: "Changed", summary: summaryParts.join(", "), rows, warnings };
}

function summarizeNativeUiState(data) {
  const screenCount = sortedKeys(data?.screens).length;
  const desk = data?.k1_virtualization?.desktop || {};
  const touch = data?.k1_virtualization?.touch || {};
  const idle = desk.idle_frame_emitted || touch.idle_frame_emitted ? "true" : "false";
  return `${formatNumber(screenCount)} screens (desktop + touch), k1 skipped ${formatNumber(desk.offscreen_cards_skipped ?? 0)}/${formatNumber(touch.offscreen_cards_skipped ?? 0)}, idle frame ${idle}`;
}

function compareNativeUi(baseEntry, headEntry) {
  const warnings = [];
  const presence = describePresenceStatus(baseEntry, headEntry);
  if (headEntry.status === "ok") {
    for (const profile of ["desktop", "touch"]) {
      if (headEntry.data?.k1_virtualization?.[profile]?.idle_frame_emitted === true) {
        warnings.push(`Native UI: \`k1_virtualization.${profile}.idle_frame_emitted\` is \`true\` (expected \`false\`).`);
      }
    }
  } else if (presence.status === "Invalid" || presence.status === "Removed") {
    warnings.push(`Native UI: \`impact/native-ui.yaml\` is ${presence.status.toLowerCase()}.`);
  }

  if (presence.status === "Unchanged") {
    return { status: "Unchanged", summary: summarizeNativeUiState(headEntry.data), k1Rows: [], screenDiff: { added: [], removed: [] }, screenChanges: [], warnings };
  }
  if (presence.status === "Added") {
    return { status: "Added", summary: `Added (${summarizeNativeUiState(headEntry.data)})`, k1Rows: [], screenDiff: { added: [], removed: [] }, screenChanges: [], warnings };
  }
  if (presence.status !== "Changed" || baseEntry.status !== "ok" || headEntry.status !== "ok") {
    return { status: presence.status, summary: presence.summary || presence.status, k1Rows: [], screenDiff: { added: [], removed: [] }, screenChanges: [], warnings };
  }

  const before = baseEntry.data;
  const after = headEntry.data;
  const k1Rows = [];
  for (const profile of [...new Set([...sortedKeys(before?.k1_virtualization), ...sortedKeys(after?.k1_virtualization)])].sort((a, b) => a.localeCompare(b, "en"))) {
    const bProf = before?.k1_virtualization?.[profile] || {};
    const aProf = after?.k1_virtualization?.[profile] || {};
    for (const metric of [...new Set([...sortedKeys(bProf), ...sortedKeys(aProf)])].sort((a, b) => a.localeCompare(b, "en"))) {
      if (bProf[metric] !== aProf[metric]) {
        k1Rows.push({ profile, metric, before: bProf[metric] ?? "none", after: aProf[metric] ?? "none", delta: formatDelta(bProf[metric], aProf[metric]) });
      }
    }
  }

  const screenDiff = diffStringLists(Object.keys(before?.screens || {}), Object.keys(after?.screens || {}));
  const screenChanges = [];
  for (const screen of sortedKeys(after?.screens)) {
    if (!Object.hasOwn(before?.screens || {}, screen)) continue;
    const bScreen = before.screens[screen] || {};
    const aScreen = after.screens[screen] || {};
    for (const profile of [...new Set([...sortedKeys(bScreen), ...sortedKeys(aScreen)])].sort((a, b) => a.localeCompare(b, "en"))) {
      const bProf = bScreen[profile] || {};
      const aProf = aScreen[profile] || {};
      const metrics = [];
      for (const field of uiNumericFields) {
        if (bProf[field] !== aProf[field]) {
          metrics.push({ field, before: bProf[field] ?? "none", after: aProf[field] ?? "none", delta: formatDelta(bProf[field], aProf[field]) });
        }
      }
      const lists = [];
      for (const field of uiListFields) {
        const d = diffStringLists(bProf[field], aProf[field]);
        if (d.added.length || d.removed.length) lists.push({ field, ...d });
      }
      if (metrics.length || lists.length) {
        screenChanges.push({ screen, profile, metrics, lists });
      }
    }
  }

  const changedScreenNames = [...new Set(screenChanges.map(item => item.screen))];
  const summaryParts = [];
  if (screenDiff.added.length || screenDiff.removed.length) {
    summaryParts.push(`screens +${screenDiff.added.length}/-${screenDiff.removed.length}`);
  }
  if (changedScreenNames.length) {
    const preview = changedScreenNames.slice(0, 3).map(s => inlineCode(s, { inTable: true })).join(", ");
    const extra = changedScreenNames.length > 3 ? ` +${changedScreenNames.length - 3}` : "";
    summaryParts.push(`${changedScreenNames.length} screen${changedScreenNames.length === 1 ? "" : "s"} changed (${preview}${extra})`);
  }
  if (k1Rows.length) {
    summaryParts.push(`k1 ${k1Rows.length} metric${k1Rows.length === 1 ? "" : "s"} changed`);
  }
  if (summaryParts.length === 0) summaryParts.push("UI snapshot metadata changed");
  return { status: "Changed", summary: summaryParts.join(", "), k1Rows, screenDiff, screenChanges, warnings };
}

function fixtureHighlights(beforeData, afterData) {
  const notes = [];
  for (const mapKey of ["flows", "scenario_map", "screen_map", "android_probe_map"]) {
    if (beforeData?.[mapKey] || afterData?.[mapKey]) {
      const d = diffStringLists(Object.keys(beforeData?.[mapKey] || {}), Object.keys(afterData?.[mapKey] || {}));
      if (d.added.length || d.removed.length) notes.push({ title: mapKey, ...d });
    }
  }
  if (Array.isArray(beforeData?.cases) || Array.isArray(afterData?.cases)) {
    const ids = list => (Array.isArray(list) ? list.map(item => item?.id).filter(Boolean) : []);
    const d = diffStringLists(ids(beforeData?.cases), ids(afterData?.cases));
    if (d.added.length || d.removed.length) notes.push({ title: "cases", ...d });
  }
  return notes;
}

function compareFixtures(baseFixtures = {}, headFixtures = {}) {
  const warnings = [];
  const allNames = [...new Set([...sortedKeys(baseFixtures), ...sortedKeys(headFixtures)])].sort((a, b) => a.localeCompare(b, "en"));
  const added = [];
  const removed = [];
  const changed = [];
  const invalid = [];

  for (const name of allNames) {
    const b = baseFixtures[name] || { status: "missing", data: null, raw: null };
    const h = headFixtures[name] || { status: "missing", data: null, raw: null };
    if (h.status === "invalid" || h.status === "oversized") {
      invalid.push({ name, error: h.error });
      warnings.push(`Behavioral Fixtures: ${inlineCode(`tests/fixtures/${name}`)} is unreadable (${escapeMarkdown(h.error)}).`);
    } else if (b.status === "missing" && h.status === "ok") {
      added.push(name);
    } else if (b.status === "ok" && h.status === "missing") {
      removed.push(name);
    } else if (b.raw !== h.raw) {
      changed.push({ name, highlights: b.status === "ok" && h.status === "ok" ? fixtureHighlights(b.data, h.data) : [] });
    }
  }

  if (invalid.length > 0) {
    return { status: "Invalid", summary: `${invalid.length} fixture${invalid.length === 1 ? "" : "s"} unreadable`, added, removed, changed, invalid, warnings };
  }
  if (added.length === 0 && removed.length === 0 && changed.length === 0) {
    const count = sortedKeys(headFixtures).filter(name => headFixtures[name]?.status === "ok").length;
    return { status: count > 0 ? "Unchanged" : "Absent", summary: count > 0 ? `${formatNumber(count)} fixture${count === 1 ? "" : "s"} unchanged` : "No fixtures found", added, removed, changed, invalid, warnings };
  }
  const parts = [];
  if (added.length) parts.push(`+${added.length} added`);
  if (removed.length) parts.push(`-${removed.length} removed`);
  if (changed.length) parts.push(`${changed.length} changed (${changed.slice(0, 2).map(c => inlineCode(c.name, { inTable: true })).join(", ")}${changed.length > 2 ? ` +${changed.length - 2}` : ""})`);
  return { status: "Changed", summary: parts.join(", "), added, removed, changed, invalid, warnings };
}

function renderItemizedList(title, { added = [], removed = [], changed = [] }) {
  const lines = [`**${escapeMarkdown(title)}**`];
  const emit = (prefix, items) => {
    for (const item of items.slice(0, maxListItems)) {
      lines.push(`- ${prefix} ${inlineCode(item)}`);
    }
    if (items.length > maxListItems) {
      lines.push(`- ${prefix} _... and ${items.length - maxListItems} more_`);
    }
  };
  emit("`+`", added);
  emit("`-`", removed);
  emit("`~`", changed);
  return lines.join("\n");
}

function shortSha(sha) {
  return shaPattern.test(sha ?? "") ? sha.slice(0, 8) : sanitizeText(sha || "working-tree", 32);
}

export function renderImpactReport({
  baseRef = "base",
  baseSha = "",
  headRef = "head",
  headSha = "",
  baseSnapshots = {},
  headSnapshots = {},
  baseFixtures = {},
  headFixtures = {},
  runUrl = null,
}) {
  const quality = compareQuality(parseSnapshotYaml(baseSnapshots.quality), parseSnapshotYaml(headSnapshots.quality));
  const perf = comparePerfCounters(parseSnapshotYaml(baseSnapshots.perfCounters), parseSnapshotYaml(headSnapshots.perfCounters));
  const nativeUi = compareNativeUi(parseSnapshotYaml(baseSnapshots.nativeUi), parseSnapshotYaml(headSnapshots.nativeUi));

  const parsedBaseFixtures = Object.fromEntries(sortedKeys(baseFixtures).map(name => [name, parseSnapshotYaml(baseFixtures[name])]));
  const parsedHeadFixtures = Object.fromEntries(sortedKeys(headFixtures).map(name => [name, parseSnapshotYaml(headFixtures[name])]));
  const fixtures = compareFixtures(parsedBaseFixtures, parsedHeadFixtures);

  const warnings = [...quality.warnings, ...perf.warnings, ...nativeUi.warnings, ...fixtures.warnings];
  const anyChanged = [quality, perf, nativeUi, fixtures].some(axis => axis.status !== "Unchanged" && axis.status !== "Absent");

  const lines = [
    impactCommentMarker,
    "## PR Impact",
    "",
    `Comparing ${inlineCode(baseRef)} (${inlineCode(shortSha(baseSha))}) → ${inlineCode(headRef)} (${inlineCode(shortSha(headSha))})`,
    "",
    "| Axis | Status | Before → After |",
    "| --- | --- | --- |",
    `| API & Quality (\`impact/quality.yaml\`) | ${quality.status} | ${quality.summary} |`,
    `| Storage & Sync (\`impact/perf-counters.yaml\`) | ${perf.status} | ${perf.summary} |`,
    `| Native UI & k1 (\`impact/native-ui.yaml\`) | ${nativeUi.status} | ${nativeUi.summary} |`,
    `| Behavioral Fixtures (\`tests/fixtures/*.yaml\`) | ${fixtures.status} | ${fixtures.summary} |`,
  ];

  if (warnings.length > 0) {
    lines.push("", "> [!WARNING]");
    for (const warning of warnings) {
      lines.push(`> - ${warning}`);
    }
  }

  if (!anyChanged) {
    lines.push("", "All committed Impact snapshots and behavioral YAML fixtures are unchanged in this PR.");
  }

  if (quality.metricRows.length > 0 || quality.listSections.length > 0) {
    lines.push("", "<details open>", "<summary>API & Quality changes (<code>impact/quality.yaml</code>)</summary>", "");
    if (quality.metricRows.length > 0) {
      lines.push("| Metric | Before | After | Delta |", "| --- | ---: | ---: | ---: |");
      for (const row of quality.metricRows) {
        lines.push(`| ${escapeMarkdown(row.label)} | ${formatNumber(row.before)} | ${formatNumber(row.after)} | ${escapeMarkdown(row.delta)} |`);
      }
      lines.push("");
    }
    for (const section of quality.listSections) {
      lines.push(renderItemizedList(section.title, section), "");
    }
    lines.push("</details>");
  }

  if (perf.rows.length > 0) {
    lines.push("", "<details open>", "<summary>Storage & Sync counter changes (<code>impact/perf-counters.yaml</code>)</summary>", "");
    lines.push("| Operation / Scope | Metric | Before | After | Delta |", "| --- | --- | ---: | ---: | ---: |");
    for (const row of perf.rows) {
      lines.push(`| ${inlineCode(row.group, { inTable: true })} | ${inlineCode(row.metric, { inTable: true })} | ${formatNumber(row.before)} | ${formatNumber(row.after)} | ${escapeMarkdown(row.delta)} |`);
    }
    lines.push("", "</details>");
  }

  if (nativeUi.k1Rows.length > 0 || nativeUi.screenDiff.added.length > 0 || nativeUi.screenDiff.removed.length > 0 || nativeUi.screenChanges.length > 0) {
    lines.push("", "<details open>", "<summary>Native UI & k1 changes (<code>impact/native-ui.yaml</code>)</summary>", "");
    if (nativeUi.k1Rows.length > 0) {
      lines.push("**k1 Virtualization**", "", "| Profile | Metric | Before | After | Delta |", "| --- | --- | ---: | ---: | ---: |");
      for (const row of nativeUi.k1Rows) {
        lines.push(`| ${inlineCode(row.profile, { inTable: true })} | ${inlineCode(row.metric, { inTable: true })} | ${formatNumber(row.before)} | ${formatNumber(row.after)} | ${escapeMarkdown(row.delta)} |`);
      }
      lines.push("");
    }
    if (nativeUi.screenDiff.added.length > 0 || nativeUi.screenDiff.removed.length > 0) {
      lines.push(renderItemizedList("Screens", nativeUi.screenDiff), "");
    }
    for (const change of nativeUi.screenChanges) {
      lines.push(`**${inlineCode(change.screen)} (${inlineCode(change.profile)})**`);
      for (const metric of change.metrics) {
        lines.push(`- ${inlineCode(metric.field)}: ${formatTransition(metric.before, metric.after)}`);
      }
      for (const list of change.lists) {
        for (const item of list.added.slice(0, maxListItems)) {
          lines.push(`- \`+\` ${inlineCode(list.field)}: ${inlineCode(item)}`);
        }
        if (list.added.length > maxListItems) {
          lines.push(`- \`+\` ${inlineCode(list.field)}: _... and ${list.added.length - maxListItems} more_`);
        }
        for (const item of list.removed.slice(0, maxListItems)) {
          lines.push(`- \`-\` ${inlineCode(list.field)}: ${inlineCode(item)}`);
        }
        if (list.removed.length > maxListItems) {
          lines.push(`- \`-\` ${inlineCode(list.field)}: _... and ${list.removed.length - maxListItems} more_`);
        }
      }
      lines.push("");
    }
    lines.push("</details>");
  }

  if (fixtures.added.length > 0 || fixtures.removed.length > 0 || fixtures.changed.length > 0 || fixtures.invalid.length > 0) {
    lines.push("", "<details open>", "<summary>Behavioral fixture changes (<code>tests/fixtures/*.yaml</code>)</summary>", "");
    if (fixtures.added.length > 0 || fixtures.removed.length > 0) {
      lines.push(renderItemizedList("Fixture files", { added: fixtures.added, removed: fixtures.removed }), "");
    }
    for (const item of fixtures.changed) {
      lines.push(`- \`~\` ${inlineCode(`tests/fixtures/${item.name}`)}`);
      for (const note of item.highlights) {
        if (note.added.length) lines.push(`  - \`+\` ${inlineCode(note.title)}: ${note.added.slice(0, 10).map(v => inlineCode(v)).join(", ")}${note.added.length > 10 ? ` _(+${note.added.length - 10} more)_` : ""}`);
        if (note.removed.length) lines.push(`  - \`-\` ${inlineCode(note.title)}: ${note.removed.slice(0, 10).map(v => inlineCode(v)).join(", ")}${note.removed.length > 10 ? ` _(+${note.removed.length - 10} more)_` : ""}`);
      }
    }
    for (const item of fixtures.invalid) {
      lines.push(`- \`!\` ${inlineCode(`tests/fixtures/${item.name}`)}: ${escapeMarkdown(item.error)}`);
    }
    lines.push("", "</details>");
  }

  const runSuffix = runUrl ? ` ([workflow run](${runUrl}))` : "";
  lines.push(
    "",
    `_Generated from committed YAML snapshots; snapshot freshness is enforced by \`impact:check\` in Prototype foundation CI${runSuffix}._`,
  );

  let rendered = `${lines.join("\n")}\n`;
  if (rendered.length > maxCommentChars) {
    const notice = "\n\n_Report truncated to fit GitHub comment limits. Inspect `git diff impact/ tests/fixtures/` or run `bun run impact:report` locally._\n";
    rendered = `${rendered.slice(0, maxCommentChars - notice.length)}${notice}`;
  }
  return {
    markdown: rendered,
    changed: anyChanged,
    warnings,
    axes: {
      quality: quality.status,
      perfCounters: perf.status,
      nativeUi: nativeUi.status,
      fixtures: fixtures.status,
    },
  };
}

function runGit(root, args) {
  return Bun.spawnSync(["git", ...args], { cwd: root, stdin: "ignore", stdout: "pipe", stderr: "pipe" });
}

function resolveDefaultBaseRef(root) {
  for (const candidate of ["origin/nightly", "nightly", "origin/main", "main", "HEAD~1"]) {
    const check = runGit(root, ["rev-parse", "--verify", "--quiet", candidate]);
    if (check.exitCode === 0) return candidate;
  }
  throw new Error("Could not resolve a default base git ref; pass --base <ref>.");
}

function readGitFile(root, ref, relPath) {
  const result = runGit(root, ["show", `${ref}:${relPath}`]);
  if (result.exitCode !== 0) return { missing: true };
  if (result.stdout.byteLength > maxYamlBytes) return { oversized: true };
  return { raw: result.stdout.toString("utf8") };
}

function listGitFixtures(root, ref) {
  const result = runGit(root, ["ls-tree", "--name-only", ref, "tests/fixtures/"]);
  if (result.exitCode !== 0) return {};
  const names = result.stdout
    .toString("utf8")
    .split(/\r?\n/)
    .map(line => line.replace(/^tests\/fixtures\//, ""))
    .filter(name => fixtureFilePattern.test(name))
    .sort((a, b) => a.localeCompare(b, "en"))
    .slice(0, maxFixtureFiles);
  return Object.fromEntries(names.map(name => [name, readGitFile(root, ref, `tests/fixtures/${name}`)]));
}

function readWorkingTreeFile(root, relPath) {
  const full = resolve(root, relPath);
  if (!existsSync(full)) return { missing: true };
  const buf = readFileSync(full);
  if (buf.byteLength > maxYamlBytes) return { oversized: true };
  return { raw: buf.toString("utf8") };
}

function listWorkingTreeFixtures(root) {
  const dir = resolve(root, "tests/fixtures");
  if (!existsSync(dir)) return {};
  const names = readdirSync(dir, { withFileTypes: true })
    .filter(entry => entry.isFile() && fixtureFilePattern.test(entry.name))
    .map(entry => entry.name)
    .sort((a, b) => a.localeCompare(b, "en"))
    .slice(0, maxFixtureFiles);
  return Object.fromEntries(names.map(name => [name, readWorkingTreeFile(root, `tests/fixtures/${name}`)]));
}

export function generateLocalImpactReport(root = defaultRoot, { base = null, head = null } = {}) {
  const baseRef = base || resolveDefaultBaseRef(root);
  const baseShaResult = runGit(root, ["rev-parse", "--verify", baseRef]);
  assert.equal(baseShaResult.exitCode, 0, `Invalid base git ref: ${baseRef}`);
  const baseSha = baseShaResult.stdout.toString("utf8").trim();

  let headRef = head || "working-tree";
  let headSha = "working-tree";
  if (head) {
    const headShaResult = runGit(root, ["rev-parse", "--verify", head]);
    assert.equal(headShaResult.exitCode, 0, `Invalid head git ref: ${head}`);
    headSha = headShaResult.stdout.toString("utf8").trim();
  } else {
    const branchResult = runGit(root, ["rev-parse", "--abbrev-ref", "HEAD"]);
    const currentHeadResult = runGit(root, ["rev-parse", "--short=8", "HEAD"]);
    if (branchResult.exitCode === 0) headRef = `${branchResult.stdout.toString("utf8").trim()} (working tree)`;
    if (currentHeadResult.exitCode === 0) headSha = currentHeadResult.stdout.toString("utf8").trim();
  }

  const baseSnapshots = Object.fromEntries(snapshotFiles.map(([key, path]) => [key, readGitFile(root, baseSha, path)]));
  const headSnapshots = Object.fromEntries(
    snapshotFiles.map(([key, path]) => [key, head ? readGitFile(root, headSha, path) : readWorkingTreeFile(root, path)]),
  );
  const baseFixtures = listGitFixtures(root, baseSha);
  const headFixtures = head ? listGitFixtures(root, headSha) : listWorkingTreeFixtures(root);

  return renderImpactReport({ baseRef, baseSha, headRef, headSha, baseSnapshots, headSnapshots, baseFixtures, headFixtures });
}

function isNotFoundError(error) {
  return error instanceof Error && error.message === "GitHub request failed (404).";
}

async function fetchRepoFileAtRef(request, repository, relPath, ref) {
  const encodedPath = relPath.split("/").map(encodeURIComponent).join("/");
  try {
    const payload = await request(`/repos/${repository}/contents/${encodedPath}?ref=${encodeURIComponent(ref)}`);
    if (!payload || Array.isArray(payload) || payload.type !== "file") return { missing: true };
    if (typeof payload.size === "number" && payload.size > maxYamlBytes) return { oversized: true };
    if (payload.encoding !== "base64" || typeof payload.content !== "string") {
      return { raw: "", oversized: true };
    }
    const decoded = Buffer.from(payload.content.replace(/\s+/g, ""), "base64");
    if (decoded.byteLength > maxYamlBytes) return { oversized: true };
    return { raw: decoded.toString("utf8") };
  } catch (error) {
    if (isNotFoundError(error)) return { missing: true };
    throw error;
  }
}

async function fetchRepoFixturesAtRef(request, repository, ref) {
  let entries;
  try {
    entries = await request(`/repos/${repository}/contents/tests/fixtures?ref=${encodeURIComponent(ref)}`);
  } catch (error) {
    if (isNotFoundError(error)) return {};
    throw error;
  }
  if (!Array.isArray(entries)) return {};
  const names = entries
    .filter(entry => entry?.type === "file" && fixtureFilePattern.test(entry.name ?? ""))
    .map(entry => entry.name)
    .sort((a, b) => a.localeCompare(b, "en"))
    .slice(0, maxFixtureFiles);
  const fixtures = {};
  for (const name of names) {
    fixtures[name] = await fetchRepoFileAtRef(request, repository, `tests/fixtures/${name}`, ref);
  }
  return fixtures;
}

export async function upsertImpactComment(request, repository, prNumber, markdown) {
  let existing = null;
  for (let page = 1; page <= maxCommentPages; page++) {
    const comments = await request(`/repos/${repository}/issues/${prNumber}/comments?per_page=100&page=${page}`);
    if (!Array.isArray(comments) || comments.length === 0) break;
    const match = comments.find(
      comment =>
        comment?.user?.type === "Bot" &&
        trustedBotLogins.has(comment.user?.login) &&
        typeof comment.body === "string" &&
        comment.body.startsWith(impactCommentMarker),
    );
    if (match) {
      existing = match;
      break;
    }
    if (comments.length < 100) break;
  }

  if (existing) {
    if (normalizeText(existing.body) === normalizeText(markdown)) {
      return { action: "unchanged", commentId: existing.id };
    }
    await request(`/repos/${repository}/issues/comments/${existing.id}`, {
      method: "PATCH",
      body: { body: markdown },
    });
    return { action: "updated", commentId: existing.id };
  }

  const created = await request(`/repos/${repository}/issues/${prNumber}/comments`, {
    method: "POST",
    body: { body: markdown },
  });
  return { action: "created", commentId: created?.id ?? null };
}

function prIdentity(pr) {
  return JSON.stringify([
    pr?.number,
    pr?.state,
    pr?.base?.ref,
    pr?.base?.sha,
    pr?.base?.repo?.id,
    pr?.head?.ref,
    pr?.head?.sha,
    pr?.head?.repo?.id ?? null,
  ]);
}

export async function publishPrImpact(event, repository, runId, request, { summaryPath = null } = {}) {
  const pr = event?.pull_request;
  const repositoryId = event?.repository?.id;
  if (
    !repositoryPattern.test(repository ?? "") ||
    event?.repository?.full_name?.toLowerCase() !== repository.toLowerCase() ||
    !Number.isSafeInteger(repositoryId) ||
    repositoryId <= 0 ||
    !Number.isSafeInteger(pr?.number) ||
    pr.number <= 0 ||
    !shaPattern.test(pr?.base?.sha ?? "") ||
    !shaPattern.test(pr?.head?.sha ?? "") ||
    !allowedBaseBranches.has(pr?.base?.ref) ||
    !/^\d+$/.test(runId ?? "")
  ) {
    throw new Error("Invalid pr-impact event.");
  }

  const current = await request(`/repos/${repository}/pulls/${pr.number}`);
  if (
    current?.state !== "open" ||
    current?.base?.repo?.id !== repositoryId ||
    !allowedBaseBranches.has(current?.base?.ref) ||
    prIdentity(current) !== prIdentity(pr)
  ) {
    return { action: "skipped", reason: "stale or closed PR" };
  }

  if (current.head?.repo?.id !== repositoryId) {
    const pullRef = await request(`/repos/${repository}/git/ref/pull/${pr.number}/head`);
    if (pullRef?.object?.sha !== current.head.sha) {
      return { action: "skipped", reason: "pull head ref moved" };
    }
  }

  const baseSnapshots = {};
  const headSnapshots = {};
  for (const [key, path] of snapshotFiles) {
    baseSnapshots[key] = await fetchRepoFileAtRef(request, repository, path, current.base.sha);
    headSnapshots[key] = await fetchRepoFileAtRef(request, repository, path, current.head.sha);
  }
  const baseFixtures = await fetchRepoFixturesAtRef(request, repository, current.base.sha);
  const headFixtures = await fetchRepoFixturesAtRef(request, repository, current.head.sha);

  const runUrl = `https://github.com/${repository}/actions/runs/${runId}`;
  const report = renderImpactReport({
    baseRef: current.base.ref,
    baseSha: current.base.sha,
    headRef: current.head.ref,
    headSha: current.head.sha,
    baseSnapshots,
    headSnapshots,
    baseFixtures,
    headFixtures,
    runUrl,
  });

  const final = await request(`/repos/${repository}/pulls/${pr.number}`);
  if (final?.state !== "open" || prIdentity(final) !== prIdentity(current)) {
    return { action: "skipped", reason: "PR moved during rendering" };
  }

  const result = await upsertImpactComment(request, repository, pr.number, report.markdown);
  if (summaryPath) {
    appendFileSync(summaryPath, `${report.markdown}\n`, "utf8");
  }
  return { ...result, changed: report.changed, axes: report.axes };
}

export function parsePrImpactArgs(args) {
  let publishPr = false;
  let base = null;
  let head = null;
  let output = null;
  for (let i = 0; i < args.length; i++) {
    const arg = args[i];
    if (arg === "--publish-pr") {
      publishPr = true;
    } else if (arg === "--base") {
      base = args[++i];
      assert.ok(base, "--base requires a git ref");
    } else if (arg === "--head") {
      head = args[++i];
      assert.ok(head, "--head requires a git ref");
    } else if (arg === "--output") {
      output = args[++i];
      assert.ok(output, "--output requires a path inside .reports/");
    } else {
      throw new Error(`Unknown argument: ${arg}`);
    }
  }
  if (publishPr) {
    assert.ok(!base && !head && !output, "--publish-pr cannot be combined with --base, --head, or --output");
  }
  return { publishPr, base, head, output };
}

async function main() {
  const { publishPr, base, head, output } = parsePrImpactArgs(Bun.argv.slice(2));
  if (publishPr) {
    try {
      const event = JSON.parse(readFileSync(process.env.GITHUB_EVENT_PATH, "utf8"));
      const result = await publishPrImpact(
        event,
        process.env.GITHUB_REPOSITORY,
        process.env.GITHUB_RUN_ID,
        githubRequest(process.env.GITHUB_TOKEN),
        { summaryPath: process.env.GITHUB_STEP_SUMMARY || null },
      );
      console.log(`PR impact comment: ${result.action}${result.reason ? ` (${result.reason})` : ""}`);
    } catch {
      console.error("PR impact summary publication could not complete.");
      process.exitCode = 1;
    }
    return;
  }

  const report = generateLocalImpactReport(defaultRoot, { base, head });
  if (output) {
    const reportsRoot = resolve(defaultRoot, ".reports");
    const targetPath = resolve(defaultRoot, output);
    const rel = relative(reportsRoot, targetPath);
    assert.ok(rel && !rel.startsWith("..") && !isAbsolute(rel), "Report output must stay inside .reports/");
    mkdirSync(dirname(targetPath), { recursive: true });
    writeFileSync(targetPath, report.markdown, "utf8");
    console.log(`Impact report written to ${relative(defaultRoot, targetPath).replaceAll("\\", "/")}`);
    return;
  }
  process.stdout.write(report.markdown);
}

if (process.argv[1] && import.meta.url === pathToFileURL(resolve(process.argv[1])).href) {
  await main();
}
