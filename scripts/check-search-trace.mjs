import assert from "node:assert/strict";
import { observeSearch } from "./search-trace.mjs";
import { checkSearch } from "./check-ui-search.mjs";

export async function checkSearchTrace(browser) {
  const page = await browser.newPage();
  let trace;
  try {
    await page.setContent(`<section class="search-panel"><form>
      <textarea name="query"></textarea><input type="radio" name="search-scope" value="all" checked>
      <button class="search-submit">Find</button></form>
      <div class="search-results" aria-busy="false"><p role="status">Нажмите «Найти»</p></div></section><button id="outside">Outside</button>`);
    await page.evaluate(() => {
      const bridge = {};
      Object.defineProperty(bridge, "postMessage", { get: () => window.nativeSend });
      window.nativeSend = function (message) {
        window.forwarded = { receiver: this === bridge, message };
        if (message === "original-error") throw window.originalError;
        return "original-result";
      };
      window.originalError = new Error("private-error");
      window.originalBridge = window.ipc = bridge;
      Object.defineProperty(window, "__TAURI_INTERNALS__", { value: Object.freeze({ invoke() {}, callbacks: new Map() }) });
      document.querySelector("form").addEventListener("submit", event => event.preventDefault());
    });
    trace = await observeSearch(page);
    trace.record("tap", "started", ".search-submit");
    await page.locator("#outside").click();
    trace.record("tap", "finished", ".search-submit");
    let snapshot = await trace.snapshot();
    assert.ok(snapshot.events.some(event => event.type === "pointerdown" && event.target === "outside"));
    assert.ok(!snapshot.events.some(event => event.type === "submit"));
    assert.deepEqual(snapshot.actions.map(action => [action.target, action.phase]), [["submit", "started"], ["submit", "finished"]]);
    await page.locator('[name="query"]').fill("private-query");
    await page.locator(".search-submit").click();
    const forwarded = await page.evaluate(() => {
      window.__TAURI_INTERNALS__.callbacks.set(1, value => { window.callbackValue = value; });
      window.errorCallback = () => { throw window.originalError; };
      window.__TAURI_INTERNALS__.callbacks.set(2, window.errorCallback);
      const message = JSON.stringify({ cmd: "zedone_command", callback: 1, error: 2, payload: {
        credential: "private-credential", invocation: { operation: "card.search", request: JSON.stringify({
          parameters: { query: "private-query", scope: { kind: "all" } }, id: "private-id",
        }) },
      } });
      const result = window.ipc.postMessage(message);
      window.__TAURI_INTERNALS__.callbacks.get(1)('{"status":"ok","result":"private-response"}');
      return { result, receiver: window.forwarded.receiver, unchanged: window.forwarded.message === message };
    });
    assert.deepEqual(forwarded, { result: "original-result", receiver: true, unchanged: true });
    await page.evaluate(() => {
      const input = document.querySelector('[name="query"]');
      input.composing = true;
      input.dispatchEvent(new CompositionEvent("compositionend", { bubbles: true, data: "private-composition" }));
      input.value = "private-late-query";
      input.dispatchEvent(new InputEvent("input", { bubbles: true, data: "private-input" }));
      window.ipc.postMessage("not-json");
      window.ipc.postMessage(JSON.stringify({ cmd: "unrelated", payload: { secret: "private-unrelated" } }));
      try { window.ipc.postMessage("original-error"); }
      catch (error) { window.originalErrorPreserved = error === window.originalError; }
      try { window.__TAURI_INTERNALS__.callbacks.get(2)("private-rejection"); }
      catch (error) { window.callbackErrorPreserved = error === window.originalError; }
    });
    snapshot = await trace.snapshot();
    const submitted = snapshot.events.findIndex(event => event.type === "submit");
    const ipc = snapshot.events.findIndex(event => event.kind === "ipc");
    const composition = snapshot.events.findIndex(event => event.type === "compositionend");
    assert.ok(submitted >= 0 && ipc > submitted && composition > ipc);
    assert.deepEqual([snapshot.events[ipc].matchesInput, snapshot.events[ipc].requestLength, snapshot.events[ipc].requestScope], [true, 13, "all"]);
    assert.ok(snapshot.events.some(event => event.kind === "ipc" && event.phase === "settled" && event.status === "ok"));
    assert.equal(await page.evaluate(() => window.callbackValue), '{"status":"ok","result":"private-response"}');
    assert.equal(await page.evaluate(() => window.originalErrorPreserved), true);
    assert.equal(await page.evaluate(() => window.callbackErrorPreserved), true);
    assert.ok(snapshot.events.some(event => event.kind === "ipc" && event.phase === "rejected"));
    assert.ok(!JSON.stringify(snapshot).includes("private-"));
    await page.evaluate(() => {
      for (let index = 0; index < 150; index++) document.querySelector('[name="query"]').dispatchEvent(new Event("input", { bubbles: true }));
    });
    for (let index = 0; index < 150; index++) trace.record("fill", "finished", '[name="query"]');
    snapshot = await trace.snapshot();
    assert.equal(snapshot.events.length, 128); assert.equal(snapshot.actions.length, 128);
    const beforeStop = snapshot.events;
    await trace.stop(); trace = undefined;
    assert.equal(await page.evaluate(() => window.ipc === window.originalBridge), true);
    assert.equal(await page.evaluate(() => window.__TAURI_INTERNALS__.callbacks.get(2) === window.errorCallback), true);
    const next = await observeSearch(page);
    try {
      assert.deepEqual((await next.snapshot()).events, []);
      assert.equal(beforeStop.length, 128);
    } finally { await next.stop(); }
    const failure = new Error("controlled search failure"), reports = [];
    let attempts = 0;
    const failing = new Proxy(page, { get(target, name) {
      if (name === "evaluate") return async () => { attempts++; throw failure; };
      const value = target[name];
      return typeof value === "function" ? value.bind(target) : value;
    } });
    await assert.rejects(checkSearch(failing, {}, (...args) => reports.push(args)), error => error === failure);
    assert.equal(attempts, 1); assert.equal(reports.length, 1);
    assert.equal(reports[0][0], "Search event trace:");
    assert.deepEqual(JSON.parse(reports[0][1]), { events: [], actions: [] });
    await assert.rejects(checkSearch(failing, {}, () => { throw new Error("diagnostic failure"); }), error => error === failure);
    assert.equal(attempts, 2);
    assert.equal(await page.evaluate(() => window.ipc === window.originalBridge), true);
    const frozen = new Proxy(failing, { get(target, name) {
      if (name === "evaluateHandle") return async () => ({ evaluate: () => new Promise(() => {}), dispose: async () => {} });
      return target[name];
    } });
    const started = performance.now();
    await assert.rejects(checkSearch(frozen, {}, (...args) => reports.push(args)), error => error === failure);
    assert.equal(attempts, 3); assert.equal(reports.length, 2);
    assert.deepEqual(JSON.parse(reports[1][1]), { events: { unavailable: "trace timeout" }, actions: [] });
    assert.ok(performance.now() - started < 5000, "An unresponsive page must not prevent failure reporting and disposal");
    console.log("Search trace: missed target vs submit/late composition/IPC, native bridge forwarding, original errors, bounded metadata, secret exclusion and cleanup passed.");
  } finally { await trace?.stop(); await page.close(); }
}
