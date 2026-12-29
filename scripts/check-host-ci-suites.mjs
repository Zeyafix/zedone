import assert from "node:assert/strict";
import { resolve } from "node:path";
import { runInNewContext } from "node:vm";
import {
  HOST_CI_GUARD_SCRIPTS,
  SEARCH_PROBE,
  checkWithClients,
  runProductCheck,
} from "./check-product.mjs";

const productRoot = resolve(import.meta.dir, "..");

export async function checkHostCiSuites() {
  const versions = await Bun.file(resolve(productRoot, "scripts/environment-versions.json")).json();
  const commands = calls => calls.map(command => JSON.stringify(command)).sort();

  const deferred = () => {
    let resolveDeferred, rejectDeferred;
    const promise = new Promise((yes, no) => { resolveDeferred = yes; rejectDeferred = no; });
    return { promise, resolve: resolveDeferred, reject: rejectDeferred };
  };
  for (const first of ["client", "native"]) {
    for (const fail of [false, true]) {
      const client = deferred(), native = deferred();
      const nativeError = new Error("native control failure");
      let started = false, settled = false;
      const result = checkWithClients(
        () => { started = true; return native.promise; },
        "paired control",
        {
          root: productRoot,
          execPath: "fixture-bun",
          env: {},
          log() {},
          spawn(command) {
            assert.deepEqual(command, ["fixture-bun", "test", resolve(productRoot, "tests/commands.test.ts")]);
            return { exited: client.promise };
          },
        },
      );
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
  await assert.rejects(
    checkWithClients(async () => {}, "signal control", {
      root: productRoot,
      execPath: "fixture-bun",
      env: {},
      log() {},
      spawn() { return { exited: Promise.resolve(0), signalCode: "SIGTERM" }; },
    }),
    error => error instanceof AggregateError && /Client tests interrupted/.test(error.errors[0].message),
  );

  const passedSearch = "test result: ok. 1 passed; 0 failed; 0 ignored;";
  async function productDispatch(mode, { failure, mismatch = false, serial = "emulator-5554", searchOutput = passedSearch, searchFailure, missingStorage = false } = {}) {
    const calls = [], probes = [], paired = [];
    let clients = 0, contracts = 0, error;
    const generated = Buffer.from("product contract fixture\n");
    try {
      await runProductCheck({
        mode,
        root: productRoot,
        bunVersion: versions.bun,
        execPath: "fixture-bun",
        platform: process.platform,
        env: { ANDROID_SERIAL: serial, ANDROID_HOME: "/fixture/sdk", NDK_HOME: "/fixture/ndk" },
        readFileText(path) {
          return path.endsWith("source.properties") ? Promise.resolve(versions.android.ndk) : Bun.file(path).text();
        },
        readFileBytes: async () => generated,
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
          else if (command.includes(SEARCH_PROBE)) stdout = Buffer.from(searchOutput);
          else if (command.includes("getprop")) stdout = Buffer.from(({ "ro.kernel.qemu": "1", "ro.build.version.sdk": "33", "ro.product.cpu.abi": "x86_64" })[command.at(-1)]);
          else if (command.includes("shell") && command.at(-1).endsWith("/export-contract")) stdout = mismatch ? Buffer.from("wrong contract") : generated;
          else if (command.includes("shell") && command.some(arg => arg.includes("/test-"))) stdout = Buffer.from("test result: ok. 1 passed");
          return { exitCode: 0, stdout, ...(command.includes(mode === "--host-tests" ? "clippy" : "build") ? failure : {}), ...(command.includes(SEARCH_PROBE) ? searchFailure : {}) };
        },
        checkUnsafe: async (targets = [], _extraEnv = {}, options = {}) => { probes.push({ targets, checkComments: options.checkComments !== false }); },
        checkContracts: async () => { contracts++; return generated; },
        checkChannelPair: async options => { paired.push(options.test || "channel::tests::cross_platform_probe"); },
        randomUUID: () => "00000000-0000-4000-8000-000000000001",
        log() {},
        writeStderr() {},
      });
    } catch (caught) { error = caught; }
    return { calls, probes, paired, clients, contracts, error };
  }

  assert.ok((await productDispatch("--unknown-mode")).error, "Unknown product check mode must fail");

  for (const mode of [undefined, "--host-tests", "--host-build", "--check-types", "--android", "--android-native", "--android-prepare", "--android-runtime", "--android-x86_64", "--android-arm64", "--android-abi"]) {
    const noEmulator = ["--android-prepare", "--android-x86_64", "--android-arm64", "--android-abi"].includes(mode);
    const result = await productDispatch(mode, { serial: noEmulator ? null : "emulator-5554" });
    assert.equal(result.error, undefined, mode);
    assert.equal(result.clients, [undefined, "--host-tests"].includes(mode) ? 1 : 0, "Android slices must not rerun host client tests");
    assert.equal(result.contracts, ["--host-build", "--android-runtime", "--android-x86_64", "--android-arm64", "--android-abi"].includes(mode) ? 0 : 1, "Prepare slice owns standalone Android contract checks without duplicating them in runtime");
    const searchCalls = result.calls.filter(call => call.includes(SEARCH_PROBE));
    const hasSearch = [undefined, "--host-tests", "--android", "--android-native", "--android-runtime"].includes(mode);
    assert.equal(searchCalls.length, hasSearch ? 1 : 0, "Exactly one isolated probe in each runtime owner");
    if (hasSearch) {
      for (const flag of ["--ignored", "--exact", "--nocapture", "--test-threads=1"]) assert.ok(searchCalls[0].includes(flag));
      for (const searchOutput of ["", "test result: ok. 0 passed; 0 failed;", "test result: ok. 2 passed; 0 failed;", `${passedSearch}\n${passedSearch}`, "test result: FAILED. 1 passed; 1 failed;"]) assert.ok((await productDispatch(mode, { searchOutput })).error);
      if (!mode?.startsWith("--android")) assert.ok(searchCalls[0].includes("--workspace"), "Keep the original workspace feature unification and test profile");
      for (const searchFailure of [{ exitCode: 23 }, { signalCode: "SIGTERM" }]) assert.ok((await productDispatch(mode, { searchFailure })).error);
    }
    if (mode?.startsWith("--android")) {
      const targets = ["--android-native", "--android-prepare", "--android-runtime", "--android-x86_64"].includes(mode) ? ["x86_64-linux-android"]
        : ["--android-arm64", "--android-abi"].includes(mode) ? ["aarch64-linux-android"]
        : ["x86_64-linux-android", "aarch64-linux-android"];
      const expectedProbes = mode === "--android-abi" ? [{ targets: ["--target", "aarch64-linux-android"], checkComments: false }]
        : ["--android-prepare", "--android-runtime"].includes(mode) ? []
        : targets.map(target => ({ targets: ["--target", target], checkComments: true }));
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
  const searchSource = await Bun.file(resolve(productRoot, "crates/storage/src/cards/tests/search.rs")).text();
  assert.match(searchSource, /#\[ignore[^\n]*\]\s*async fn search_thousand_card_probe_uses_authoritative_graph_without_an_index/);
  assert.ok(searchSource.includes("assert!(elapsed < Duration::from_secs(30));"));
  for (const mode of [undefined, "--host-tests", "--host-build", "--android", "--android-native", "--android-prepare", "--android-runtime", "--android-x86_64", "--android-arm64", "--android-abi"]) {
    for (const failure of [{ exitCode: 23 }, { exitCode: 0, signalCode: "SIGTERM" }]) {
      const failed = await productDispatch(mode, { failure });
      assert.ok(failed.error, "Product build failure/signal must fail its slice");
    }
  }

  const hostFull = await productDispatch();
  const hostTests = await productDispatch("--host-tests");
  const hostBuild = await productDispatch("--host-build");
  assert.deepEqual(commands([...hostTests.calls, ...hostBuild.calls].filter(call => !call.includes("metadata"))),
    commands(hostFull.calls.filter(call => !call.includes("metadata"))), "Host slices retain every command exactly once except per-job metadata");
  assert.deepEqual([...hostTests.probes, ...hostBuild.probes], hostFull.probes);
  assert.ok(hostTests.calls.some(call => call.includes(resolve(productRoot, "scripts/source-comments.mjs"))), "Host tests must enforce full-repo source comment policy");
  for (const guard of HOST_CI_GUARD_SCRIPTS) {
    assert.ok(hostTests.calls.some(call => call.includes(resolve(productRoot, guard))), `Host tests must explicitly run ${guard}`);
  }
  assert.ok(
    hostTests.calls.some(call => call[1] === resolve(productRoot, "scripts/impact.mjs") && call[2] === "--check" && call[3] === "--core"),
    "Host product suite must own core impact snapshots",
  );
  assert.ok(
    !hostTests.calls.some(call => call[1] === resolve(productRoot, "scripts/impact.mjs") && call.includes("--native")),
    "Host product suite must not duplicate native impact snapshot ownership",
  );
  assert.ok(hostBuild.calls.some(call => call.includes("--lib") && call.includes("--bins") && call.includes("--release")));
  const nativeRuntime = await productDispatch("--android-runtime");
  assert.ok(nativeRuntime.calls.some(call => call.includes("--lib") && call.includes("--bins") && call.includes("--release")), "Runtime must execute release CLI/exporter");
  const nativeAbi = await productDispatch("--android-abi", { serial: null });
  assert.ok(nativeAbi.calls.some(call => call.includes("--lib") && call.includes("--bins") && call.includes("--release")));
  assert.deepEqual(nativeAbi.probes, [{ targets: ["--target", "aarch64-linux-android"], checkComments: false }]);

  const workflow = Bun.YAML.parse(await Bun.file(resolve(productRoot, ".github/workflows/prototype-foundation.yml")).text());
  const suites = ["product", "product-build", "native"];
  for (const [os, runner] of [["linux", "ubuntu-24.04"], ["windows", "windows-2025"]]) {
    const job = workflow.jobs[`${os}-checks`];
    assert.deepEqual(job.strategy.matrix.suite, os === "windows" ? ["native", "product", "product-build"] : suites);
    assert.equal(job.strategy["max-parallel"], undefined);
    assert.equal(job.strategy["fail-fast"], false);
    assert.equal(job["runs-on"], runner);
    for (const suite of job.strategy.matrix.suite) {
      const raw = job["timeout-minutes"];
      const actual = typeof raw === "number" ? raw : runInNewContext(raw.replace(/^\$\{\{\s*|\s*\}\}$/g, ""), { matrix: { suite } });
      assert.equal(actual, os === "linux" ? 10 : suite === "native" ? 20 : suite === "product" ? 15 : 12);
    }
    assert.equal(job.defaults.run.shell, "pwsh");
    assert.equal(job.steps.find(step => step.uses === "./.github/actions/prepare-host-check").with.suite, "${{ matrix.suite }}");
    const runSteps = job.steps.filter(step => step.run);
    assert.equal(runSteps.length, 3);
    assert.equal(runSteps[0].run, "bun scripts/check-product.mjs --host-tests");
    assert.equal(runSteps[1].run, "bun scripts/check-product.mjs --host-build");
    assert.ok(runSteps[2].run.includes("bun scripts/check-native-ui.mjs --suite impact"));
    assert.ok(!runSteps[2].run.includes("--suite host"), "CI native suite must not duplicate shared zedone-ui tests already executed by product");
    if (os === "windows") {
      assert.ok(runSteps[2].run.includes("bun scripts/check-native-ui.mjs --suite windows"));
      assert.ok(runSteps[2].run.includes("bun scripts/build-windows-native.mjs --release"));
    }
    const gate = workflow.jobs[os];
    assert.equal(gate.name, `check (${runner})`);
    assert.deepEqual(gate.needs, ["routing", `${os}-checks`]);
    assert.equal(gate.if, "always()");
    assert.equal(gate["timeout-minutes"], 1);
    assert.equal(gate.steps.length, 2);
    assert.equal(gate.steps[1].env.RESULT, "${{ needs." + os + "-checks.result }}");
    assert.equal(gate.steps[1].run, "bash scripts/ci-gate.sh");
  }
  assert.ok(!JSON.stringify(workflow).includes("continue-on-error"));
  assert.ok(!JSON.stringify(workflow).includes("playwright"));

  const preparation = Bun.YAML.parse(await Bun.file(resolve(productRoot, ".github/actions/prepare-host-check/action.yml")).text());
  const versionStep = preparation.runs.steps[0];
  assert.ok(versionStep.run.includes("@($registryPath, $cargoGitPath, $rootTarget, $rootTarget)"), "Native cache lookup must mirror rust-cache's two-workspace target path list");
  const restores = preparation.runs.steps.filter(step => step.uses?.startsWith("actions/cache/restore@"));
  assert.equal(restores.length, 2);
  assert.equal(restores[0].with["lookup-only"], true);
  assert.equal(restores[0].with.path, "${{ steps.versions.outputs.lookup-paths }}");
  assert.equal(restores[0].with["restore-keys"], "zedone-rust-v2-host-${{ inputs.suite }}-${{ steps.versions.outputs.cache-platform }}-x64-");
  assert.equal(restores[1].with.path, "${{ steps.versions.outputs.seed-paths }}");
  assert.equal(restores[1].with["restore-keys"], "zedone-rust-v2-host-${{ steps.versions.outputs.cache-seed }}-${{ steps.versions.outputs.cache-platform }}-x64-");
  for (const os of ["Windows", "Linux", "macOS"]) {
    for (const suite of ["all", ...suites]) {
      for (const matchedKey of ["", "existing-suite-key"]) {
        const context = { runner: { os }, inputs: { suite }, matchedKey };
        const seed = restores[1].if.replace("steps.suite-cache.outputs.cache-matched-key", "matchedKey");
        assert.equal(runInNewContext(seed, context), os !== "macOS" && suite !== "all" && suite !== "product" && matchedKey === "");
        assert.equal(runInNewContext(restores[0].if, context), os !== "macOS" && suite !== "all");
      }
    }
  }
  const cache = preparation.runs.steps.find(step => step.uses?.startsWith("Swatinem/rust-cache@"));
  assert.equal(cache.with["prefix-key"], "zedone-rust-v2");
  assert.equal(cache.with["save-if"], "${{ github.ref == 'refs/heads/main' || github.ref == 'refs/heads/nightly' }}");
  const cacheExpression = cache.with["shared-key"].replace(/^\$\{\{\s*|\s*\}\}$/g, "");
  const cacheNames = ["all", ...suites].map(suite => runInNewContext(cacheExpression, {
    inputs: { suite }, format: (pattern, value) => pattern.replace("{0}", value),
  }));
  assert.deepEqual(cacheNames, ["host", ...suites.map(suite => `host-${suite}`)]);

  for (const guard of HOST_CI_GUARD_SCRIPTS) {
    const source = await Bun.file(resolve(productRoot, guard)).text();
    assert.ok(!/\bnew\s+Function\s*\(/.test(source), `${guard} must not eval sliced script source via Function constructor`);
    assert.ok(!/Object\.getPrototypeOf\s*\(\s*async\s+function/.test(source), `${guard} must not construct AsyncFunction from sliced script source`);
    assert.ok(!/\bawait\s+import\s*\(\s*["']\.\/check-/.test(source), `${guard} must not hide chained guards behind EOF dynamic imports`);
  }

  console.log("Host CI routing/pairing/workflow: exact native 3-suite matrices/budgets/strict gates, v2 cache owners/fallback and failure draining passed.");
}

if (import.meta.main) {
  await checkHostCiSuites();
}
