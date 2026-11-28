export async function observeSearch(page) {
  const trace = await page.evaluateHandle(() => {
    const entries = [], listeners = [];
    let sequence = 0;
    const field = () => document.querySelector('[name="query"]');
    const scope = () => document.querySelector('[name="search-scope"]:checked')?.value;
    const target = element => element?.matches?.('[name="query"]') ? "query"
      : element?.matches?.('[name="search-scope"]') ? "scope"
        : element?.closest?.('.search-submit') ? "submit"
          : element?.closest?.('.search-clear') ? "clear"
            : element?.closest?.('.search-panel,.search-toggle') ? "search" : "outside";
    const state = () => {
      const value = document.querySelector('.search-results [role="status"]')?.textContent ?? "";
      return !document.querySelector('.search-panel') ? "closed"
        : document.querySelector('.search-results')?.getAttribute('aria-busy') === "true" ? "loading"
          : /^Найдено/.test(value) ? "results"
            : document.querySelector('.search-panel [role="alert"]') ? "error" : "idle";
    };
    const push = entry => {
      entries.push({ sequence: ++sequence, ms: Math.round(performance.now()),
        state: state(), queryLength: field()?.value.length, composing: !!field()?.composing,
        scope: ["all", "space"].includes(scope()) ? scope() : undefined,
        ...entry });
      if (entries.length > 128) entries.shift();
    };
    for (const type of ["pointerdown", "pointerup", "pointercancel", "click", "beforeinput", "input", "change", "compositionstart", "compositionend", "focusin", "focusout", "submit"]) {
      const listener = event => {
        if (!event.target?.closest?.('.search-panel,.search-toggle')
            && !(type.startsWith("pointer") && document.querySelector('.search-panel'))) return;
        push({ kind: "event", type, target: target(event.target), trusted: event.isTrusted,
          isComposing: !!event.isComposing });
      };
      document.addEventListener(type, listener, true);
      listeners.push([type, listener]);
    }
    let previous = state();
    const observer = new MutationObserver(() => {
      const current = state();
      if (current !== previous) { previous = current; push({ kind: "state" }); }
    });
    observer.observe(document.body, { subtree: true, childList: true, characterData: true, attributes: true, attributeFilter: ["aria-busy"] });
    const native = window.ipc, original = native?.postMessage;
    const callbacks = window.__TAURI_INTERNALS__?.callbacks, wrapped = [];
    let invocation = 0;
    const postMessage = function (message) {
      try {
        const { cmd, payload, callback, error } = JSON.parse(message);
        if (cmd === "zedone_command" && payload?.invocation?.operation === "card.search") {
          const parameters = JSON.parse(payload.invocation.request).parameters;
          const request = ++invocation;
          push({ kind: "ipc", phase: "started", request, matchesInput: parameters.query === field()?.value,
            requestLength: parameters.query.length, requestScope: parameters.scope.kind === "space" ? "space" : "all" });
          if (callbacks instanceof Map) for (const [id, phase] of [[callback, "settled"], [error, "rejected"]]) {
            const original = callbacks.get(id);
            if (typeof original !== "function" || wrapped.length >= 128) continue;
            const wrapper = function (value) {
              let status;
              try { const result = JSON.parse(value); status = ["ok", "error"].includes(result?.status) ? result.status : "invalid"; }
              catch { status = "invalid"; }
              push({ kind: "ipc", phase, request, status });
              return original.apply(this, arguments);
            };
            callbacks.set(id, wrapper); wrapped.push({ id, original, wrapper });
          }
        }
      } catch { }
      return original.apply(native, arguments);
    };
    const bridge = native && { ...native, postMessage };
    if (bridge) window.ipc = bridge;
    return {
      snapshot: () => entries.map(entry => ({ ...entry })),
      stop() {
        observer.disconnect();
        for (const [type, listener] of listeners) document.removeEventListener(type, listener, true);
        for (const { id, original, wrapper } of wrapped) if (callbacks.get(id) === wrapper) callbacks.set(id, original);
        if (window.ipc === bridge) window.ipc = native;
      },
    };
  });
  const actions = [];
  async function bounded(work, fallback) {
    let timer;
    try {
      return await Promise.race([work, new Promise(resolve => { timer = setTimeout(() => resolve(fallback), 1000); })]);
    } finally { clearTimeout(timer); }
  }
  return {
    record(type, phase, selector) {
      const target = selector?.includes('name="query"') ? "query"
        : selector?.includes('name="search-scope"') ? "scope"
          : selector === ".search-submit" ? "submit" : selector === ".search-clear" ? "clear" : "other";
      actions.push({ type, phase, target, ms: Math.round(performance.now()) });
      if (actions.length > 128) actions.shift();
    },
    snapshot: async () => ({ events: await bounded(trace.evaluate(trace => trace.snapshot()), { unavailable: "trace timeout" }), actions: actions.map(action => ({ ...action })) }),
    async stop() {
      try { await bounded(trace.evaluate(trace => trace.stop())); }
      finally { await bounded(trace.dispose()); }
    },
  };
}
