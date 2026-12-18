export async function observeNativeInput(page, selector, expectedLength) {
  const handle = await page.evaluateHandle(({ selector, expectedLength }) => {
    const element = document.querySelector(selector);
    const events = [], phases = [];
    const started = performance.now();
    let composition = "unknown", compositionTrusted = null, droppedEvents = 0;
    const sample = () => {
      const current = document.querySelector(selector);
      return {
        elapsedMs: Math.round(performance.now() - started),
        present: !!current, sameElement: !!element && current === element,
        connected: element?.isConnected ?? false,
        tag: ["INPUT", "TEXTAREA"].includes(element?.tagName) ? element.tagName : "other",
        focused: !!element && document.activeElement === element,
        disabled: element?.disabled === true, readOnly: element?.readOnly === true,
        length: typeof element?.value === "string" ? element.value.length : null,
        selectionStart: element?.selectionStart ?? null, selectionEnd: element?.selectionEnd ?? null,
        composition, compositionTrusted,
      };
    };
    const inputTypes = new Set(["insertText", "insertCompositionText", "insertFromComposition", "deleteCompositionText",
      "insertReplacementText", "insertLineBreak", "insertParagraph", "deleteContentBackward", "deleteContentForward"]);
    const types = ["compositionstart", "compositionupdate", "compositionend", "beforeinput", "input", "select", "selectionchange", "focusin", "focusout"];
    function record(event) {
      if (!element || event.target !== element && !(event.type === "selectionchange" && document.activeElement === element)) return;
      if (event.type === "compositionstart" || event.type === "compositionupdate" || event.isComposing === true) {
        composition = "active"; compositionTrusted = event.isTrusted;
      } else if (event.type === "compositionend") {
        composition = "ended"; compositionTrusted = event.isTrusted;
      }
      events.push({ event: event.type, trusted: event.isTrusted,
        isComposing: typeof event.isComposing === "boolean" ? event.isComposing : null,
        inputType: typeof event.inputType === "string" ? inputTypes.has(event.inputType) ? event.inputType : "other" : null,
        ...sample() });
      if (events.length > 40) { events.shift(); droppedEvents++; }
    }
    for (const type of types) document.addEventListener(type, record, true);
    return {
      mark(phase) {
        if (phases.length < 12) phases.push({ phase: ["before-tap", "focused", "selected", "inserted", "failure"].includes(phase) ? phase : "other", ...sample() });
      },
      read() { return { expectedLength, droppedEvents, phases, events, current: sample() }; },
      dispose() { for (const type of types) document.removeEventListener(type, record, true); },
    };
  }, { selector, expectedLength });
  return {
    mark: phase => handle.evaluate((observer, phase) => observer.mark(phase), phase),
    read: () => handle.evaluate(observer => observer.read()),
    async dispose() {
      try { await handle.evaluate(observer => observer.dispose()); }
      finally { await handle.dispose(); }
    },
  };
}

function diagnosticBudget() {
  let remaining = 1000;
  return async work => {
    if (remaining <= 0) throw new Error("Input diagnostics budget exhausted");
    const started = Date.now();
    let timer;
    try {
      return await Promise.race([work(), new Promise((_, reject) => {
        timer = setTimeout(() => reject(new Error("Input diagnostics timeout")), remaining);
      })]);
    } finally { clearTimeout(timer); remaining -= Date.now() - started; }
  };
}

export async function withNativeInputDiagnostics(page, selector, expectedLength, work, report = console.error) {
  let observer;
  const inputBudget = diagnosticBudget();
  const pending = observeNativeInput(page, selector, expectedLength);
  try { observer = await inputBudget(() => pending); }
  catch { pending.then(late => late.dispose()).catch(() => {}); }
  async function mark(phase) {
    try { if (observer) await inputBudget(() => observer.mark(phase)); }
    catch {                                                                    }
  }
  try {
    await mark("before-tap");
    return await work(mark);
  } catch (error) {
    try {
      await mark("failure");
      const state = observer ? await diagnosticBudget()(() => observer.read()) : undefined;
      report("Native input failure state:", JSON.stringify(state ?? { unavailable: "observer unavailable" }));
    } catch {                                                                    }
    throw error;
  } finally {
    try { if (observer) await diagnosticBudget()(() => observer.dispose()); }
    catch {                                                                    }
  }
}
