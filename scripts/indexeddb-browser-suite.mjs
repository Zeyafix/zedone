import assert from "node:assert/strict";

let source;
export async function runIndexedDbChecks(page, name, ...args) {
  assert.ok(["checkStore", "prepareRestart", "finishRestart", "dispose"].includes(name));
  if (!source) {
    const built = await Bun.build({ entrypoints: ["tests/indexeddb-intentions.browser.ts"], target: "browser", write: false });
    assert.ok(built.success, String(built.logs));
    const bundled = await built.outputs[0].text();
    source = bundled.replace(/export \{[^}]*\};?\s*$/, "");
    assert.notEqual(source, bundled, "Browser suite export shape changed");
  }
  const session = await page.context().newCDPSession(page);
  try {
    const result = await session.send("Runtime.evaluate", {
      expression: `(async()=>{${source}\nreturn ${name}(...${JSON.stringify(args)});})()`,
      awaitPromise: true, returnByValue: true,
    });
    assert.ok(!result.exceptionDetails, result.exceptionDetails?.exception?.description ?? result.exceptionDetails?.text);
    return result.result.value;
  } finally { await session.detach(); }
}
