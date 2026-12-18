import assert from "node:assert/strict";
import { mkdtemp, readFile, rename, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { resolve } from "node:path";
import { chromium } from "playwright";
import { checkWorkspace } from "./check-ui-workspace.mjs";
import { checkSpaceTransfer } from "./check-ui-space-transfer.mjs";
import { checkRecovery } from "./check-ui-recovery.mjs";
import { checkReinstallation } from "./check-ui-reinstallation.mjs";
import { checkDailyBackups } from "./check-ui-backups.mjs";
import { checkUpdates } from "./check-ui-updates.mjs";
import { checkInitialSetup } from "./check-ui-setup.mjs";
import { checkLicenses } from "./check-ui-licenses.mjs";
import { checkBackupCatalog } from "./check-ui-backup-catalog.mjs";
import { checkCards } from "./check-ui-cards.mjs";
import { checkEditor } from "./check-ui-editor.mjs";
import { checkCardMarkdown } from "./check-ui-markdown.mjs";
import { checkNativeControls, withoutVisibilityApi, checkShellFailureDiagnostics } from "./check-ui-native-controls.mjs";
import { checkBoardMoves } from "./check-ui-moves.mjs";
import { checkTags } from "./check-ui-tags.mjs";
import { checkSearch } from "./check-ui-search.mjs";
import { checkSearchTrace } from "./check-search-trace.mjs";
import { checkSearchConflicts } from "./check-ui-search-conflicts.mjs";
import { checkTrash } from "./check-ui-trash.mjs";
import { checkHistory } from "./check-ui-history.mjs";
import { checkHistoryCleanup } from "./check-ui-history-cleanup.mjs";
import { checkAccessibility } from "./check-ui-accessibility.mjs";
import { nativeControls } from "./check-ui-android-scenarios.mjs";
import { checkWorkspaceTouchHost } from "./check-ui-workspace-touch.mjs";
import { checkNameConflicts } from "./check-ui-name-conflicts.mjs";
import { checkTextConflicts } from "./check-ui-text-conflicts.mjs";
import { checkFieldConflicts } from "./check-ui-field-conflicts.mjs";
import { checkCardDeletion } from "./check-ui-card-deletion.mjs";
import { checkContainerDeletion } from "./check-ui-container-deletion.mjs";
import { checkTagConflicts } from "./check-ui-tag-conflicts.mjs";
import { checkTagCollisions } from "./check-ui-tag-collisions.mjs";
import { checkPlacementConflicts } from "./check-ui-placement-conflicts.mjs";
import { checkPositionConflicts } from "./check-ui-position-conflicts.mjs";
import { checkColumnPositions } from "./check-ui-column-positions.mjs";
import { shellDiagnosticState, observeShellReads, observeShellReadLifecycle, withShellFailureDiagnostics } from "./check-ui-diagnostics.mjs";

const root = resolve(import.meta.dir, "..");
const mode = Bun.argv[2];
assert.ok(Bun.argv.length <= 3 && [undefined, "--main", "--conflicts"].includes(mode));
async function checkBrowserSlice(slice) {
  const setup = slice === undefined || slice === "setup";
  const workspace = slice === undefined || slice === "workspace";
  const editor = slice === undefined || slice === "editor";
  const board = slice === undefined || slice === "board";
  const touch = slice === undefined || slice === "touch";
  const needsSharedFixture = mode !== "--conflicts" && slice !== "setup";
  const directory = needsSharedFixture ? await mkdtemp(resolve(tmpdir(), "zedone-ui-")) : undefined;
  const suffix = process.platform === "win32" ? ".exe" : "";
  const target = resolve(process.env.CARGO_TARGET_DIR || resolve(root, "target"));
  async function checkConflicts(browser) {
    const binary = resolve(target, `debug/examples/shell-fixture${suffix}`);
    const tasks = [
      () => checkWorkspaceTouchHost(browser, binary),
      () => checkNameConflicts(browser, binary),
      () => checkSearchConflicts(browser, binary),
      () => checkTextConflicts(browser, binary),
      () => checkFieldConflicts(browser, binary),
      () => checkCardDeletion(browser, binary),
      () => checkContainerDeletion(browser, binary),
      () => checkTagConflicts(browser, binary),
      () => checkTagCollisions(browser, binary),
      () => checkPlacementConflicts(browser, binary),
      () => checkColumnPositions(browser, binary),
      () => checkPositionConflicts(browser, binary),
    ];
    const failures = [];
    let next = 0;
    await Promise.all(Array.from({ length: Math.min(3, tasks.length) }, async () => {
      while (next < tasks.length) {
        const task = tasks[next++];
        try { await task(); }
        catch (error) { failures.push(error); }
      }
    }));
    if (failures.length) throw new AggregateError(failures, "Conflict browser scenarios failed");
  }
  const fixture = needsSharedFixture ? Bun.spawn([resolve(target, `debug/examples/shell-fixture${suffix}`), "--serve", directory], {
    stdout: "pipe", stderr: "inherit", env: { ...process.env, ZEDONE_CLOCK_DIAGNOSTICS: "1" },
  }) : undefined;
  let browser;
  let diagnosticPage;
  let diagnosticReads;
  let failureReported = false;
  try {
    let url, sessionPath, originalSession;
    if (needsSharedFixture) {
      const reader = fixture.stdout.getReader();
      let address = "";
      while (!address.includes("\n")) {
        const { value, done } = await reader.read();
        assert.ok(!done, "fixture exited before readiness");
        address += new TextDecoder().decode(value);
      }
      reader.releaseLock();
      url = address.trim();
      assert.match(url, /^http:\/\/127\.0\.0\.1:\d+$/);
      sessionPath = resolve(directory, "local-session.json");
      originalSession = await readFile(sessionPath);
    }
    const paths = process.env.UI_BROWSER_PATHS ? JSON.parse(process.env.UI_BROWSER_PATHS) : [undefined];
    for (const executablePath of paths) {
      const launchOptions = { executablePath, headless: true, args: ["--disable-frame-rate-limit"] };
      browser = await chromium.launch(launchOptions);
      console.log(`UI browser: ${browser.version()}`);
      if (mode === "--conflicts") {
        await checkConflicts(browser);
        await browser.close();
        browser = undefined;
        console.log('UI workspace/conflicts/positions passed.');
        continue;
      }
      if (setup) {
        await checkInitialSetup(browser, resolve(target, `debug/serve-shell${suffix}`));
        await checkUpdates(browser, resolve(target, `debug/examples/update-fixture${suffix}`));
        await checkSpaceTransfer(browser, resolve(target, `debug/examples/shell-fixture${suffix}`));
        await checkRecovery(browser, resolve(target, `debug/examples/shell-fixture${suffix}`));
        await checkReinstallation(browser, resolve(target, `debug/examples/shell-fixture${suffix}`));
        await checkDailyBackups(browser, resolve(target, `debug/examples/shell-fixture${suffix}`));
        await checkBackupCatalog(browser, resolve(target, `debug/examples/shell-fixture${suffix}`));
      }
      if (!needsSharedFixture) {
        await browser.close();
        browser = undefined;
        console.log(`UI main slice ${slice} passed.`);
        continue;
      }
      if (workspace) {
        await checkNativeControls(browser);
        await checkSearchTrace(browser);
        await checkShellFailureDiagnostics(browser, url, JSON.parse(originalSession.toString()).key);
      }
      if (setup || workspace) {
        await browser.close();
        browser = await chromium.launch(launchOptions);
      }
      const context = await browser.newContext({ viewport: { width: 1280, height: 900 }, colorScheme: "light" });
      const page = await context.newPage();
      diagnosticPage = page;
      const reads = observeShellReads(page);
      diagnosticReads = reads;
      const errors = [];
      const external = [];
      page.on("pageerror", error => { errors.push(error.message); console.error("UI page error:", error.message); });
      page.on("response", async response => {
        const path = new URL(response.url()).pathname;
        if (!path.startsWith("/v1/commands/")) return;
        const body = await response.json().catch(() => undefined);
        if (body?.status === "error") console.error("UI API error:", path, body.error?.code);
      });
      page.on("requestfailed", request => console.error("UI request failed:", new URL(request.url()).pathname, request.failure()?.errorText));
      page.on("request", request => { if (!request.url().startsWith(url)) external.push(request.url()); });
      await page.goto(url);
      await page.getByRole("heading", { name: "Доступ подтверждён", exact: true }).waitFor();
      const configuredDiagnostic = await shellDiagnosticState(page);
      assert.equal(configuredDiagnostic.session, "configured");
      assert.equal(configuredDiagnostic.connection, "Доступ подтверждён");
      assert.ok(!JSON.stringify(configuredDiagnostic).includes(JSON.parse(originalSession.toString()).key), "diagnostics must not expose credentials");
      if (board && process.env.UI_SCREENSHOT_DIRECTORY) await page.screenshot({ path: resolve(process.env.UI_SCREENSHOT_DIRECTORY, "shell-desktop.png"), fullPage: true });
      assert.equal(await page.evaluate(() => localStorage.length), 0, "no cached notes, rights, keys or lists");
      if (workspace) {
        await checkLicenses(page);
        await checkWorkspace(page, url, JSON.parse(originalSession.toString()));
        await checkCards(page, url, JSON.parse(originalSession.toString()));
      }
      if (editor) {
        await checkEditor(page, url, JSON.parse(originalSession.toString()));
      }
      if (board) {
        await checkBoardMoves(page);
        await checkTags(page);
        await checkSearch(page);
        await checkTrash(page);
        await checkHistory(page);
        await checkHistoryCleanup(page);
        await checkAccessibility(page);
      }
      if (touch) {
        const movesTouchContext = await browser.newContext({ viewport: { width: 360, height: 760 }, colorScheme: "dark", hasTouch: true, isMobile: true });
        try {
          const movesTouchPage = await movesTouchContext.newPage();
          const touchDetails = { label: "host touch", stage: "startup", reads: observeShellReads(movesTouchPage), readLifecycle: observeShellReadLifecycle(movesTouchPage) };
          await withShellFailureDiagnostics(movesTouchPage, touchDetails, async () => {
            movesTouchPage.on("pageerror", error => errors.push(error.message));
            await movesTouchPage.goto(url);
            await withoutVisibilityApi(movesTouchPage);
            const { tap, fill } = await nativeControls(movesTouchPage);
            for (const [stage, check, controls] of [
              ["moves", checkBoardMoves, { tap }],
              ["tags", checkTags, { tap, fill }],
              ["search", checkSearch, { tap, fill }],
              ["trash", checkTrash, { tap }],
              ["history", checkHistory, { tap, fill }],
              ["history cleanup", checkHistoryCleanup, { tap }],
              ["accessibility", checkAccessibility, { tap }],
            ]) { touchDetails.stage = stage; await check(movesTouchPage, controls); }
          }).catch(error => { failureReported = true; throw error; });
        } finally { await movesTouchContext.close(); }
        assert.deepEqual(external, []);
        const markdownContext = await browser.newContext({ viewport: { width: 360, height: 760 }, colorScheme: "dark" });
        try {
          const markdownPage = await markdownContext.newPage();
          markdownPage.on("pageerror", error => errors.push(error.message));
          await markdownPage.goto(url);
          await checkCardMarkdown(markdownPage);
          assert.equal(await markdownPage.evaluate(() => document.documentElement.scrollWidth <= innerWidth), true);
        } finally { await markdownContext.close(); }
      }
      if (board) {
        await page.getByRole("link", { name: "Настройки", exact: true }).click();
        await page.getByRole("heading", { level: 1, name: "Настройки" }).waitFor();
        await page.getByRole("radio", { name: "Тёмная", exact: true }).check();
        assert.equal(await page.locator("html").getAttribute("data-theme"), "dark");
        await page.reload();
        assert.equal(await page.locator("html").getAttribute("data-theme"), "dark");
        await page.getByRole("radio", { name: "Светлая", exact: true }).check();
        assert.equal(await page.locator("html").getAttribute("data-theme"), "light");
        await page.getByRole("radio", { name: "Как на устройстве", exact: true }).check();
        await page.emulateMedia({ colorScheme: "dark", reducedMotion: "reduce" });
        await page.waitForFunction(() => document.documentElement.dataset.theme === "dark");
        assert.equal(await page.evaluate(() => localStorage.length), 0, "system choice removes preference");
        await page.getByRole("link", { name: "Пространства", exact: true }).click();
        await page.goBack();
        await page.getByRole("heading", { name: "Настройки", level: 1 }).waitFor();
        assert.equal(await page.getByRole("heading", { name: "Настройки", level: 1 }).evaluate(el => el === document.activeElement), true);
        let cleanupReached = false, themeReached = false;
        for (let tab = 0; tab < 50 && !themeReached; tab++) {
          await page.keyboard.press("Tab");
          const focused = await page.evaluate(() => ({ text: document.activeElement?.textContent?.trim(), type: document.activeElement?.getAttribute("type") }));
          cleanupReached ||= focused.text === "Обновить состав очистки";
          themeReached = focused.type === "radio";
        }
        assert.equal(cleanupReached, true, "Keyboard navigation reaches installation cleanup");
        assert.equal(themeReached, true, "Keyboard navigation leaves cleanup and reaches the theme choices");

        await page.setViewportSize({ width: 360, height: 760 });
        await page.getByRole("button", { name: "Меню", exact: true }).click();
        const dialog = page.getByRole("dialog");
        await dialog.waitFor();
        await page.keyboard.press("Escape");
        assert.equal(await page.getByRole("button", { name: "Меню", exact: true }).evaluate(el => el === document.activeElement), true);
        await page.getByRole("button", { name: "Меню", exact: true }).click();
        await dialog.getByRole("link", { name: "Пространства", exact: true }).click();
        await page.getByRole("heading", { name: "Пространства", level: 1 }).waitFor();
        assert.equal(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth), true);
        assert.equal(await page.getByRole("heading", { name: "Пространства", level: 1 }).evaluate(el => el === document.activeElement), true);
        if (process.env.UI_SCREENSHOT_DIRECTORY) await page.screenshot({ path: resolve(process.env.UI_SCREENSHOT_DIRECTORY, "shell-mobile.png"), fullPage: true });
        await page.evaluate(() => { document.documentElement.style.fontSize = "200%"; });
        assert.equal(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth), true);
        await page.evaluate(() => { document.documentElement.style.fontSize = ""; });

        await rename(sessionPath, `${sessionPath}.saved`);
        await page.getByRole("button", { name: "Проверить снова", exact: true }).click();
        await page.getByRole("heading", { name: "Доступ не настроен", exact: true }).waitFor();
        const unconfiguredDiagnostic = await shellDiagnosticState(page);
        assert.equal(unconfiguredDiagnostic.session, "unconfigured");
        assert.equal(unconfiguredDiagnostic.connection, "Доступ не настроен");
        await rename(`${sessionPath}.saved`, sessionPath);
        const invalid = JSON.parse(originalSession.toString());
        invalid.key = "0".repeat(64);
        await writeFile(sessionPath, JSON.stringify(invalid));
        await page.getByRole("button", { name: "Проверить снова", exact: true }).click();
        await page.getByRole("heading", { name: "Нет доступа", exact: true }).waitFor();
        await writeFile(sessionPath, "{");
        await page.getByRole("button", { name: "Проверить снова", exact: true }).click();
        await page.getByRole("heading", { name: "Не удалось связаться с ядром", exact: true }).waitFor();
        await writeFile(sessionPath, originalSession);
        await page.getByRole("button", { name: "Проверить снова", exact: true }).click();
        await page.getByRole("heading", { name: "Доступ подтверждён", exact: true }).waitFor();

        await page.route("**/v1/commands/space.list", route => route.fulfill({ json: { status: "ok", result: {} } }));
        await page.getByRole("button", { name: "Проверить снова", exact: true }).click();
        await page.getByRole("heading", { name: "Не удалось связаться с ядром", exact: true }).waitFor();
        await page.unroute("**/v1/commands/space.list");
        assert.deepEqual(errors, []);
        assert.deepEqual(external, []);

        const blocked = await browser.newContext();
        await blocked.addInitScript(() => {
          Object.defineProperty(window, "localStorage", { get() { throw new DOMException("blocked", "SecurityError"); } });
        });
        const blockedPage = await blocked.newPage();
        await blockedPage.goto(`${url}/#/settings`);
        await blockedPage.getByRole("radio", { name: "Тёмная", exact: true }).check();
        await blockedPage.getByRole("status").filter({ hasText: "Тема применена" }).waitFor();
        assert.equal(await blockedPage.locator("html").getAttribute("data-theme"), "dark");
        await blocked.close();
      }
      assert.deepEqual(errors, []);
      assert.deepEqual(external, []);
      await context.close();
      if (!mode) await checkConflicts(browser);
      await browser.close();
      browser = undefined;
      console.log(slice ? `UI main slice ${slice} passed.` : "UI lifecycle, navigation/focus, themes/restart/system/reset, storage failure, genuine HTTP allow/deny/unconfigured, delivery fault passed.");
    }
  } catch (error) {
    if (!failureReported) await withShellFailureDiagnostics(diagnosticPage,
      { label: `host ${slice || mode || "all"}`, stage: "main scenario", reads: diagnosticReads }, async () => { throw error; });
    throw error;
  } finally {
    await browser?.close();
    if (fixture) {
      fixture.kill();
      await fixture.exited;
    }
    if (directory) {
      assert.ok(directory.startsWith(resolve(tmpdir(), "zedone-ui-")));
      await rm(directory, { recursive: true });
    }
  }
}

async function checkMainSlices(check) {
  const results = await Promise.allSettled(["setup", "workspace", "editor", "board", "touch"].map(async slice => check(slice)));
  const errors = results.filter(result => result.status === "rejected").map(result => result.reason);
  if (errors.length) throw new AggregateError(errors, "Main browser slices failed");
}
if (mode === "--main") await checkMainSlices(checkBrowserSlice);
else await checkBrowserSlice();
