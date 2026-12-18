import assert from "node:assert/strict";
import { mkdtemp, readFile, readdir, mkdir, rm, stat, writeFile } from "node:fs/promises";
import { resolve } from "node:path";
import { tmpdir } from "node:os";
import { createHash } from "node:crypto";
import { chromium } from "playwright";
import { readPending } from "./ui-pending.mjs";

const root = resolve(import.meta.dir, "..");
const reports = resolve(root, "docs/reports/ui-installation-cleanup");
await mkdir(reports, { recursive: true });
const binary = resolve(process.env.CARGO_TARGET_DIR || resolve(root, "target"), `debug/examples/cleanup-fixture${process.platform === "win32" ? ".exe" : ""}`);
async function tree(path) {
  const result = [];
  for (const name of (await readdir(path)).sort()) {
    const child = resolve(path, name);
    result.push([name, (await stat(child)).isDirectory() ? await tree(child) : createHash("sha256").update(await readFile(child)).digest("hex")]);
  }
  return result;
}
const paths = process.env.UI_BROWSER_PATHS ? JSON.parse(process.env.UI_BROWSER_PATHS) : [undefined];
async function runCleanupCase(browser, touch, working, copies) {
  const directory = await mkdtemp(resolve(tmpdir(), "zedone-cleanup-ui-"));
  const fixture = Bun.spawn([binary, "--serve", directory], { stdout: "pipe", stderr: "inherit" });
  let context, page, releaseUpdates;
  try {
    const reader = fixture.stdout.getReader(); let address = "";
    while (!address.includes("\n")) { const next = await reader.read(); assert.ok(!next.done, "Fixture readiness"); address += new TextDecoder().decode(next.value); }
    reader.releaseLock(); address = address.trim(); assert.match(address, /^http:\/\/127\.0\.0\.1:\d+$/);
    const backups = resolve(directory, "zedone.sqlite.backups");
    const originalCopies = await tree(backups);
    const otherDevice = await tree(resolve(directory, "other-device"));
    const exported = await readFile(resolve(directory, "manual-export.zedone"));
    context = await browser.newContext({ viewport: touch ? { width: 412, height: 860 } : { width: 1280, height: 900 }, hasTouch: touch, isMobile: touch });
    page = await context.newPage();
    page.setDefaultTimeout(30000);
    page.on("pageerror", error => console.error(error.message));
    let credentialReady = false, holdUpdates = false;
    const updatesGate = new Promise(resolve => { releaseUpdates = resolve; });
    await page.route("**/host/maintenance-session", route => credentialReady ? route.continue() : route.fulfill({ status: 503, body: "null" }));
    await page.route("**/v1/commands/updates.execute", async route => {
      if (JSON.parse(route.request().postData()).parameters.action === "inspect") {
        if (holdUpdates) await updatesGate;
        else await new Promise(done => setTimeout(done, 1500));
      }
      await route.continue();
    });
    await page.goto(`${address}/#/settings`);
    const panel = page.locator(".installation-cleanup");
    await panel.getByRole("heading", { name: "Очистка этой установки", exact: true }).waitFor();
    await panel.getByRole("alert").waitFor();
    credentialReady = true;
    await panel.getByRole("button", { name: "Обновить состав очистки", exact: true }).click();
    const work = panel.getByRole("checkbox", { name: "Удалить рабочие данные этой установки", exact: true });
    const automatic = panel.getByRole("checkbox", { name: "Удалить автоматические копии этой установки", exact: true });
    const prepare = panel.getByRole("button", { name: "Подготовить очистку", exact: true });
    async function updatesReady() {
      await page.locator('.connection-indicator[data-state="ready"]').waitFor({ state: "attached" });
      await page.locator(".update-fields:enabled").waitFor();
      await page.locator('[aria-labelledby="updates-title"][aria-busy="false"]').waitFor();
    }
    async function selectionReady() {
      await updatesReady();
      await panel.locator("fieldset:enabled").waitFor();
    }
    await selectionReady();
    assert.equal(await work.isChecked(), false); assert.equal(await automatic.isChecked(), false); assert.equal(await prepare.isDisabled(), true);
    await page.evaluate(() => { localStorage.setItem("cleanup-preserved-setting", "chosen"); localStorage.setItem("zedone.pending.v1.cleanup-test.normal", "normal pending action"); });
    await page.evaluate(() => new Promise((resolve, reject) => {
      const request = indexedDB.open("zedone.pending.v2", 1);
      request.onerror = () => reject(request.error);
      request.onsuccess = () => {
        const database = request.result;
        const transaction = database.transaction("intentions", "readwrite");
        transaction.objectStore("intentions").put("normal IndexedDB action", "cleanup-test.normal");
        transaction.oncomplete = () => { database.close(); resolve(); };
        transaction.onabort = () => { database.close(); reject(transaction.error); };
      };
    }));
    await work.setChecked(working); await automatic.setChecked(copies); await prepare.click();
    await panel.getByRole("heading", { name: "Состав очистки подготовлен", exact: true }).waitFor();
    assert.deepEqual(await tree(backups), originalCopies);
    await panel.getByRole("button", { name: "Подтвердить очистку", exact: true }).click();
    const dialog = page.getByRole("dialog");
    assert.equal(await dialog.getByRole("button", { name: "Очистить окончательно", exact: true }).isDisabled(), true);
    await dialog.getByRole("button", { name: "Отмена", exact: true }).click();
    await panel.getByRole("button", { name: "Отменить подготовку очистки", exact: true }).click();
    await panel.getByText("Подготовка отменена. Файлы не удалены.", { exact: true }).waitFor();
    assert.deepEqual(await tree(backups), originalCopies);
    assert.equal(await page.evaluate(() => localStorage.getItem("cleanup-preserved-setting")), "chosen");
    await selectionReady();
    await work.setChecked(working); await automatic.setChecked(copies); await prepare.click();
    await panel.getByRole("heading", { name: "Состав очистки подготовлен", exact: true }).waitFor();
    const requests = []; let lose = true;
    await page.route("**/v1/commands/installation.cleanup", async route => {
      const body = route.request().postData();
      if (JSON.parse(body).parameters.action === "apply") {
        requests.push(body);
        if (lose) { await route.fetch(); await route.abort("failed"); return; }
        await new Promise(done => setTimeout(done, 1500));
      }
      await route.continue();
    });
    await panel.getByRole("button", { name: "Подтвердить очистку", exact: true }).click();
    await dialog.getByRole("checkbox", { name: "Понимаю риск потери последней копии и подтверждаю показанный состав", exact: true }).check();
    await page.screenshot({ path: resolve(reports, `${working}-${copies}-${touch ? "touch" : "desktop"}-confirmation.png`), fullPage: true });
    await dialog.getByRole("button", { name: "Очистить окончательно", exact: true }).click();
    await dialog.getByRole("alert").waitFor();
    await dialog.getByRole("button", { name: "Отмена", exact: true }).click();
    const repeat = panel.getByRole("button", { name: "Проверить результат очистки", exact: true });
    await repeat.waitFor();
    await page.waitForFunction(() => [...document.querySelectorAll("button")].some(b => b.textContent === "Проверить результат очистки" && !b.disabled));
    assert.equal(await page.evaluate(() => localStorage.getItem("cleanup-preserved-setting")), "chosen", "Unknown outcome must not erase saved original request");
    const saved = await readPending(page, "installation-cleanup");
    assert.equal(saved.length, 1);
    let updateRequested;
    if (!working) {
      holdUpdates = true;
      updateRequested = page.waitForRequest(request => request.url().endsWith("/v1/commands/updates.execute")
        && JSON.parse(request.postData()).parameters.action === "inspect");
    }
    await page.reload(); await repeat.waitFor();
    assert.deepEqual(await readPending(page, "installation-cleanup"), saved);
    lose = false;
    if (!working) {
      await updateRequested;
      await page.locator('.connection-indicator[data-state="ready"]').waitFor({ state: "attached" });
      await page.locator('.installation-cleanup[aria-busy="false"]').waitFor();
      assert.equal(await page.locator(".update-fields").count(), 0);
      let ready = false;
      const readiness = updatesReady().then(() => { ready = true; });
      await page.evaluate(() => new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve))));
      assert.equal(ready, false, "Replay must wait for the pending updater layout before one click");
      holdUpdates = false; releaseUpdates();
      await readiness;
    }
    await page.locator('.installation-cleanup[aria-busy="false"]').waitFor();
    await repeat.click();
    await repeat.waitFor({ state: "hidden" });
    await panel.getByText("Подтверждённый состав очищен.", { exact: true }).waitFor();
    if (working) {
      await page.waitForFunction(() => localStorage.getItem("cleanup-preserved-setting") === null);
      await panel.getByText("Подтверждённый состав очищен.", { exact: true }).waitFor();
    }
    assert.ok(requests.length >= 2); assert.ok(requests.every(body => body === requests[0]), "Replay must retain id, expected, plan and confirmation");
    assert.equal(await page.evaluate(() => localStorage.getItem("cleanup-preserved-setting")), working ? null : "chosen");
    assert.equal(await page.evaluate(() => localStorage.getItem("zedone.pending.v1.cleanup-test.normal")), working ? null : "normal pending action");
    assert.deepEqual(await readPending(page, "cleanup-test"), working ? [] : ["normal IndexedDB action"]);
    assert.deepEqual(await readFile(resolve(directory, "manual-export.zedone")), exported);
    assert.deepEqual(await tree(resolve(directory, "other-device")), otherDevice);
    if (!copies) assert.deepEqual(await tree(backups), originalCopies);
    else {
      const remaining = await tree(backups);
      assert.equal(remaining.length, originalCopies.length);
      assert.equal(remaining.filter(([, files]) => files.some(([name]) => name === "space.bin")).length, 1, "Foreign installation's copy survives");
      assert.equal(remaining.filter(([, files]) => files.length === 1 && files[0][0] === "foreign.txt").length, 1, "Unknown file survives in owned copy");
    }
    if (working) {
      await assert.rejects(stat(resolve(directory, "local-session.json")), { code: "ENOENT" });
      await assert.rejects(stat(resolve(directory, "host-namespace-v1")), { code: "ENOENT" });
      await Promise.all([
        page.waitForEvent("load"),
        panel.getByRole("button", { name: "Открыть пространства после очистки", exact: true }).click(),
      ]);
      if (touch) await page.getByRole("button", { name: "Меню", exact: true }).click();
      await page.getByRole("link", { name: "Пространства", exact: true }).first().click();
      await page.getByText("Для этой установки ещё не настроен локальный доступ. Настройки оформления уже доступны.", { exact: true }).waitFor();
      await page.getByRole("heading", { name: "Служебный режим", exact: true }).waitFor({ state: "hidden" });
    } else {
      if (touch) await page.getByRole("button", { name: "Меню", exact: true }).click();
      await page.getByRole("link", { name: "Пространства", exact: true }).first().click();
      await page.getByText("До очистки", { exact: true }).first().waitFor();
    }
    await page.reload();
    assert.equal((await readPending(page, "installation-cleanup")).length, 0);
    console.log(`Installation cleanup ${working}/${copies}/${touch ? "touch" : "desktop"}: default off, cancel, warning, lost outcome/reload/original replay, independent scope, foreign data and reopen passed.`);
  } catch (error) {
    if (page) {
      const prefix = `${working}-${copies}-${touch ? "touch" : "desktop"}`;
      await page.screenshot({ path: resolve(reports, `${prefix}-failure.png`), fullPage: true }).catch(() => {});
      await writeFile(resolve(reports, `${prefix}-failure.txt`), await page.locator("body").innerText().catch(() => "Unavailable page"));
    }
    throw error;
  } finally {
    releaseUpdates?.();
    await context?.close(); fixture.kill(); await fixture.exited;
    await rm(directory, { recursive: true, force: true, maxRetries: 20, retryDelay: 100 });
  }
}
for (const executablePath of paths) {
  const browser = await chromium.launch({ headless: true, executablePath });
  const cases = [false, true].flatMap(touch => [[false, true], [true, false], [true, true]].map(([working, copies]) => [touch, working, copies]));
  const failures = [];
  let next = 0;
  try {
    await Promise.all(Array.from({ length: Math.min(3, cases.length) }, async () => {
      while (next < cases.length) {
        const [touch, working, copies] = cases[next++];
        try { await runCleanupCase(browser, touch, working, copies); }
        catch (error) { failures.push(error); }
      }
    }));
  } finally {
    await browser.close();
  }
  if (failures.length) throw new AggregateError(failures, "Installation cleanup UI checks failed");
}
