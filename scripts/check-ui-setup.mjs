import assert from "node:assert/strict";
import { mkdtemp, readFile, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { resolve } from "node:path";

export async function checkInitialSetup(browser, binary) {
  for (const mode of ["interrupted-inspect", "normal", "lost-initialize", "failed-inspect", "malformed-inspect", "storage-denied"]) {
    const loseReply = mode === "lost-initialize";
    let failInspect = ["failed-inspect", "malformed-inspect"].includes(mode);
    const directory = await mkdtemp(resolve(tmpdir(), "zedone-setup-ui-"));
    const host = Bun.spawn([binary, "--data-directory", directory], { stdout: "pipe", stderr: "inherit" });
    const context = await browser.newContext({ viewport: { width: 360, height: 760 } });
    let releaseInspection;
    const inspectionGate = new Promise(resolve => { releaseInspection = resolve; });
    try {
      const reader = host.stdout.getReader();
      let address = "";
      while (!address.includes("\n")) {
        const { value, done } = await reader.read();
        assert.ok(!done, "clean host exited before readiness");
        address += new TextDecoder().decode(value);
      }
      reader.releaseLock();
      const url = address.trim();
      assert.match(url, /^http:\/\/127\.0\.0\.1:\d+$/);
      const page = await context.newPage();
      if (mode === "storage-denied") await page.addInitScript(() => {
        window.setupSetItem = Storage.prototype.setItem;
        Storage.prototype.setItem = () => { throw new DOMException("quota", "QuotaExceededError"); };
      });
      const errors = [];
      page.on("pageerror", error => errors.push(error.message));
      const initializations = [];
      await page.route("**/v1/commands/installation.setup", async route => {
        const request = route.request().postDataJSON();
        if (request.parameters.action === "inspect" && mode === "interrupted-inspect") {
          await inspectionGate;
          return route.abort("failed");
        }
        if (request.parameters.action === "inspect" && failInspect) {
          return route.fulfill({ json: mode === "malformed-inspect" ? { malformed: true } : { status: "error", error: { code: "unavailable" } } });
        }
        if (request.parameters.action !== "initialize") return route.continue();
        initializations.push(request);
        if (!loseReply) return route.continue();
        const response = await route.fetch();
        assert.equal((await response.json()).status, "ok");
        await route.abort("failed");
      });
      const inspecting = mode === "interrupted-inspect"
        ? page.waitForRequest(request => request.url().endsWith("/v1/commands/installation.setup") && request.postDataJSON()?.parameters.action === "inspect") : undefined;
      await page.goto(url);
      await page.getByRole("heading", { name: "Первоначальная настройка доступа", exact: true }).waitFor();
      if (inspecting) {
        await inspecting;
        await page.goto(`${url}/#/settings`);
        await page.getByRole("heading", { name: "Настройки", level: 1, exact: true }).waitFor();
        assert.equal(await page.evaluate(() => localStorage.length), 0, "Leaving setup during inspection must not leave a saved read");
        assert.equal(initializations.length, 0);
        assert.deepEqual(errors, []);
        console.log("Clean installation UI interrupted-inspect: no saved read after unmount passed.");
        continue;
      }
      if (failInspect) {
        await page.getByText("Результат не подтверждён. Проверьте состояние настройки.", { exact: true }).waitFor();
        assert.equal(await page.evaluate(() => localStorage.length), 0, "An unsuccessful setup inspection must not persist an intention");
        failInspect = false;
        await page.getByRole("button", { name: "Проверить состояние настройки", exact: true }).click();
      }
      const create = page.getByRole("button", { name: "Создать администратора", exact: true });
      await create.waitFor();
      assert.equal(await create.isDisabled(), true);
      assert.equal(initializations.length, 0);
      assert.equal(await page.evaluate(() => localStorage.length), 0, "Setup inspection must leave local storage empty");
      await page.getByRole("checkbox", { name: "Подтверждаю создание администратора" }).check();
      await create.click();
      if (mode === "storage-denied") {
        await page.getByText("Результат не подтверждён. Проверьте состояние настройки.", { exact: true }).waitFor();
        assert.equal(initializations.length, 0, "Mutation requires a saved intention even when inspection works");
        await page.evaluate(() => { Storage.prototype.setItem = window.setupSetItem; delete window.setupSetItem; });
        await create.click();
      }
      if (loseReply) {
        await page.getByText("Результат не подтверждён. Проверьте состояние настройки.", { exact: true }).waitFor();
        await page.getByRole("button", { name: "Проверить состояние настройки", exact: true }).click();
      }
      await page.getByRole("heading", { name: "Доступ подтверждён", exact: true }).waitFor();
      assert.ok(initializations.length > 0);
      for (const request of initializations) assert.deepEqual(request, initializations[0]);
      const session = JSON.parse(await readFile(resolve(directory, "local-session.json"), "utf8"));
      assert.ok(!JSON.stringify(initializations).includes(session.key));
      assert.equal(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth), true);
      await page.reload();
      await page.getByRole("heading", { name: "Доступ подтверждён", exact: true }).waitFor();
      assert.equal(await page.getByRole("heading", { name: "Первоначальная настройка доступа", exact: true }).count(), 0);
      assert.deepEqual(errors, []);
      console.log(`Clean installation UI ${mode}: inspection/storage/confirmation/reload passed.`);
    } finally {
      releaseInspection();
      await context.close();
      host.kill();
      await host.exited;
      assert.equal(resolve(directory, ".."), resolve(tmpdir()));
      await rm(directory, { recursive: true, force: true });
    }
  }
}
