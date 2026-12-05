import assert from "node:assert/strict";
import { mkdtemp, readFile, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { resolve } from "node:path";

export async function checkInitialSetup(browser, binary) {
  for (const loseReply of [false, true]) {
    const directory = await mkdtemp(resolve(tmpdir(), "zedone-setup-ui-"));
    const host = Bun.spawn([binary, "--data-directory", directory], { stdout: "pipe", stderr: "inherit" });
    const context = await browser.newContext({ viewport: { width: 360, height: 760 } });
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
      const errors = [];
      page.on("pageerror", error => errors.push(error.message));
      const initializations = [];
      await page.route("**/v1/commands/installation.setup", async route => {
        const request = route.request().postDataJSON();
        if (request.parameters.action !== "initialize") return route.continue();
        initializations.push(request);
        if (!loseReply) return route.continue();
        const response = await route.fetch();
        assert.equal((await response.json()).status, "ok");
        await route.abort("failed");
      });
      await page.goto(url);
      await page.getByRole("heading", { name: "Первоначальная настройка доступа", exact: true }).waitFor();
      const create = page.getByRole("button", { name: "Создать администратора", exact: true });
      assert.equal(await create.isDisabled(), true);
      assert.equal(initializations.length, 0);
      await page.getByRole("checkbox", { name: "Подтверждаю создание администратора" }).check();
      await create.click();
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
      console.log(`Clean installation UI confirmation/reload${loseReply ? "/lost reply/inspect recovery" : ""} passed.`);
    } finally {
      await context.close();
      host.kill();
      await host.exited;
      assert.equal(resolve(directory, ".."), resolve(tmpdir()));
      await rm(directory, { recursive: true, force: true });
    }
  }
}
