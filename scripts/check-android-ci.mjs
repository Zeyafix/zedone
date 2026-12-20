import assert from "node:assert/strict";

const checks = [
  ["product-native", ["./check-product.mjs", "--android"]],
  ["native-android", ["./check-native-ui.mjs", "--suite", "android", "--install-debug"]],
  ["native-android", ["./check-native-artifacts.mjs", "--apk", "android/app/build/outputs/apk/debug/app-debug.apk", "--abi", "x86_64"]],
  ["native-arm64", ["./build-android-native.mjs", "--target", "aarch64", "--release"]],
  ["native-arm64", ["./check-native-artifacts.mjs", "--apk", "android/app/build/outputs/apk/release/app-release-unsigned.apk", "--abi", "arm64-v8a"]],
];
const productSlices = new Map([
  ["product-native", [["product-native", ["./check-product.mjs", "--android-runtime"]]]],
  ["product-x86_64", [["product-x86_64", ["./check-product.mjs", "--android-x86_64"]]]],
  ["product-arm64", [["product-arm64", ["./check-product.mjs", "--android-abi"]]]],
]);
const suite = Bun.argv[2];
assert.ok(
  Bun.argv.length <= 3 && (suite === undefined || productSlices.has(suite) || checks.some(([name]) => name === suite)),
  "Unknown Android suite",
);
const selected = productSlices.has(suite)
  ? productSlices.get(suite)
  : checks.filter(([name]) => suite === undefined || name === suite);
for (const [name, args] of selected) {
  console.log(`Android suite ${name}: ${args.join(" ")}`);
  const result = Bun.spawnSync([process.execPath, `${import.meta.dir}/${args[0]}`, ...args.slice(1)], {
    env: process.env,
    stdin: "ignore",
    stdout: "inherit",
    stderr: "inherit",
  });
  if (result.exitCode || result.signalCode) process.exit(result.exitCode || 1);
}
