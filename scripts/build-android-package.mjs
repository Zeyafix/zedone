import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { existsSync, readFileSync } from "node:fs";
import { resolve } from "node:path";
import { parseArgs } from "node:util";
import { androidPackage } from "./android-package.mjs";
import { verifyAndroidNotices } from "./package-notices.mjs";

const root = resolve(import.meta.dir, "..");
const { values, positionals } = parseArgs({
  args: Bun.argv.slice(2),
  options: Object.fromEntries(
    ["channel", "version", "target", "output", "signing"].map(name => [name, { type: "string" }]),
  ),
  allowPositionals: false,
});
assert.equal(positionals.length, 0);
for (const key of ["channel", "version", "target", "output", "signing"]) {
  assert.ok(values[key], `--${key} required`);
}
assert.ok(["x86_64", "aarch64"].includes(values.target), "Unsupported Android target");
const identity = androidPackage(values.channel, values.version);
const versions = await Bun.file(resolve(root, "scripts/environment-versions.json")).json();
assert.equal(Bun.version, versions.bun);
for (const key of ["JAVA_HOME", "ANDROID_HOME", "NDK_HOME", "ZEDONE_ANDROID_STORE_PASSWORD", "ZEDONE_ANDROID_KEY_PASSWORD"]) {
  assert.ok(process.env[key], `${key} required`);
}
const signing = await Bun.file(resolve(values.signing)).json();
assert.equal(signing.channel, identity.channel, "Signing identity belongs to another channel");
assert.deepEqual(Object.keys(signing).sort(), ["alias", "certificate_sha256", "channel", "keystore"], "Unexpected signing properties");
assert.match(signing.certificate_sha256, /^[a-fA-F0-9]{64}$/);
assert.match(signing.alias, /^[a-zA-Z0-9_.-]+$/);
assert.ok(existsSync(resolve(signing.keystore)), "Keystore not found");
const output = resolve(values.output);
assert.ok(!existsSync(output), "Output already exists; use a new directory");
const executable = name => (process.platform === "win32" ? `${name}.exe` : name);
const keytool = resolve(process.env.JAVA_HOME, "bin", executable("keytool"));
const signerEnv = {
  ...process.env,
  ZEDONE_ANDROID_STORE_PASSWORD: process.env.ZEDONE_ANDROID_STORE_PASSWORD,
  ZEDONE_ANDROID_KEY_PASSWORD: process.env.ZEDONE_ANDROID_KEY_PASSWORD,
};
const certificateResult = Bun.spawnSync(
  [keytool, "-exportcert", "-keystore", resolve(signing.keystore), "-alias", signing.alias, "-storepass:env", "ZEDONE_ANDROID_STORE_PASSWORD"],
  { env: signerEnv, stdin: "ignore" },
);
assert.equal(certificateResult.exitCode, 0, "Unable to read signing certificate");
assert.equal(createHash("sha256").update(certificateResult.stdout).digest("hex"), signing.certificate_sha256.toLowerCase(), "Signing certificate mismatch");
const keyCheck = Bun.spawnSync(
  [keytool, "-certreq", "-keystore", resolve(signing.keystore), "-alias", signing.alias, "-storepass:env", "ZEDONE_ANDROID_STORE_PASSWORD", "-keypass:env", "ZEDONE_ANDROID_KEY_PASSWORD"],
  { env: signerEnv, stdin: "ignore" },
);
assert.equal(keyCheck.exitCode, 0, "Unable to verify Android signing key password");
verifyAndroidNotices([], root);

const build = Bun.spawnSync(
  [
    process.execPath,
    resolve(root, "scripts/build-android-native.mjs"),
    "--target", values.target,
    "--release",
    "--channel", identity.channel,
    "--version", identity.version,
    "--signing", resolve(values.signing),
    "--output", output,
  ],
  { cwd: root, env: signerEnv, stdin: "ignore", stdout: "inherit", stderr: "inherit" },
);
assert.equal(build.exitCode, 0, "Native Android release build failed");

const receipt = JSON.parse(readFileSync(resolve(output, "receipt.json"), "utf8"));
const apkName = `ZeDone-${identity.channel}-${identity.version}-android-${values.target}.apk`;
const normalized = {
  ...identity,
  target: values.target,
  apk: apkName,
  sha256: receipt.sha256,
  certificate_sha256: signing.certificate_sha256.toLowerCase(),
  source: receipt.source,
  source_tree: receipt.source_tree,
  source_status: receipt.source_status,
  forbidden_crates: receipt.forbidden_crates,
  forbidden_entries: receipt.forbidden_entries,
  entry_count: receipt.entry_count,
  tools: versions,
};
await Bun.write(resolve(output, "receipt.json"), JSON.stringify(normalized, null, 2));
console.log(JSON.stringify(normalized, null, 2));
