import assert from "node:assert/strict";
import { nativeControls } from "./check-ui-android-scenarios.mjs";
import { observeNativeInput, withNativeInputDiagnostics } from "./check-ui-input-diagnostics.mjs";

export async function checkNativeInputDiagnostics(context) {
  await checkMetadata(context);
  await checkComposition(context);
}

async function checkMetadata(context) {
  const page = await context.newPage();
  const secret = "private-value-id-name-event-data-and-type";
  try {
    await page.setContent('<textarea></textarea><textarea></textarea>');
    await page.evaluate(secret => {
      const element = document.querySelector("textarea");
      element.value = secret; element.id = secret; element.name = secret;
      element.focus();
      const add = document.addEventListener, remove = document.removeEventListener;
      const listeners = new Map();
      window.inputListenerCount = () => [...listeners.values()].reduce((sum, types) => sum + types.size, 0);
      document.addEventListener = function(type, listener, capture) {
        if (capture === true) {
          if (!listeners.has(listener)) listeners.set(listener, new Set());
          listeners.get(listener).add(type);
        }
        return add.call(this, type, listener, capture);
      };
      document.removeEventListener = function(type, listener, capture) {
        if (capture === true) listeners.get(listener)?.delete(type);
        return remove.call(this, type, listener, capture);
      };
    }, secret);
    const cdp = await context.newCDPSession(page);
    await cdp.send("Input.imeSetComposition", { text: secret.slice(0, 4), selectionStart: 0, selectionEnd: 4, replacementStart: 0, replacementEnd: 4 });
    const first = await observeNativeInput(page, "textarea:first-of-type", 7);
    const other = await observeNativeInput(page, "textarea:last-of-type", 9);
    try {
      assert.equal((await first.read()).current.composition, "unknown", "Pre-existing native composition cannot be inferred from selection");
      await page.evaluate(secret => {
        const element = document.querySelector("textarea");
        element.focus();
        element.dispatchEvent(new CompositionEvent("compositionstart", { data: secret, bubbles: true }));
        for (let index = 0; index < 100; index++) element.dispatchEvent(new InputEvent("input", { data: secret, inputType: secret, isComposing: true, bubbles: true }));
      }, secret);
      for (let index = 0; index < 20; index++) await first.mark(secret);
      const snapshot = await first.read(), isolated = await other.read();
      assert.equal(snapshot.events.length, 40); assert.ok(snapshot.droppedEvents >= 61);
      assert.equal(snapshot.phases.length, 12);
      assert.equal(snapshot.current.composition, "active");
      assert.equal(snapshot.current.compositionTrusted, false, "Untrusted events must remain distinguishable from native events");
      assert.equal(isolated.events.length, 0, "Parallel field observers must remain isolated");
      assert.equal(isolated.current.length, 0);
      assert.ok(!JSON.stringify([snapshot, isolated]).includes(secret), "Never log values, IDs, names, event data or arbitrary input types/phases");
      assert.equal(await page.locator("textarea").first().inputValue(), secret, "Observation must not edit the field");
      await page.evaluate(() => document.querySelector("textarea").replaceWith(document.createElement("textarea")));
      const replaced = await first.read();
      assert.equal(replaced.current.sameElement, false); assert.equal(replaced.current.connected, false);
    } finally { await first.dispose(); await other.dispose(); }
    assert.equal(await page.evaluate(() => window.inputListenerCount()), 0);
    const original = new Error("controlled original input error"), lines = [];
    await assert.rejects(withNativeInputDiagnostics(page, "textarea", 4, async () => { throw original; }, (...args) => lines.push(args)), error => error === original);
    assert.equal(lines[0][0], "Native input failure state:");
    assert.equal(JSON.parse(lines[0][1]).phases.at(-1).phase, "failure");
    assert.equal(await page.evaluate(() => window.inputListenerCount()), 0, "Failure must remove every observer listener");
    await assert.rejects(withNativeInputDiagnostics(page, "textarea", 4, async () => { throw original; }, () => { throw new Error("report failed"); }), error => error === original);
    assert.equal(await page.evaluate(() => window.inputListenerCount()), 0);
    assert.equal(await withNativeInputDiagnostics(page, "textarea", 0, async () => 42, () => assert.fail("No success report")), 42);
    assert.equal(await page.evaluate(() => window.inputListenerCount()), 0, "Success must remove every observer listener");
    const unavailable = { evaluateHandle: async () => { throw new Error("observer unavailable"); } };
    await assert.rejects(withNativeInputDiagnostics(unavailable, "textarea", 4, async () => { throw original; }, (...args) => lines.push(args)), error => error === original);
    assert.equal(JSON.parse(lines.at(-1)[1]).unavailable, "observer unavailable");
    let release;
    const stalled = { evaluateHandle: () => new Promise(resolve => { release = resolve; }) };
    await assert.rejects(withNativeInputDiagnostics(stalled, "textarea", 4, async () => { throw original; }, (...args) => lines.push(args)), error => error === original);
    assert.equal(JSON.parse(lines.at(-1)[1]).unavailable, "observer unavailable");
    let cleaned = 0, disposed = 0;
    release({ evaluate: async callback => callback({ dispose: () => { cleaned++; } }), dispose: async () => { disposed++; } });
    await new Promise(resolve => setTimeout(resolve, 0));
    assert.deepEqual([cleaned, disposed], [1, 1], "A late observer must be cleaned after its installation timed out");
    console.log("Native input diagnostics: bounded secret-free metadata, isolated/replaced fields, unknown IME, original error and listener cleanup passed.");
  } finally { await page.close(); }
}

