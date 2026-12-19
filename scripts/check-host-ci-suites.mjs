import assert from "node:assert/strict";
import { relative, resolve } from "node:path";
import { runInNewContext } from "node:vm";

const productRoot = resolve(import.meta.dir, "..");
const versions = await Bun.file(resolve(productRoot, "scripts/environment-versions.json")).json();
const commands = calls => calls.map(command => JSON.stringify(command)).sort();

const product = await Bun.file(resolve(productRoot, "scripts/check-product.mjs")).text();
const pairing = product.slice(product.indexOf("async function checkWithClients("), product.indexOf("\nconst metadata"));
const makePair = new Function("Bun", "process", "resolve", "root", "env", "assert", "console", `return (${pairing});`);
const deferred = () => {
  let resolve, reject;
  const promise = new Promise((yes, no) => { resolve = yes; reject = no; });
  return { promise, resolve, reject };
};
for (const first of ["client", "native"]) {
  for (const fail of [false, true]) {
    const client = deferred(), native = deferred();
    const nativeError = new Error("native control failure");
    let started = false, settled = false;
    const paired = makePair({ spawn(command) {
      assert.deepEqual(command, ["fixture-bun", "test", resolve(productRoot, "tests/commands.test.ts")]);
      return { exited: client.promise };
    } }, { execPath: "fixture-bun" }, resolve, productRoot, {}, assert, { log() {} });
    const result = paired(() => { started = true; return native.promise; }, "paired control");
    const outcome = result.then(() => { settled = true; }, error => { settled = true; return error; });
    await Promise.resolve();
    assert.equal(started, true, "native starts without waiting for delivery tests");
    const finishClient = () => client.resolve(fail ? 23 : 0);
    const finishNative = () => fail ? native.reject(nativeError) : native.resolve();
    if (first === "client") finishClient(); else finishNative();
    for (let turn = 0; turn < 5; turn++) await Promise.resolve();
    assert.equal(settled, false, "a finished or failed side must still await its peer");
    if (first === "client") finishNative(); else finishClient();
    const error = await outcome;
    if (fail) {
      assert.ok(error instanceof AggregateError);
      assert.equal(error.message, "paired control");
      assert.equal(error.errors.length, 2);
      assert.ok(error.errors.includes(nativeError));
      assert.match(error.errors[0].message, /Client tests failed/);
    } else assert.equal(error, undefined);
  }
}
const interrupted = makePair({ spawn() { return { exited: Promise.resolve(0), signalCode: "SIGTERM" }; } },
  { execPath: "fixture-bun" }, resolve, productRoot, {}, assert, { log() {} });
await assert.rejects(interrupted(async () => {}, "signal control"), error =>
  error instanceof AggregateError && /Client tests interrupted/.test(error.errors[0].message));

const contractStart = product.indexOf("async function checkContracts() {");
const contractEnd = product.indexOf('\nconst generated = [', contractStart);
const unsafeStart = product.indexOf("async function checkUnsafe(");
const unsafeEnd = product.indexOf("\nif (!mode ||", unsafeStart);
assert.ok(unsafeStart > 0 && unsafeEnd > unsafeStart && contractStart > unsafeEnd && contractEnd > contractStart);
const productDriver = product.slice(0, unsafeStart)
  + "async function checkUnsafe(targets = []) { probe(targets); }\n"
  + product.slice(unsafeEnd, contractStart)
  + "async function checkContracts() { return contract(); }\n"
  + product.slice(contractEnd);
const executeProduct = new (Object.getPrototypeOf(async function () {}).constructor)(
  "Bun", "process", "assert", "resolve", "relative", "probe", "contract", "checkChannelPair", "randomUUID", "console", productDriver
    .replace(/^import .*;\r?\n/gm, "")
    .replaceAll("import.meta.dir", JSON.stringify(resolve(productRoot, "scripts"))));
