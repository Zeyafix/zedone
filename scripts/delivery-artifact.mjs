import assert from "node:assert/strict";
import { copyFileSync, existsSync, lstatSync, mkdirSync, readFileSync, readdirSync, writeFileSync } from "node:fs";
import { basename, dirname, join, resolve } from "node:path";
import { parseArgs } from "node:util";
import { digest, writeNotices } from "./package-notices.mjs";
import { deliveryGates } from "./delivery-source.mjs";
import { androidPackage } from "./android-package.mjs";

const legalFiles = ["LICENSE.txt", "CC-BY-NC-SA-4.0.txt", "THIRD_PARTY_NOTICES.txt", "ANDROID-SERVICES.txt"];
function packageName({ channel, version, platform, target }) {
  return `ZeDone-${channel}-${version}-${platform}-${platform === "windows" ? "x64.exe" : `${target}.apk`}`;
}
function validateProvenance(value, acceptance) {
  assert.equal(value.schema, 1);
  assert.equal(value.repository, "Zeyafix/zedone");
  assert.match(value.source, /^[a-f0-9]{40}$/);
  assert.match(value.tree, /^[a-f0-9]{40}$/);
  androidPackage(value.channel, value.version);
  assert.ok(Array.isArray(value.checks), "Missing source checks");
  if (!acceptance) {
    assert.equal(value.tag, value.channel === "stable" ? `v${value.version.slice(0, -2)}` : null);
    assert.ok(value.channel !== "stable" || value.version.endsWith(".0"));
    assert.deepEqual(value.checks.map(check => check.name).sort(), Object.keys(deliveryGates).sort());
    for (const check of value.checks) {
      assert.equal(check.path, deliveryGates[check.name]);
      assert.ok([check.check, check.run, check.attempt].every(number => Number.isSafeInteger(number) && number > 0), "Invalid CI evidence");
    }
  }
}

export function stageArtifact({ provenance, receipt, binary, output, platform, target, acceptance = false }) {
  validateProvenance(provenance, acceptance);
  assert.ok(["windows", "android"].includes(platform));
  assert.ok(platform === "windows" ? target === "x86_64-pc-windows-msvc" : ["x86_64", "aarch64"].includes(target));
  assert.equal(receipt.source, provenance.source, "Receipt source differs");
  assert.equal(receipt.source_tree, provenance.tree, "Receipt source tree differs");
  assert.equal(receipt.channel, provenance.channel, "Receipt channel differs");
  assert.equal(receipt.version, provenance.version, "Receipt version differs");
  assert.equal(receipt.target, target, "Receipt target differs");
  assert.ok(platform === "windows" ? typeof receipt.dirty === "boolean" : typeof receipt.source_status === "string", "Missing source status");
  const dirty = platform === "windows" ? receipt.dirty : !!receipt.source_status;
  assert.ok(acceptance || !dirty, "Distributable requires a clean checkout");
  assert.ok(lstatSync(binary).isFile() && !lstatSync(binary).isSymbolicLink(), "Expected a regular package file");
  const file = basename(binary), hash = digest(readFileSync(binary));
  const expectedName = packageName({ ...provenance, platform, target });
  assert.equal(file, expectedName, "Unexpected package name");
  assert.equal(hash, platform === "windows" ? receipt.installer_sha256 : receipt.sha256, "Package checksum differs");
  if (platform === "android") assert.match(receipt.certificate_sha256, /^[a-f0-9]{64}$/);
  assert.ok(!existsSync(output), "Output must not exist");
  mkdirSync(dirname(output), { recursive: true });
  mkdirSync(output);
  copyFileSync(binary, join(output, file));
  writeNotices(output);
  const manifest = { schema: provenance.schema, repository: provenance.repository, channel: provenance.channel, version: provenance.version, source: provenance.source, tree: provenance.tree, tag: provenance.tag, checks: provenance.checks, platform, target, acceptance_only: acceptance, source_dirty: dirty,
    ...(platform === "android" ? { certificate_sha256: receipt.certificate_sha256 } : {}),
    files: readdirSync(output).sort().map(name => ({ name, bytes: lstatSync(join(output, name)).size, sha256: digest(readFileSync(join(output, name))) })) };
  writeFileSync(join(output, "manifest.json"), JSON.stringify(manifest, null, 2) + "\n");
  writeFileSync(join(output, "SHA256SUMS"), [...manifest.files, { name: "manifest.json", sha256: digest(readFileSync(join(output, "manifest.json"))) }].map(item => `${item.sha256}  ${item.name}\n`).join(""));
  return manifest;
}

export function verifyArtifact(directory) {
  const manifest = JSON.parse(readFileSync(join(directory, "manifest.json"), "utf8"));
  assert.ok(typeof manifest.acceptance_only === "boolean" && typeof manifest.source_dirty === "boolean");
  validateProvenance(manifest, manifest.acceptance_only);
  assert.ok(manifest.acceptance_only || !manifest.source_dirty, "Distributable has dirty source");
  assert.ok(["windows", "android"].includes(manifest.platform));
  assert.ok(manifest.platform === "windows" ? manifest.target === "x86_64-pc-windows-msvc" : ["x86_64", "aarch64"].includes(manifest.target));
  assert.ok(Array.isArray(manifest.files) && manifest.files.length === 5, "Unexpected package file count");
  assert.deepEqual(manifest.files.map(file => file.name).sort(), [...legalFiles, packageName(manifest)].sort(), "Package is missing required files");
  if (manifest.platform === "android") assert.match(manifest.certificate_sha256, /^[a-f0-9]{64}$/);
  const names = [...manifest.files.map(item => item.name), "manifest.json", "SHA256SUMS"].sort();
  assert.equal(new Set(names).size, names.length, "Duplicate package path");
  assert.deepEqual(readdirSync(directory).sort(), names, "Unexpected package contents");
  for (const file of manifest.files) {
    assert.ok(file.name === basename(file.name) && !/[\\/\r\n]/.test(file.name), "Unsafe package path");
    const path = join(directory, file.name), stat = lstatSync(path);
    assert.ok(stat.isFile() && !stat.isSymbolicLink() && stat.size === file.bytes, "Package member changed");
    assert.equal(digest(readFileSync(path)), file.sha256, "Package member checksum differs");
  }
  const sums = [...manifest.files, { name: "manifest.json", sha256: digest(readFileSync(join(directory, "manifest.json"))) }].map(item => `${item.sha256}  ${item.name}\n`).join("");
  assert.equal(readFileSync(join(directory, "SHA256SUMS"), "utf8"), sums, "Checksum manifest differs");
  return manifest;
}

if (import.meta.main) {
  const { values } = parseArgs({ args: Bun.argv.slice(2), options: Object.fromEntries(["provenance", "receipt", "binary", "output", "platform", "target", "verify"].map(name => [name, { type: "string" }]).concat([["acceptance", { type: "boolean", default: false }]])), strict: true });
  if (values.verify) verifyArtifact(resolve(values.verify));
  else stageArtifact({ provenance: JSON.parse(readFileSync(values.provenance, "utf8")), receipt: JSON.parse(readFileSync(values.receipt, "utf8")), binary: resolve(values.binary), output: resolve(values.output), platform: values.platform, target: values.target, acceptance: values.acceptance });
}