async function checkComposition(context) {
  const page = await context.newPage();
  const source = "# Ёж 😀\n\n**важно** и *курсив*, `код`.\n\nХвост исходного Markdown";
  const replacement = "**После ошибки**\n\n![Новое](https://markdown.invalid/new.png)";
  try {
    await page.setContent('<textarea id="description" style="width:280px;height:200px"></textarea>');
    await page.locator("textarea").fill(source);
    const cdp = await context.newCDPSession(page);
    const reports = [];
    let touches = 0, selections = 0, insertions = 0, original;
    const adapter = new Proxy(page, { get(target, name) {
      if (name === "context") return () => ({ newCDPSession: async () => ({ send: async (method, parameters) => {
        if (method === "Input.dispatchTouchEvent" && parameters.type === "touchStart") touches++;
        if (method === "Input.dispatchKeyEvent" && parameters.type === "keyDown" && parameters.code === "KeyA") {
          selections++;
          await cdp.send("Input.imeSetComposition", { text: source.slice(0, 10), selectionStart: 0, selectionEnd: 10, replacementStart: 0, replacementEnd: 10 });
        }
        if (method === "Input.insertText") insertions++;
        return cdp.send(method, parameters);
      } }) });
      if (name === "waitForFunction") return async (...args) => {
        try { return await page.waitForFunction(...args); }
        catch (error) { original = error; throw error; }
      };
      const value = target[name];
      return typeof value === "function" ? value.bind(target) : value;
    } });
    const { fill } = await nativeControls(adapter, (...args) => reports.push(args));
    await assert.rejects(fill("#description", replacement), error => error === original && error.name === "TimeoutError");
    assert.equal(await page.locator("textarea").inputValue(), replacement + source.slice(10), "Controlled native composition must reproduce the original suffix");
    assert.deepEqual([touches, selections, insertions], [1, 1, 1], "Diagnostics must never retry or repair the input");
    assert.equal(reports.length, 1);
    const state = JSON.parse(reports[0][1]);
    const selected = state.phases.find(item => item.phase === "selected");
    assert.equal(selected.composition, "active");
    assert.deepEqual([selected.selectionStart, selected.selectionEnd, selected.length], [0, source.length, source.length]);
    assert.ok(state.events.some(item => item.event === "compositionstart" && item.trusted));
    assert.ok(state.events.some(item => item.event === "beforeinput" && item.isComposing));
    assert.ok(state.events.some(item => item.event === "compositionend" && item.composition === "ended"));
    assert.equal(state.current.length, replacement.length + source.length - 10);
    assert.ok(!JSON.stringify(state).includes("важно") && !JSON.stringify(state).includes("markdown.invalid"));
    console.log("Native input composition: original exact-value assertion remains red; one insertion, full selection, active IME and suffix lengths diagnosed without text.");
  } finally { await page.close(); }
}
