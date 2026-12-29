import assert from "node:assert/strict";
import { runInNewContext } from "node:vm";
import { runAndroidCi } from "./check-android-ci.mjs";

export async function checkAndroidCiSuites() {
  function dispatch(args, failure = {}, failureAt = 0) {
    const calls = [];
    const code = runAndroidCi(args, {
      execPath: "fixture-bun",
      env: {},
      dir: "/fixture",
      log() {},
      spawnSync(command) {
        calls.push(Array.from(command).slice(1).map(arg => arg.replace("/fixture/", "")));
        return { exitCode: 0, ...(calls.length - 1 === failureAt ? failure : {}) };
      },
    });
    return { calls, exit: code === 0 ? undefined : code };
  }
  const product = "./check-product.mjs";
  const full = [
    [product, "--android"],
    ["./check-native-ui.mjs", "--suite", "android", "--install-debug"],
    ["./check-native-artifacts.mjs", "--apk", "android/app/build/outputs/apk/debug/app-debug.apk", "--abi", "x86_64"],
    ["./build-android-native.mjs", "--target", "aarch64", "--release"],
    ["./check-native-artifacts.mjs", "--apk", "android/app/build/outputs/apk/release/app-release-unsigned.apk", "--abi", "arm64-v8a"],
  ];
  for (const [args, expected] of [
    [[], full],
    [["product-native"], [[product, "--android-runtime"]]],
    [["product-x86_64"], [[product, "--android-x86_64"]]],
    [["product-arm64"], [[product, "--android-abi"]]],
    [["native-android"], full.slice(1, 3)],
    [["native-arm64"], full.slice(3, 5)],
  ]) {
    assert.deepEqual(dispatch(args), { calls: expected, exit: undefined });
  }
  for (const args of [["unknown"], ["shell"], ["pairing"], ["product-native", "extra"], ["native-android", "extra"], ["native-arm64", "extra"]]) {
    assert.throws(() => dispatch(args), /Unknown Android suite/);
  }

  const workflow = Bun.YAML.parse(await Bun.file(`${import.meta.dir}/../.github/workflows/android-environment.yml`).text());
  const jobs = workflow.jobs["android-checks"];
  const suites = ["product-native", "product-arm64", "native-android", "native-arm64"];
  assert.deepEqual(jobs.strategy.matrix.suite, suites);
  assert.equal(jobs.strategy["fail-fast"], false);
  assert.equal(jobs["timeout-minutes"], 15);
  const enabled = (step, suite) => runInNewContext(step.if || "true", { matrix: { suite }, startsWith: (value, prefix) => value.startsWith(prefix) });

  const arm64Native = jobs.steps.find(step => step.name === "Build and verify arm64 native Android APK without emulator");
  assert.deepEqual(suites.filter(suite => enabled(arm64Native, suite)), ["native-arm64"]);
  assert.equal(arm64Native.run, "bun scripts/check-android-ci.mjs '${{ matrix.suite }}'");

  const runtime = jobs.steps.find(step => step.name === "Prepare emulator runtime and KVM");
  const runtimeSuites = ["product-native", "native-android"];
  assert.deepEqual(suites.filter(suite => enabled(runtime, suite)), runtimeSuites);
  assert.ok(runtime.run.includes("sudo apt-get update\nsudo apt-get install --no-install-recommends -y libpulse0\n"));

  const environment = jobs.steps.find(step => step.name === "Check Android environment");
  assert.deepEqual(suites.filter(suite => enabled(environment, suite)), runtimeSuites);
  assert.equal(environment.env.SUITE, "${{ matrix.suite }}");
  assert.ok(environment.run.includes('bash scripts/check-android-environment.sh --prepare bun scripts/check-product.mjs --android-prepare -- bun scripts/check-android-ci.mjs "$SUITE"'));
  assert.ok(environment.run.includes('ZEDONE_ANDROID_PROBE_TARGETS=x86_64-linux-android bash scripts/check-android-environment.sh --prepare bun scripts/build-android-native.mjs --target x86_64 -- bun scripts/check-android-ci.mjs "$SUITE"'));

  const arm64Product = jobs.steps.find(step => step.name === "Check product ABI build without emulator");
  assert.deepEqual(suites.filter(suite => enabled(arm64Product, suite)), ["product-arm64"]);

  const negative = jobs.steps.find(step => step.name === "Check rejection and cleanup on compiler failure");
  const routing = jobs.steps.find(step => step.name === "Check Android CI routing and preparation guards");
  for (const control of [negative, routing]) {
    assert.deepEqual(suites.filter(suite => enabled(control, suite)), ["product-native"], "One mandatory owner must run shared infrastructure controls");
  }
  assert.ok(routing.run.includes("bun scripts/check-android-ci-suites.mjs"));
  assert.ok(routing.run.includes("bun scripts/check-ci-tool-caches.mjs"));
  assert.ok(!routing.run.includes("bun scripts/check-ci-rust.mjs"), "check-ci-rust.mjs is owned by host product checks");
  assert.ok(routing.run.includes("bash scripts/check-android-preparation.sh"));
  for (const required of ["Unexpected Bun version", 'test "$status" -eq 23', 'cmp "$test_dir/before" "$test_dir/after"', "existing-avd/sentinel"]) {
    assert.ok(negative.run.includes(required));
  }

  assert.ok(!JSON.stringify(workflow).includes("continue-on-error"));
  assert.ok(!JSON.stringify(workflow).includes("tauri-cli"));
  assert.ok(!JSON.stringify(workflow).includes("install-ci-tauri"));
  assert.ok(!JSON.stringify(workflow).includes("gen/android"));
  assert.deepEqual(workflow.jobs.android.needs, ["routing", "android-checks"]);
  assert.equal(workflow.jobs.android.if, "always()");
  assert.equal(workflow.jobs.android.steps[1].run, "bash scripts/ci-gate.sh");

  assert.deepEqual(dispatch([], { exitCode: 23 }), { calls: [full[0]], exit: 23 });
  assert.deepEqual(dispatch(["product-arm64"], { signalCode: "SIGTERM" }), { calls: [[product, "--android-abi"]], exit: 1 });
  for (const [suite, commands] of [["native-android", full.slice(1, 3)], ["native-arm64", full.slice(3, 5)]]) {
    for (let index = 0; index < commands.length; index++) {
      assert.deepEqual(dispatch([suite], { exitCode: 23 }, index), { calls: commands.slice(0, index + 1), exit: 23 });
      assert.deepEqual(dispatch([suite], { signalCode: "SIGTERM" }, index), { calls: commands.slice(0, index + 1), exit: 1 });
    }
  }
  console.log("Android CI routing: 4-suite native matrix, standalone Android emulator & arm64 release checks, strict aggregate and failure propagation passed.");
}

if (import.meta.main) {
  await checkAndroidCiSuites();
}
