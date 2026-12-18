import assert from "node:assert/strict";

const checks = [
  ["product-native", ["./check-product.mjs", "--android"]],
  ["shell", ["./check-ui-android-ci.mjs"]],
  ["pairing", ["./prepare-pairing-app-ci.mjs"]],
  ["pairing", ["./build-ui-android.mjs", "x86_64", "--pairing-acceptance"]],
  ["pairing", ["./check-pairing-app.mjs"]],
];
const productSlices = new Map([
  ["product-native", [["product-native", ["./check-product.mjs", "--android-runtime"]]]],
  ["product-x86_64", [["product-x86_64", ["./check-product.mjs", "--android-x86_64"]]]],
  ["product-arm64", [["product-arm64", ["./check-product.mjs", "--android-abi"]]]],
]);
const preparedPairing = new Map([
  ["pairing-standard", [
    ["pairing", ["./prepare-pairing-app-ci.mjs", "--prepared"]],
    ["pairing", ["./check-pairing-app.mjs", "--standard"]],
  ]],
  ["pairing-tags", [
    ["pairing", ["./prepare-pairing-app-ci.mjs", "--prepared"]],
    ["pairing", ["./check-pairing-app.mjs", "--ci-tags"]],
  ]],
  ["pairing-positions-agent", [
    ["pairing", ["./prepare-pairing-app-ci.mjs", "--prepared"]],
    ["pairing", ["./check-pairing-app.mjs", "--positions"]],
    ["pairing", ["./check-pairing-app.mjs", "--agent"]],
  ]],
]);
const pairingSlices = new Map([['pairing-agent', '--agent'], ['pairing-tags-convergence', '--tags-convergence'], ['pairing-tags-names', '--tags-names'], ['pairing-tags-deletion', '--tags-deletion'], ['pairing-fields', '--fields-card'], ['pairing-fields-space', '--fields-space'], ['pairing-fields-column', '--fields-column'], ['pairing-history', '--history'], ['pairing-placements', '--placements'], ['pairing-container-deletion', '--container-deletion'], ['pairing-positions', '--positions'], ['pairing-positions-cross', '--positions-cross'], ['pairing-positions-same', '--positions-same']]);
const suite = Bun.argv[2];
assert.ok(Bun.argv.length <= 3 && (suite === undefined || productSlices.has(suite) || preparedPairing.has(suite) || pairingSlices.has(suite) || checks.some(([name]) => name === suite)), "Unknown Android suite");
const selected = productSlices.has(suite) ? productSlices.get(suite)
  : preparedPairing.has(suite) ? preparedPairing.get(suite)
  : pairingSlices.has(suite) ? checks.filter(([name]) => name === 'pairing').map(([name, args]) => [name, args[0].endsWith('/check-pairing-app.mjs') ? [...args, pairingSlices.get(suite)] : args])
  : checks.filter(([name]) => suite === undefined || name === suite);
for (const [name, args] of selected) {
  console.log(`Android suite ${name}: ${args.join(" ")}`);
  const result = Bun.spawnSync([process.execPath, `${import.meta.dir}/${args[0]}`, ...args.slice(1)], {
    env: process.env, stdin: "ignore", stdout: "inherit", stderr: "inherit",
  });
  if (result.exitCode || result.signalCode) process.exit(result.exitCode || 1);
}
