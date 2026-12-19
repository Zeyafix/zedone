import assert from "node:assert/strict";
import { existsSync, mkdirSync, readdirSync, readFileSync, statSync, writeFileSync } from "node:fs";
import { mkdtemp, readFile, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { basename, dirname, extname, isAbsolute, join, relative, resolve } from "node:path";
import { pathToFileURL } from "node:url";
import { checkSources } from "./source-comments.mjs";
import { verifyNotices } from "./package-notices.mjs";

const defaultRoot = resolve(import.meta.dir, "..");
const versions = JSON.parse(readFileSync(resolve(defaultRoot, "scripts/environment-versions.json"), "utf8"));

function normalizeText(text) {
  return text.replace(/\r+\n/g, "\n");
}

function lfBytes(path) {
  return Buffer.byteLength(normalizeText(readFileSync(path, "utf8")), "utf8");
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

  const uiVue = walkFiles(resolve(root, "ui/src"), rel => rel.endsWith(".vue"));
  const uiTs = walkFiles(resolve(root, "ui/src"), rel => rel.endsWith(".ts"));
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
  const uiScenarioScripts = walkFiles(resolve(root, "scripts"), rel => /^check-ui-.*\.mjs$/.test(rel));
  const exchangeScenarioScripts = walkFiles(resolve(root, "scripts"), rel => /^check-.*-exchange\.mjs$/.test(rel));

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
      vue_component_count: uiVue.length,
      vue_components: uiVue,
      ts_module_count: uiTs.length,
      ts_modules: uiTs,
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
      ui_scenario_scripts: uiScenarioScripts,
      exchange_scenario_scripts: exchangeScenarioScripts,
    },
  };
}

function runCargoProbe(root, pkg, targetArgs, testName, marker) {
  const env = { ...process.env, CARGO_TARGET_DIR: resolve(root, "target") };
  const result = Bun.spawnSync(
    [
      "cargo",
      `+${versions.rust}`,
      "test",
      "-p",
      pkg,
      ...targetArgs,
      "--locked",
      "--offline",
      testName,
      "--",
      "--ignored",
      "--exact",
      "--nocapture",
    ],
    { cwd: root, env, stdin: "ignore", stdout: "pipe", stderr: "pipe" },
  );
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
  const report = runCargoProbe(
    root,
    "zedone-storage",
    ["--lib"],
    "impact_counters::emit_impact_counters_json",
    "ZEDONE_IMPACT_COUNTERS_JSON:",
  );
  assert.equal(report.schema_version, 1);
  return report;
}

export function collectNativeUi(root = defaultRoot) {
  const report = runCargoProbe(
    root,
    "zedone-ui",
    ["--test", "workspace_flows"],
    "emit_native_ui_impact_json",
    "ZEDONE_NATIVE_UI_IMPACT_JSON:",
  );
  assert.equal(report.schema_version, 1);
  return report;
}

export function extractDesignTokens(cssText) {
  const readBlock = selector => {
    const escaped = selector.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
    const match = new RegExp(`${escaped}\\s*\\{([\\s\\S]*?)\\}`).exec(cssText);
    if (!match) return {};
    const pairs = [];
    for (const entry of match[1].matchAll(/(--[a-z0-9-]+)\s*:\s*([^;]+);/gi)) {
      pairs.push([entry[1].trim(), entry[2].trim()]);
    }
    return sortedObject(pairs);
  };
  return {
    light: readBlock(":root"),
    dark: readBlock(':root[data-theme="dark"]'),
  };
}

export function collectBundleMetrics(root = defaultRoot) {
  const dist = resolve(root, "ui/dist");
  for (const required of ["index.html", "index.css", "app.js"]) {
    assert.ok(existsSync(resolve(dist, required)), `Missing ui/dist/${required}; run bun run ui:build first`);
  }
  const legalDir = resolve(dist, "legal");
  const legalFiles = sortedObject(
    readdirSync(legalDir)
      .sort((a, b) => a.localeCompare(b, "en"))
      .map(name => [name, lfBytes(resolve(legalDir, name))]),
  );
  return {
    index_html_bytes: lfBytes(resolve(dist, "index.html")),
    index_css_bytes: lfBytes(resolve(dist, "index.css")),
    app_js_bytes: lfBytes(resolve(dist, "app.js")),
    legal_files: legalFiles,
  };
}

