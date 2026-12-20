import assert from "node:assert/strict";

export const ANDROID_CHECKS = Object.freeze([
  ["product-native", ["./check-product.mjs", "--android"]],
  ["native-android", ["./check-native-ui.mjs", "--suite", "android", "--install-debug"]],
  ["native-android", ["./check-native-artifacts.mjs", "--apk", "android/app/build/outputs/apk/debug/app-debug.apk", "--abi", "x86_64"]],
  ["native-arm64", ["./build-android-native.mjs", "--target", "aarch64", "--release"]],
  ["native-arm64", ["./check-native-artifacts.mjs", "--apk", "android/app/build/outputs/apk/release/app-release-unsigned.apk", "--abi", "arm64-v8a"]],
]);
export const ANDROID_PRODUCT_SLICES = new Map([
  ["product-native", [["product-native", ["./check-product.mjs", "--android-runtime"]]]],
  ["product-x86_64", [["product-x86_64", ["./check-product.mjs", "--android-x86_64"]]]],
  ["product-arm64", [["product-arm64", ["./check-product.mjs", "--android-abi"]]]],
]);

export function selectAndroidSuite(args = []) {
  const suite = args[0];
  assert.ok(
    args.length <= 1 && (suite === undefined || ANDROID_PRODUCT_SLICES.has(suite) || ANDROID_CHECKS.some(([name]) => name === suite)),
    "Unknown Android suite",
  );
  return ANDROID_PRODUCT_SLICES.has(suite)
    ? ANDROID_PRODUCT_SLICES.get(suite)
    : ANDROID_CHECKS.filter(([name]) => suite === undefined || name === suite);
}

export function runAndroidCi(args = [], {
  spawnSync = Bun.spawnSync,
  execPath = process.execPath,
  env = process.env,
  dir = import.meta.dir,
  log = console.log,
} = {}) {
  const selected = selectAndroidSuite(args);
  for (const [name, commandArgs] of selected) {
    log(`Android suite ${name}: ${commandArgs.join(" ")}`);
    const result = spawnSync([execPath, `${dir}/${commandArgs[0]}`, ...commandArgs.slice(1)], {
      env,
      stdin: "ignore",
      stdout: "inherit",
      stderr: "inherit",
    });
    if (result.exitCode || result.signalCode) return result.exitCode || 1;
  }
  return 0;
}

if (import.meta.main) {
  const code = runAndroidCi(Bun.argv.slice(2));
  if (code !== 0) process.exit(code);
}
