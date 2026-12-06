import assert from "node:assert/strict";
import { mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { resolve } from "node:path";
import { chromium } from "playwright";

const built = await Bun.build({ entrypoints: ["tests/indexeddb-intentions.browser.ts"], target: "browser", write: false });
assert.ok(built.success, String(built.logs));
const source = await built.outputs[0].text();
for (const executablePath of process.env.UI_BROWSER_PATHS ? JSON.parse(process.env.UI_BROWSER_PATHS) : [undefined]) {
  const prefix = resolve(tmpdir(), "zedone-idb-checks-");
  const directory = await mkdtemp(prefix);
  let context;
  async function open() {
    context = await chromium.launchPersistentContext(directory, { executablePath, headless: true });
    await context.route("https://zedone.test/", route => route.fulfill({ contentType: "text/html", body: "<title>ZeDone isolated IndexedDB checks</title>" }));
    await context.route("https://zedone.test/check.js", route => route.fulfill({ contentType: "text/javascript", body: source }));
    const page = await context.newPage();
    await page.goto("https://zedone.test/");
    return page;
  }
  try {
    let page = await open();
    await page.evaluate(() => localStorage.setItem("unrelated-setting", "preserved"));
    const cases = await page.evaluate(async () => (await import("/check.js")).checkStore());
    for (const name of cases) console.log(`PASS ${name}`);
    const legacy = await page.evaluate(async () => (await import("/check.js")).prepareConcurrentLegacy());
    const sibling = await context.newPage();
    await sibling.goto("https://zedone.test/");
    const migrated = await Promise.all([page, sibling].map(tab => tab.evaluate(async id => (await import("/check.js")).readConcurrentLegacy(id), legacy.id)));
    assert.deepEqual(migrated, [legacy.hash, legacy.hash]);
    await sibling.close();
    await page.evaluate(async id => (await import("/check.js")).removeConcurrentLegacy(id), legacy.id);
    console.log("PASS shared profile migration in two simultaneous tabs");
    for (const operation of ["space.import", "space.recovery.restore_missing"]) {
      const saved = await page.evaluate(async operation => (await import("/check.js")).prepareRestart(8 * 1024 * 1024, operation), operation);
      await context.close();
      page = await open();
      console.log(`PASS ${operation}: ${await page.evaluate(async saved => (await import("/check.js")).finishRestart(saved), saved)}`);
    }
    if (process.env.INDEXEDDB_BOUNDARY === "true") {
      const saved = await page.evaluate(async () => (await import("/check.js")).prepareRestart(128 * 1024 * 1024));
      await context.close();
      page = await open();
      console.log(`PASS 128 MiB archive intention: ${await page.evaluate(async saved => (await import("/check.js")).finishRestart(saved), saved)}`);
    }
    await page.evaluate(async () => (await import("/check.js")).dispose());
    assert.deepEqual(await page.evaluate(() => Object.fromEntries(Object.entries(localStorage))), { "unrelated-setting": "preserved" }, "Store checks must remove only their own legacy data");
  } finally {
    await context?.close();
    assert.ok(resolve(directory).startsWith(prefix));
    await rm(directory, { recursive: true });
  }
}