async function startFixture(executable, mode, directory) {
  const proc = Bun.spawn([executable, mode, directory], { stdout: "pipe", stderr: "inherit" });
  const reader = proc.stdout.getReader();
  let url = "";
  while (!url.includes("\n")) {
    const { value, done } = await reader.read();
    assert.ok(!done, `shell-fixture ${mode} exited before readiness`);
    url += new TextDecoder().decode(value);
  }
  reader.releaseLock();
  return { proc, url: url.trim() };
}

async function postCommand(url, key, seq, operation, parameters) {
  const id = Array(16).fill(0);
  id[0] = 0x5b;
  id[15] = seq & 0xff;
  id[14] = (seq >> 8) & 0xff;
  const response = await fetch(`${url}/v1/commands/${operation}`, {
    method: "POST",
    headers: { Authorization: `Bearer ${key}`, "Content-Type": "application/json" },
    body: JSON.stringify({ id, operation, parameters }),
  });
  const payload = await response.json();
  assert.equal(payload.status, "ok", `Command ${operation} failed: ${JSON.stringify(payload)}`);
  return payload.result;
}

async function captureDomState(page, scopeSelector = null) {
  await page.waitForFunction(selector => {
    const scope = selector ? document.querySelector(selector) : document.body;
    return Boolean(scope) && !scope.querySelector("[aria-busy='true']");
  }, scopeSelector);
  return page.evaluate(selector => {
    const clean = text => (text || "").replace(/\s+/g, " ").trim();
    const visible = el => {
      if (!el) return false;
      const style = window.getComputedStyle(el);
      if (style.display === "none" || style.visibility === "hidden") return false;
      if (el.closest("[hidden], [aria-hidden='true']")) return false;
      const closedDetails = el.closest("details:not([open])");
      if (closedDetails) {
        const summary = el.closest("summary");
        if (!summary || summary.parentElement !== closedDetails) return false;
      }
      const rect = el.getBoundingClientRect();
      return rect.width > 0 && rect.height > 0;
    };
    const root = selector ? document.querySelector(selector) : document.body;
    if (!root) return { headings: [], buttons: [], summaries: [], links: [], inputs: [], dialogs: [] };
    const collect = (sel, extract) =>
      Array.from(root.querySelectorAll(sel))
        .filter(visible)
        .map(extract)
        .filter(Boolean);
    const labelFor = el => {
      const aria = clean(el.getAttribute("aria-label"));
      if (aria) return aria;
      if (el.id) {
        const lbl = document.querySelector(`label[for="${CSS.escape(el.id)}"]`);
        if (lbl) return clean(lbl.textContent);
      }
      const parentLabel = el.closest("label");
      if (parentLabel) return clean(parentLabel.textContent);
      const placeholder = clean(el.getAttribute("placeholder"));
      if (placeholder) return placeholder;
      return clean(el.getAttribute("name")) || clean(el.getAttribute("type")) || el.tagName.toLowerCase();
    };
    const headings = collect("h1, h2, h3, h4", el => `${el.tagName.toLowerCase()}: ${clean(el.textContent)}`);
    const buttons = collect("button", el => {
      const label = clean(el.getAttribute("aria-label")) || clean(el.textContent);
      if (!label) return "";
      return el.disabled ? `${label} [disabled]` : label;
    });
    const summaries = collect("summary", el => clean(el.textContent));
    const links = collect("a[href]", el => clean(el.textContent) || clean(el.getAttribute("aria-label")));
    const inputs = collect("input, textarea, select", el => {
      const tag = el.tagName.toLowerCase();
      const kind = tag === "input" ? el.getAttribute("type") || "text" : tag;
      return `${kind}: ${labelFor(el)}`;
    });
    const dialogs = collect("[role='dialog']", el => {
      const title = el.querySelector("h1, h2, h3, [data-reka-dialog-title]");
      return clean(title?.textContent) || clean(el.getAttribute("aria-label")) || "dialog";
    });
    return { headings, buttons, summaries, links, inputs, dialogs };
  }, scopeSelector);
}

async function captureSettingsStatic(page) {
  return page.evaluate(() => {
    const clean = text => (text || "").replace(/\s+/g, " ").trim();
    const sections = {};
    for (const [key, headingId] of [
      ["appearance", "appearance-title"],
      ["local_access", "access-title"],
      ["legal_notices", "licenses-title"],
    ]) {
      const heading = document.getElementById(headingId);
      const section = heading?.closest("section");
      if (!section) continue;
      const headings = Array.from(section.querySelectorAll("h2, h3, h4")).map(el => `${el.tagName.toLowerCase()}: ${clean(el.textContent)}`);
      const buttons = Array.from(section.querySelectorAll("button")).map(el => clean(el.textContent));
      const summaries = Array.from(section.querySelectorAll("summary")).map(el => clean(el.textContent));
      const inputs = Array.from(section.querySelectorAll("input, select")).map(el => {
        const label = el.closest("label");
        return `${el.getAttribute("type") || el.tagName.toLowerCase()}: ${clean(label?.textContent) || clean(el.getAttribute("name"))}`;
      });
      sections[key] = { headings, buttons, summaries, inputs };
    }
    return sections;
  });
}

