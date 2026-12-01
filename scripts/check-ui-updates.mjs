import assert from "node:assert/strict";
import { mkdtemp, writeFile, rm } from "node:fs/promises";
import { resolve } from "node:path";
import { tmpdir } from "node:os";

export async function checkUpdates(browser, binary) {
  for (const touch of [false, true]) for (const scenario of ["new", "current", "network"]) {
    const directory = await mkdtemp(resolve(tmpdir(), "zedone-updates-"));
    await writeFile(resolve(directory, "source"), scenario);
    const child = Bun.spawn([binary, directory], { stdin: "ignore", stdout: "pipe", stderr: "inherit" });
    let context;
    try {
      const reader = child.stdout.getReader(); let text = "";
      while (!text.includes("\n")) { const r = await reader.read(); assert.ok(!r.done); text += new TextDecoder().decode(r.value); }
      reader.releaseLock(); const url = text.trim(); assert.match(url, /^http:\/\/127\.0\.0\.1:\d+$/);
      context = await browser.newContext({ viewport: touch ? { width: 390, height: 844 } : { width: 1280, height: 900 }, hasTouch: touch, isMobile: touch });
      const page = await context.newPage(); page.setDefaultTimeout(10000);
      await page.goto(`${url}/#/settings`);
      const panel = page.locator('section[aria-labelledby="updates-title"]');
      await panel.getByText("Проверка ещё не выполнялась", { exact: true }).waitFor();
      assert.equal(await panel.getByLabel("Проверять автоматически").isChecked(), false);
      await panel.getByRole("button", { name: "Проверить обновления", exact: true }).click();
      const result = scenario === "new" ? "Доступна новая версия" : scenario === "current" ? "Новых версий в выбранном канале нет" : "Не удалось проверить обновления";
      await panel.getByText(result, { exact: scenario !== "network" }).waitFor();
      if (scenario === "new") {
        assert.equal(await panel.getByRole("link", { name: "Открыть выпуск на GitHub" }).getAttribute("href"), "https://github.com/Zeyafix/zedone/releases/tag/v0.2.0.1");
        await panel.getByLabel("Канал обновлений").selectOption("nightly");
        await panel.getByRole("button", { name: "Сохранить настройки обновлений" }).click();
        await panel.locator('a[href$="/nightly-v0.3.0.1"]').waitFor();
        await panel.getByLabel("Канал обновлений").selectOption("stable");
        await panel.getByRole("button", { name: "Сохранить настройки обновлений" }).click();
        await panel.locator('a[href$="/v0.2.0.1"]').waitFor();
      }
      await panel.getByLabel("Проверять автоматически").check();
      await panel.getByRole("button", { name: "Сохранить настройки обновлений" }).click();
      await page.locator('section[aria-labelledby="updates-title"][aria-busy="false"]').waitFor();
      await page.reload();
      await panel.getByRole("button", { name: "Сохранить настройки обновлений" }).waitFor();
      assert.equal(await panel.getByLabel("Проверять автоматически").isChecked(), true);
      await panel.getByLabel("Проверять автоматически").uncheck();
      await panel.getByRole("button", { name: "Сохранить настройки обновлений" }).click();
      await page.locator('section[aria-labelledby="updates-title"][aria-busy="false"]').waitFor();
      await panel.getByRole("button", { name: "Обновить сведения" }).click();
      assert.equal(await panel.getByLabel("Проверять автоматически").isChecked(), false);
      await page.goto(`${url}/#/spaces`);
      await page.getByRole("heading", { name: "Пространства", exact: true }).waitFor();
      await page.getByRole("heading", { name: "Доступ подтверждён" }).waitFor();
      if (scenario === "new") await page.getByRole("region", { name: "Новая версия ZeDone" }).waitFor();
      assert.ok(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth));
      console.log(`Update UI ${touch ? "touch" : "desktop"}/${scenario}: manual, settings inverse, channels, reload and core passed`);
    } finally {
      await context?.close(); child.kill(); await child.exited;
      assert.ok(directory.startsWith(resolve(tmpdir(), "zedone-updates-"))); await rm(directory, { recursive: true, force: true });
    }
  }
}