const searchProbe = "cards::tests::search::search_thousand_card_probe_uses_authoritative_graph_without_an_index";
const passedSearch = "test result: ok. 1 passed; 0 failed; 0 ignored;";
async function productDispatch(mode, { failure, mismatch = false, serial = "emulator-5554", searchOutput = passedSearch, searchFailure, missingStorage = false } = {}) {
  const calls = [], probes = [], paired = [];
  let clients = 0, contracts = 0, error;
  const generated = Buffer.from("product contract fixture\n");
  try {
    await executeProduct({
      ...Bun, argv: ["fixture-bun", "product", ...(mode ? [mode] : [])],
      file(path) {
        return path.endsWith("source.properties") ? { text: async () => versions.android.ndk } : Bun.file(path);
      },
      spawn() { clients++; return { exited: Promise.resolve(0) }; },
      spawnSync(command) {
        calls.push(command);
        let stdout = Buffer.alloc(0);
        if (command.includes("metadata")) stdout = Buffer.from(JSON.stringify({
          workspace_members: ["core"], packages: [{ id: "core", name: "zedone-core", manifest_path: resolve(productRoot, "crates/core/Cargo.toml"), dependencies: [] }],
        }));
        else if (command.includes("--message-format=json")) stdout = Buffer.from([
          { reason: "compiler-artifact", profile: { test: true }, target: { name: "zedone_adapters" }, executable: "/fixture/native-tests" },
          ...(command.includes("--target") && !missingStorage ? [{ reason: "compiler-artifact", profile: { test: true }, target: { name: "zedone_storage" }, executable: "/fixture/storage-tests" }] : []),
        ].map(item => JSON.stringify(item)).join("\n") + "\n");
        else if (command.includes(searchProbe)) stdout = Buffer.from(searchOutput);
        else if (command.includes("getprop")) stdout = Buffer.from(({ "ro.kernel.qemu": "1", "ro.build.version.sdk": "33", "ro.product.cpu.abi": "x86_64" })[command.at(-1)]);
        else if (command.includes("shell") && command.at(-1).endsWith("/export-contract")) stdout = mismatch ? Buffer.from("wrong contract") : generated;
        else if (command.includes("shell") && command.some(arg => arg.includes("/test-"))) stdout = Buffer.from("test result: ok. 1 passed");
        return { exitCode: 0, stdout, ...(command.includes(mode === "--host-tests" ? "clippy" : "build") ? failure : {}), ...(command.includes(searchProbe) ? searchFailure : {}) };
      },
    }, {
      execPath: "fixture-bun", platform: process.platform,
      env: { ANDROID_SERIAL: serial, ANDROID_HOME: "/fixture/sdk", NDK_HOME: "/fixture/ndk" },
    }, assert, resolve, relative,
    targets => probes.push(targets), () => { contracts++; return generated; },
    async options => paired.push(options.test || "channel::tests::cross_platform_probe"),
    () => "00000000-0000-4000-8000-000000000001", { log() {}, error() {} });
  } catch (caught) { error = caught; }
  return { calls, probes, paired, clients, contracts, error };
}
for (const mode of [undefined, "--host-tests", "--host-build", "--check-types", "--android", "--android-native", "--android-prepare", "--android-runtime", "--android-x86_64", "--android-arm64", "--android-abi"]) {
  const noEmulator = ["--android-prepare", "--android-x86_64", "--android-arm64", "--android-abi"].includes(mode);
  const result = await productDispatch(mode, { serial: noEmulator ? null : "emulator-5554" });
  assert.equal(result.error, undefined, mode);
  assert.equal(result.clients, [undefined, "--host-tests"].includes(mode) ? 1 : 0, "Android slices must not rerun host client tests");
  assert.equal(result.contracts, ["--host-build", "--android-x86_64", "--android-arm64", "--android-abi"].includes(mode) ? 0 : 1, "Runtime/prepare slices own standalone Android contract checks");
  const searchCalls = result.calls.filter(call => call.includes(searchProbe));
  const hasSearch = [undefined, "--host-tests", "--android", "--android-native", "--android-runtime"].includes(mode);
  assert.equal(searchCalls.length, hasSearch ? 1 : 0, "Exactly one isolated probe in each runtime owner");
  if (hasSearch) {
    for (const flag of ['--ignored', '--exact', '--nocapture', '--test-threads=1']) assert.ok(searchCalls[0].includes(flag));
    for (const searchOutput of ['', 'test result: ok. 0 passed; 0 failed;', 'test result: ok. 2 passed; 0 failed;', `${passedSearch}\n${passedSearch}`, 'test result: FAILED. 1 passed; 1 failed;']) assert.ok((await productDispatch(mode, { searchOutput })).error);
    if (!mode?.startsWith('--android')) assert.ok(searchCalls[0].includes('--workspace'), 'Keep the original workspace feature unification and test profile');
    for (const searchFailure of [{ exitCode: 23 }, { signalCode: 'SIGTERM' }]) assert.ok((await productDispatch(mode, { searchFailure })).error);
  }
  if (mode?.startsWith("--android")) {
    const targets = ["--android-native", "--android-prepare", "--android-runtime", "--android-x86_64"].includes(mode) ? ["x86_64-linux-android"]
      : ["--android-arm64", "--android-abi"].includes(mode) ? ["aarch64-linux-android"]
      : ["x86_64-linux-android", "aarch64-linux-android"];
    const expectedProbes = mode === "--android-abi" ? [["--target", "aarch64-linux-android"], ["--target", "x86_64-linux-android"]]
      : ["--android-prepare", "--android-runtime"].includes(mode) ? []
      : targets.map(target => ["--target", target]);
    assert.deepEqual(result.probes, expectedProbes);
    assert.deepEqual(result.calls.filter(command => command.includes("build")).map(command => command[command.indexOf("--target") + 1]), targets);
    if (noEmulator) {
      assert.ok(!result.calls.some(command => command.includes("shell") || command.includes("push")));
      assert.deepEqual(result.paired, []);
    } else {
      assert.ok(result.calls.some(command => command.includes("shell") && command.at(-1).includes("/test-")), "Native Android tests must execute");
      assert.deepEqual(result.paired, ["channel::tests::cross_platform_probe", "pairing::tests::cross_platform_probe"]);
      assert.ok(result.calls.some(command => command.includes("shell") && command.at(-1).endsWith("/export-contract")));
      assert.ok((await productDispatch(mode, { mismatch: true })).error, "A different device contract must fail");
      assert.ok((await productDispatch(mode, { serial: "physical-device" })).error);
      assert.ok((await productDispatch(mode, { missingStorage: true })).error, "Missing search binary cannot skip the probe");
    }
  }
}
const searchSource = await Bun.file(resolve(productRoot, 'crates/storage/src/cards/tests/search.rs')).text();
assert.match(searchSource, /#\[ignore[^\n]*\]\s*async fn search_thousand_card_probe_uses_authoritative_graph_without_an_index/);
assert.ok(searchSource.includes('assert!(elapsed < Duration::from_secs(30));'));
for (const mode of [undefined, "--host-tests", "--host-build", "--android", "--android-native", "--android-prepare", "--android-runtime", "--android-x86_64", "--android-arm64", "--android-abi"]) {
  for (const failure of [{ exitCode: 23 }, { exitCode: 0, signalCode: "SIGTERM" }]) {
    const failed = await productDispatch(mode, { failure });
    assert.ok(failed.error, "Product build failure/signal must fail its slice");
  }
}

const hostFull = await productDispatch();
const hostTests = await productDispatch('--host-tests');
const hostBuild = await productDispatch('--host-build');
assert.deepEqual(commands([...hostTests.calls, ...hostBuild.calls].filter(call => !call.includes('metadata'))),
  commands(hostFull.calls.filter(call => !call.includes('metadata'))), 'Host slices retain every command exactly once except per-job metadata');
assert.deepEqual([...hostTests.probes, ...hostBuild.probes], hostFull.probes);
for (const guard of ["check-host-ci-suites.mjs", "check-android-ci-suites.mjs", "check-android-webview-target.mjs"]) {
  assert.ok(hostTests.calls.some(call => call.some(arg => arg.endsWith(guard))), `Host tests must run ${guard}`);
}
assert.ok(hostBuild.calls.some(call => call.includes('--lib') && call.includes('--bins') && call.includes('--release')));
const nativeRuntime = await productDispatch('--android-runtime');
assert.ok(nativeRuntime.calls.some(call => call.includes('--lib') && call.includes('--bins') && call.includes('--release')), 'Runtime must execute release CLI/exporter');
const nativeAbi = await productDispatch('--android-abi', { serial: null });
assert.ok(nativeAbi.calls.some(call => call.includes('--lib') && call.includes('--bins') && call.includes('--release')));
assert.deepEqual(nativeAbi.probes, [['--target', 'aarch64-linux-android'], ['--target', 'x86_64-linux-android']]);

const uiSource = (await Bun.file(resolve(productRoot, 'scripts/check-ui.mjs')).text())
  .replace(/^import .*;\r?\n/gm, '').replaceAll('import.meta.dir', JSON.stringify(resolve(productRoot, 'scripts')));
const executeUI = new (Object.getPrototypeOf(async function () {}).constructor)('Bun', 'process', 'assert', 'resolve', 'console', uiSource);
async function shellDispatch(mode, failure = {}, failureAt = -1) {
  const calls = [];
  let error;
  try {
    await executeUI({ ...Bun, argv: ['fixture-bun', 'ui', ...(mode ? [mode] : [])],
      spawnSync(command) {
        calls.push(command);
        return { exitCode: 0, stdout: Buffer.from(`v${versions.node}\n`), ...(calls.length - 1 === failureAt ? failure : {}) };
      },
    }, { execPath: 'fixture-bun', env: {} }, assert, resolve, { log() {} });
  } catch (cause) { error = cause; }
  return { calls, error };
}
const shellFull = await shellDispatch();
const shellMain = await shellDispatch('--main');
const shellConflicts = await shellDispatch('--conflicts');
for (const result of [shellFull, shellMain, shellConflicts]) assert.equal(result.error, undefined);
const sharedShell = command => command.includes('--version') || command.includes('ui:build') || command.includes('build') || command.includes('scripts/check-ui-browser.mjs');
assert.deepEqual(commands([...shellMain.calls, ...shellConflicts.calls].filter(call => !sharedShell(call))),
  commands(shellFull.calls.filter(call => !sharedShell(call))), 'Shell slices retain every nonshared check exactly once');
for (const [mode, result] of [[undefined, shellFull], ['--main', shellMain], ['--conflicts', shellConflicts]]) {
  assert.ok(result.calls.some(call => call.includes('ui:build')));
  assert.ok(result.calls.some(call => call.includes('build') && call.includes('shell-fixture')));
  assert.deepEqual(result.calls.filter(call => call.includes('scripts/check-ui-browser.mjs')).map(call => call.at(-1)), mode ? [mode] : ['--main', '--conflicts']);
  for (let index = 1; index < result.calls.length; index++) for (const failure of [{ exitCode: 23 }, { signalCode: 'SIGTERM' }]) {
    const failed = await shellDispatch(mode, failure, index);
    assert.ok(failed.error);
    assert.equal(failed.calls.length, index + 1, 'Shell failures/signals stop the selected pipeline');
  }
}
assert.ok(shellMain.calls.some(call => call.includes('--manifest-path') && call.includes('ui/src-tauri/Cargo.toml') && call.includes('-p') && call.includes('zedone-adapters') && call.includes('--bin') && call.includes('zedone')));
assert.ok((await shellDispatch('invalid')).error);

const workflow = Bun.YAML.parse(await Bun.file(resolve(productRoot, ".github/workflows/prototype-foundation.yml")).text());
const suites = ["product", "product-build", "shell", "shell-conflicts"];
const expectedSteps = [
  ["matrix.suite == 'product'", "bun scripts/check-product.mjs --host-tests", "."],
  ["matrix.suite == 'product-build'", "bun scripts/check-product.mjs --host-build", "."],
  ["matrix.suite == 'shell'", "bun run ui:check --main", "."],
  ["matrix.suite == 'shell-conflicts'", "bun run ui:check --conflicts", "."],
];
for (const [os, runner] of [["linux", "ubuntu-24.04"], ["windows", "windows-2025"]]) {
  const job = workflow.jobs[`${os}-checks`];
  assert.deepEqual(job.strategy.matrix.suite, os === 'windows'
    ? ['shell', 'product', 'product-build', 'shell-conflicts'] : ['product', 'product-build', 'shell', 'shell-conflicts']);
  assert.equal(job.strategy['max-parallel'], undefined);
  assert.equal(job.strategy["fail-fast"], false);
  assert.equal(job["runs-on"], runner);
  for (const suite of job.strategy.matrix.suite) {
    const raw = job["timeout-minutes"];
    const actual = typeof raw === "number" ? raw : runInNewContext(raw.replace(/^\$\{\{\s*|\s*\}\}$/g, ""), { matrix: { suite } });
    assert.equal(actual, os === "linux" ? 10 : ["shell", "product"].includes(suite) ? 15 : 12);
  }
  assert.equal(job.defaults.run.shell, "pwsh");
  assert.equal(job.steps.find(step => step.uses === "./.github/actions/prepare-host-check").with.suite, "${{ matrix.suite }}");
  assert.deepEqual(job.steps.filter(step => step.run).map(step => [step.if, step.run, step["working-directory"] || "."]), expectedSteps);
  const gate = workflow.jobs[os];
  assert.equal(gate.name, `check (${runner})`);
  assert.deepEqual(gate.needs, ['routing', `${os}-checks`]);
  assert.equal(gate.if, "always()");
  assert.equal(gate["timeout-minutes"], 1);
  assert.equal(gate.steps.length, 2);
  assert.equal(gate.steps[1].env.RESULT, "${{ needs." + os + "-checks.result }}");
  assert.equal(gate.steps[1].run, 'bash scripts/ci-gate.sh');
}
assert.ok(!JSON.stringify(workflow).includes("continue-on-error"));

const preparation = Bun.YAML.parse(await Bun.file(resolve(productRoot, ".github/actions/prepare-host-check/action.yml")).text());
const restores = preparation.runs.steps.filter(step => step.uses?.startsWith("actions/cache/restore@") && step.id !== 'browser-cache');
assert.equal(restores.length, 2);
assert.equal(restores[0].with["lookup-only"], true);
assert.equal(restores[0].with["restore-keys"], "zedone-rust-v2-host-${{ inputs.suite }}-${{ steps.versions.outputs.cache-platform }}-x64-");
assert.equal(restores[1].with.path, "${{ steps.versions.outputs.cache-paths }}");
assert.ok(restores[1].with["restore-keys"].includes("zedone-rust-v2-host-${{ steps.versions.outputs.cache-seed }}-${{ steps.versions.outputs.cache-platform }}-x64-"));
for (const os of ["Windows", "Linux", "macOS"]) {
  for (const suite of ["all", ...suites]) {
    for (const matchedKey of ["", "existing-suite-key"]) {
      const context = { runner: { os }, inputs: { suite }, matchedKey };
      const seed = restores[1].if.replace("steps.suite-cache.outputs.cache-matched-key", "matchedKey");
      assert.equal(runInNewContext(seed, context), os !== "macOS" && suite !== "all" && matchedKey === "");
      assert.equal(runInNewContext(restores[0].if, context), os !== "macOS" && suite !== "all");
    }
  }
}
const cache = preparation.runs.steps.find(step => step.uses?.startsWith("Swatinem/rust-cache@"));
assert.equal(cache.with["prefix-key"], "zedone-rust-v2");
assert.equal(cache.with["save-if"], "${{ (github.ref == 'refs/heads/main' || github.ref == 'refs/heads/nightly' || github.ref == 'refs/heads/migration/rust-native') }}");
const cacheExpression = cache.with["shared-key"].replace(/^\$\{\{\s*|\s*\}\}$/g, "");
const cacheNames = ["all", ...suites].map(suite => runInNewContext(cacheExpression, {
  inputs: { suite }, format: (pattern, value) => pattern.replace("{0}", value),
}));
assert.deepEqual(cacheNames, ["host", ...suites.map(suite => `host-${suite}`)]);
console.log("Host CI routing/pairing/workflow: exact full/slice coverage, both OS 4-suite matrices/budgets/strict gates, v2 cache owners/fallback and failure draining passed.");
await import('./check-ui-main-slices.mjs');