export async function collectUiStates(root = defaultRoot, { visualDir = null, ensureBuilt = false } = {}) {
  const env = { ...process.env, CARGO_TARGET_DIR: resolve(root, "target") };
  if (ensureBuilt && !existsSync(resolve(root, "ui/dist/app.js"))) {
    const build = Bun.spawnSync([process.execPath, "run", "ui:build"], { cwd: root, env, stdin: "ignore", stdout: "inherit", stderr: "inherit" });
    assert.equal(build.exitCode, 0, "ui:build failed during impact collection");
  }
  const suffix = process.platform === "win32" ? ".exe" : "";
  const fixtureExe = resolve(env.CARGO_TARGET_DIR, `debug/examples/shell-fixture${suffix}`);
  if (!existsSync(fixtureExe)) {
    if (!ensureBuilt) throw new Error(`Missing ${fixtureExe}; build shell-fixture or run bun scripts/impact.mjs --update --ui`);
    const built = Bun.spawnSync(
      ["cargo", `+${versions.rust}`, "build", "--manifest-path", "ui/src-tauri/Cargo.toml", "--example", "shell-fixture", "--locked", "--offline"],
      { cwd: root, env, stdin: "ignore", stdout: "inherit", stderr: "inherit" },
    );
    assert.equal(built.exitCode, 0, "Failed to build shell-fixture");
  }

  const bundle = collectBundleMetrics(root);
  const designTokens = extractDesignTokens(normalizeText(readFileSync(resolve(root, "ui/src/style.css"), "utf8")));

  const mainDir = await mkdtemp(resolve(tmpdir(), "zedone-impact-main-"));
  const conflictDir = await mkdtemp(resolve(tmpdir(), "zedone-impact-conflicts-"));
  let mainFixture, conflictFixture, browser;
  try {
    mainFixture = await startFixture(fixtureExe, "--serve", mainDir);
    const session = JSON.parse(await readFile(resolve(mainDir, "local-session.json"), "utf8"));
    let seq = 1;
    const spaceId = "1".padStart(32, "0");
    const col1 = "2".padStart(32, "0");
    const col2 = "3".padStart(32, "0");
    const card1 = "4".padStart(32, "0");
    const card2 = "5".padStart(32, "0");
    const card3 = "6".padStart(32, "0");
    const tag1 = "7".padStart(32, "0");
    await postCommand(mainFixture.url, session.key, seq++, "space.create", { space: spaceId, name: "Impact Space" });
    await postCommand(mainFixture.url, session.key, seq++, "column.create", { space: spaceId, column: col1, name: "Backlog" });
    await postCommand(mainFixture.url, session.key, seq++, "column.create", { space: spaceId, column: col2, name: "Done" });
    await postCommand(mainFixture.url, session.key, seq++, "card.create", { space: spaceId, card: card1, column: col1, title: "Card Alpha", description: "Baseline note for **Alpha**." });
    await postCommand(mainFixture.url, session.key, seq++, "card.create", { space: spaceId, card: card2, column: col2, title: "Card Beta", description: "Secondary card body." });
    const c3 = await postCommand(mainFixture.url, session.key, seq++, "card.create", { space: spaceId, card: card3, column: col1, title: "Trashed Gamma", description: "Card moved to trash." });
    await postCommand(mainFixture.url, session.key, seq++, "tag.create", { space: spaceId, tag: tag1, name: "Core" });
    const c1Fresh = await postCommand(mainFixture.url, session.key, seq++, "card.read", { space: spaceId, card: card1 });
    const t1Fresh = await postCommand(mainFixture.url, session.key, seq++, "tag.read", { space: spaceId, tag: tag1 });
    await postCommand(mainFixture.url, session.key, seq++, "card.set_tag", { space: spaceId, card: card1, tag: tag1, present: true, expected: c1Fresh.version, expected_tag: t1Fresh.version });
    const c3Fresh = await postCommand(mainFixture.url, session.key, seq++, "card.read", { space: spaceId, card: card3 });
    await postCommand(mainFixture.url, session.key, seq++, "card.trash", { space: spaceId, card: card3, expected: c3Fresh.version || c3.version });

    conflictFixture = await startFixture(fixtureExe, "--serve-conflicts", conflictDir);

    const { chromium } = await import("playwright");
    browser = await chromium.launch();
    if (visualDir) mkdirSync(visualDir, { recursive: true });

    const screens = {
      spaces_list: {},
      board: {},
      card_editor: {},
      search: {},
      trash: {},
      conflicts: {},
      settings_static: {},
    };

    for (const [viewportName, viewportOpts] of [
      ["desktop", { viewport: { width: 1280, height: 900 }, isMobile: false, hasTouch: false }],
      ["touch", { viewport: { width: 360, height: 760 }, isMobile: true, hasTouch: true }],
    ]) {
      const context = await browser.newContext(viewportOpts);
      const page = await context.newPage();
      const pageErrors = [];
      page.on("pageerror", err => pageErrors.push(err.message));
      try {
        await page.goto(`${mainFixture.url}/#/spaces`);
        await page.getByText("Impact Space", { exact: true }).waitFor();
        screens.spaces_list[viewportName] = await captureDomState(page);
        if (visualDir) await page.screenshot({ path: resolve(visualDir, `spaces-list-${viewportName}.png`), fullPage: true });

        await page.goto(`${mainFixture.url}/#/spaces/${spaceId}`);
        await page.getByText("Card Alpha", { exact: true }).waitFor();
        screens.board[viewportName] = await captureDomState(page);
        if (visualDir) await page.screenshot({ path: resolve(visualDir, `board-${viewportName}.png`), fullPage: true });

        await page.getByRole("button", { name: "Card Alpha", exact: true }).click();
        await page.locator(".card-editor .card-content").waitFor();
        screens.card_editor[viewportName] = await captureDomState(page, "[role='dialog']");
        if (visualDir) await page.screenshot({ path: resolve(visualDir, `card-editor-${viewportName}.png`), fullPage: true });
        await page.keyboard.press("Escape");
        await page.locator("[role='dialog']").waitFor({ state: "hidden" });

        await page.getByRole("button", { name: "Поиск карточек", exact: true }).click();
        const searchInput = page.locator("section.search-panel textarea[name='query']");
        await searchInput.fill("Alpha");
        await page.locator("section.search-panel").getByRole("button", { name: "Найти", exact: true }).click();
        await page.locator("section.search-panel").getByText("Card Alpha", { exact: true }).waitFor();
        screens.search[viewportName] = await captureDomState(page, "section.search-panel");
        if (visualDir) await page.screenshot({ path: resolve(visualDir, `search-${viewportName}.png`), fullPage: true });
        await page.getByRole("button", { name: "Закрыть поиск", exact: true }).click();

        await page.getByRole("button", { name: "Корзина карточек", exact: true }).click();
        await page.getByText("Trashed Gamma", { exact: true }).waitFor();
        screens.trash[viewportName] = await captureDomState(page);
        if (visualDir) await page.screenshot({ path: resolve(visualDir, `trash-${viewportName}.png`), fullPage: true });

        await page.goto(`${mainFixture.url}/#/settings`);
        await page.locator("#appearance-title").waitFor();
        await page.locator("#licenses-title").waitFor();
        screens.settings_static[viewportName] = await captureSettingsStatic(page);
        if (visualDir) await page.screenshot({ path: resolve(visualDir, `settings-${viewportName}.png`), fullPage: true });

        await page.goto(`${conflictFixture.url}/#/spaces`);
        await page.locator('[data-space="000000000000000000000000000000c9"]').waitFor();
        screens.conflicts[viewportName] = await captureDomState(page);
        if (visualDir) await page.screenshot({ path: resolve(visualDir, `conflicts-${viewportName}.png`), fullPage: true });

        assert.deepEqual(pageErrors, [], `UI page errors on ${viewportName}: ${pageErrors.join("; ")}`);
      } finally {
        await context.close();
      }
    }

    return {
      schema_version: 1,
      bundle,
      design_tokens: designTokens,
      screens,
    };
  } finally {
    await browser?.close();
    if (mainFixture) {
      mainFixture.proc.kill();
      await mainFixture.proc.exited;
    }
    if (conflictFixture) {
      conflictFixture.proc.kill();
      await conflictFixture.proc.exited;
    }
    await rm(mainDir, { recursive: true, force: true });
    await rm(conflictDir, { recursive: true, force: true });
  }
}

