import assert from "node:assert/strict";
import { mkdtemp, readFile, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { resolve } from "node:path";
import { chromium } from "playwright";
import { readPending, denyPendingWrites, allowPendingWrites } from "./ui-pending.mjs";

export async function checkLargeImport(browser, executable) {
  const prefix = resolve(tmpdir(), "zedone-large-import-");
  const directory = await mkdtemp(prefix);
  const fixture = Bun.spawn([executable, "--serve-large-import", directory], { stdout: "pipe", stderr: "inherit" });
  let context;
  try {
    const reader = fixture.stdout.getReader();
    let address = "";
    while (!address.includes("\n")) { const next = await reader.read(); assert.ok(!next.done); address += new TextDecoder().decode(next.value); }
    reader.releaseLock();
    const url = address.trim();
    const credential = JSON.parse(await readFile(resolve(directory, "local-session.json"), "utf8"));
    context = await browser.newContext({ viewport: { width: 1280, height: 900 } });
    const page = await context.newPage();
    page.setDefaultTimeout(180_000);
    const errors = [];
    page.on("pageerror", error => errors.push(error.message));
    async function command(operation, parameters) {
      const response = await context.request.post(`${url}/v1/commands/${operation}`, { headers: { Authorization: `Bearer ${credential.key}` }, data: { id: Array.from(crypto.getRandomValues(new Uint8Array(16))), operation, parameters } });
      const body = await response.json();
      assert.equal(body.status, "ok", `${operation}: ${body.error?.code}`);
      return body.result;
    }
    const space = "1".repeat(32);
    const description = "Сохранённое описание";
    const { archive } = await command("space.export", { space });
    const bytes = Buffer.from(archive, "hex");
    assert.ok(bytes.length > 18 * 1024 * 1024, `Expected >18 MiB archive, got ${bytes.length}`);
    console.log(`Synthetic source exported: ${bytes.length} bytes.`);
    if (process.env.UI_LARGE_ARCHIVE) await writeFile(resolve(process.env.UI_LARGE_ARCHIVE), bytes);
    await page.goto(`${url}/#/spaces`);
    const panel = page.getByRole("region", { name: "Перенос пространства" });
    await panel.locator("summary").click();
    const choose = page.waitForEvent("filechooser");
    await panel.getByRole("button", { name: "Выбрать файл для импорта", exact: true }).click();
    await (await choose).setFiles({ name: "large.zedspace", mimeType: "application/octet-stream", buffer: bytes });
    let lose = true;
    const requests = [];
    const replies = [];
    await page.route("**/v1/commands/space.import", async route => {
      requests.push(route.request().postData());
      const reply = (async () => {
        const response = await route.fetch({ timeout: 180_000 });
        assert.equal((await response.json()).status, "ok");
        if (lose) await route.abort(); else await route.fulfill({ response });
      })();
      replies.push(reply);
      await reply;
    });
    const confirm = panel.getByRole("button", { name: "Импортировать выбранный файл", exact: true });
    await denyPendingWrites(page);
    await confirm.click();
    await panel.getByRole("alert").waitFor();
    assert.equal(requests.length, 0, "Quota failure must not send a large request");
    assert.equal((await readPending(page, "shell")).length, 0);
    console.log("Large import storage refusal prevented transport; retrying with IndexedDB available.");
    await allowPendingWrites(page);
    await confirm.click();
    await page.waitForFunction(() => document.querySelector('.space-transfer[aria-busy="false"] [role="alert"]'));
    await page.getByRole("heading", { name: "Незавершённые действия", exact: true }).waitFor();
    const pending = await readPending(page, "shell");
    assert.equal(pending.length, 1);
    assert.equal(pending[0].body, requests[0]);
    assert.equal(requests.length, 3);
    assert.equal(new Set(requests).size, 1);
    await Promise.all(replies);
    assert.equal(await page.evaluate(() => Object.keys(localStorage).filter(key => key.startsWith("zedone.pending.")).length), 0);
    const spaces = await command("space.list", { include_trashed: true });
    assert.equal(spaces.spaces.length, 2);
    await page.reload();
    await page.getByRole("button", { name: "Проверить результат", exact: true }).waitFor();
    assert.deepEqual(await readPending(page, "shell"), pending);
    assert.equal(requests.length, 3, "Reload does not retry without a user action");
    lose = false;
    await page.getByRole("button", { name: "Проверить результат", exact: true }).click();
    await page.getByRole("heading", { name: "Незавершённые действия", exact: true }).waitFor({ state: "hidden" });
    assert.equal(requests.length, 4);
    assert.ok(requests.every(request => request === pending[0].body));
    assert.equal((await command("space.list", { include_trashed: true })).spaces.length, 2);
    const copyId = spaces.spaces.find(item => item.space !== space).space;
    const copied = await command("card.list", { space: copyId, include_trashed: true });
    assert.equal(copied.cards.length, 1);
    assert.ok(copied.cards.every(card => card.descriptions[0] === description));
    const columns = await command("column.list", { space: copyId, include_trashed: true });
    assert.equal(columns.columns.length, 1);
    assert.equal(columns.columns[0].names[0], "x".repeat(18 * 1024 * 1024));
    await command("space.trash", { space: copyId, expected: (await command("space.read", { space: copyId })).version });
    await command("space.restore", { space: copyId, expected: (await command("space.read", { space: copyId })).version });
    assert.deepEqual((await command("space.read", { space })).names, ["Большой перенос"]);
    assert.deepEqual(await readPending(page, "shell"), []);
    assert.deepEqual(errors, []);
    console.log(`Large production UI import ${bytes.length} bytes: quota refusal before send, IDB save, lost replies/reload/exact replay, one independent copy/unchanged text and trash/restore passed.`);
  } finally {
    await context?.close();
    fixture.kill(); await fixture.exited;
    assert.ok(resolve(directory).startsWith(prefix));
    await rm(directory, { recursive: true });
  }
}

if (import.meta.main) {
  const browser = await chromium.launch({ headless: true });
  try { await checkLargeImport(browser, resolve(process.env.CARGO_TARGET_DIR || "target", `release/examples/shell-fixture${process.platform === "win32" ? ".exe" : ""}`)); }
  finally { await browser.close(); }
}