export function compareBenchmarks(beforeReport, afterReport) {
  const compareGroup = (beforeObj, afterObj) => {
    const out = {};
    for (const key of Object.keys(afterObj).sort((a, b) => a.localeCompare(b, "en"))) {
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
    ui_build: compareGroup(beforeReport.ui_build, afterReport.ui_build),
  };
}

export function runBenchmark(root = defaultRoot, { output = null, compare = null } = {}) {
  const reportsRoot = resolve(root, ".reports");
  const targetPath = resolve(root, output || ".reports/impact-bench.yaml");
  const rel = relative(reportsRoot, targetPath);
  assert.ok(rel && !rel.startsWith("..") && !isAbsolute(rel), "Benchmark output must stay inside .reports/");
  mkdirSync(dirname(targetPath), { recursive: true });

  const gitSha = Bun.spawnSync(["git", "rev-parse", "--short", "HEAD"], { cwd: root, stdout: "pipe", stderr: "pipe" }).stdout.toString().trim() || "unknown";
  const storageBench = runCargoProbe(
    root,
    "zedone-storage",
    ["--lib"],
    "impact_counters::emit_impact_bench_json",
    "ZEDONE_IMPACT_BENCH_JSON:",
  );

  const buildStart = performance.now();
  const uiBuild = Bun.spawnSync([process.execPath, "run", "ui:build"], { cwd: root, stdin: "ignore", stdout: "pipe", stderr: "pipe" });
  assert.equal(uiBuild.exitCode, 0, `ui:build failed during benchmark:\n${uiBuild.stderr.toString()}`);
  const uiBuildMs = Math.round((performance.now() - buildStart) * 100) / 100;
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
    ui_build: {
      build_ms: uiBuildMs,
      app_js_bytes: lfBytes(resolve(root, "ui/dist/app.js")),
      index_css_bytes: lfBytes(resolve(root, "ui/dist/index.css")),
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
  selected = ["quality", "perf-counters", "ui-states", "native-ui"],
  { update = false, visualDir = null } = {},
) {
  const impactDir = resolve(root, "impact");
  mkdirSync(impactDir, { recursive: true });
  const producers = {
    quality: () => collectQuality(root),
    "perf-counters": () => collectPerfCounters(root),
    "ui-states": () => collectUiStates(root, { visualDir, ensureBuilt: update }),
    "native-ui": () => collectNativeUi(root),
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

async function main() {
  const args = Bun.argv.slice(2);
  let mode = null;
  let scope = "all";
  let output = null;
  let compare = null;
  for (let i = 0; i < args.length; i++) {
    const arg = args[i];
    if (["--check", "--update", "--bench", "--visual"].includes(arg)) {
      assert.ok(!mode, "Specify only one mode: --check, --update, --bench, or --visual");
      mode = arg;
    } else if (arg === "--core") {
      scope = "core";
    } else if (arg === "--ui") {
      scope = "ui";
    } else if (arg === "--native") {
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
  assert.ok(mode, "Usage: bun scripts/impact.mjs <--check|--update|--bench|--visual> [--core|--ui] [--output PATH] [--compare PATH]");

  if (mode === "--bench") {
    const result = runBenchmark(defaultRoot, { output, compare });
    console.log(`Benchmark report written to ${relative(defaultRoot, result.path).replaceAll("\\", "/")}`);
    if (result.report.comparison) {
      console.log(toYaml({ comparison: result.report.comparison }));
    }
    return;
  }

  if (mode === "--visual") {
    const visualDir = resolve(defaultRoot, output || ".reports/impact-visual");
    const rel = relative(resolve(defaultRoot, ".reports"), visualDir);
    assert.ok(rel && !rel.startsWith("..") && !isAbsolute(rel), "Visual output must stay inside .reports/");
    await collectUiStates(defaultRoot, { visualDir, ensureBuilt: true });
    console.log(`Visual screenshots written to ${relative(defaultRoot, visualDir).replaceAll("\\", "/")}`);
    return;
  }

  const selected =
    scope === "core"
      ? ["quality", "perf-counters", "native-ui"]
      : scope === "ui"
        ? ["ui-states"]
        : scope === "native"
          ? ["native-ui"]
          : ["quality", "perf-counters", "ui-states", "native-ui"];
  await verifySnapshots(defaultRoot, selected, { update: mode === "--update" });
}

if (process.argv[1] && import.meta.url === pathToFileURL(resolve(process.argv[1])).href) {
  await main();
}
