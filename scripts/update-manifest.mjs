import assert from "node:assert/strict";
import { createPrivateKey, createPublicKey, sign as cryptoSign, verify as cryptoVerify } from "node:crypto";
import { existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { parseArgs } from "node:util";
import { digest } from "./package-notices.mjs";
import { verifyArtifact } from "./delivery-artifact.mjs";
import { androidPackage } from "./android-package.mjs";

const ED25519_SPKI_PREFIX = Buffer.from("302a300506032b6570032100", "hex");

function normalizeHex(value, bytes, label) {
  const text = String(value || "").trim().toLowerCase();
  assert.match(text, new RegExp(`^[0-9a-f]{${bytes * 2}}$`), `Invalid ${label}`);
  return text;
}

export function publicKeyFromHex(publicKeyHex) {
  const raw = Buffer.from(normalizeHex(publicKeyHex, 32, "Ed25519 public key"), "hex");
  return createPublicKey({ key: Buffer.concat([ED25519_SPKI_PREFIX, raw]), format: "der", type: "spki" });
}

export function privateKeyFromInput(value) {
  const trimmed = String(value || "").trim();
  assert.ok(trimmed.length > 0, "Missing Ed25519 signing private key");
  const key = trimmed.startsWith("-----BEGIN ")
    ? createPrivateKey(trimmed)
    : createPrivateKey({ key: Buffer.from(trimmed, "base64"), format: "der", type: "pkcs8" });
  assert.equal(key.asymmetricKeyType, "ed25519", "Update signing key must be Ed25519");
  return key;
}

export function publicKeyHexFromPrivateKey(privateKey) {
  const spki = createPublicKey(privateKey).export({ format: "der", type: "spki" });
  assert.equal(spki.length, ED25519_SPKI_PREFIX.length + 32);
  assert.ok(spki.subarray(0, ED25519_SPKI_PREFIX.length).equals(ED25519_SPKI_PREFIX));
  return spki.subarray(ED25519_SPKI_PREFIX.length).toString("hex");
}

function canonicalTag(channel, version) {
  if (channel === "stable") {
    assert.ok(version.endsWith(".0"), "Stable package build component must be zero");
    return `v${version.slice(0, -2)}`;
  }
  return `nightly-v${version}`;
}

function targetKey(platform, target) {
  if (platform === "windows" && target === "x86_64-pc-windows-msvc") return "windows_x64";
  if (platform === "android" && target === "aarch64") return "android_aarch64";
  if (platform === "android" && target === "x86_64") return "android_x86_64";
  throw new Error(`Unsupported platform target: ${platform}/${target}`);
}

export function buildUpdateManifest(artifactManifests) {
  assert.ok(Array.isArray(artifactManifests) && artifactManifests.length === 3, "Expected three platform manifests");
  const first = artifactManifests[0];
  assert.equal(first.schema, 1);
  assert.equal(first.repository, "Zeyafix/zedone");
  androidPackage(first.channel, first.version);
  const tag = canonicalTag(first.channel, first.version);
  if (first.channel === "stable") assert.equal(first.tag, tag);

  const packages = {};
  for (const item of artifactManifests) {
    assert.equal(item.schema, 1);
    assert.equal(item.repository, first.repository);
    assert.equal(item.channel, first.channel, "Cross-channel artifact mix rejected");
    assert.equal(item.version, first.version, "Cross-version artifact mix rejected");
    assert.equal(item.source, first.source, "Mismatched source commit rejected");
    assert.equal(item.tree, first.tree, "Mismatched source tree rejected");
    assert.equal(item.acceptance_only, false, "Acceptance-only artifact cannot be signed for release updates");
    assert.equal(item.source_dirty, false, "Dirty source artifact cannot be signed for release updates");

    const key = targetKey(item.platform, item.target);
    assert.ok(!Object.hasOwn(packages, key), `Duplicate target ${key}`);
    const binaryName = `ZeDone-${item.channel}-${item.version}-${item.platform}-${item.platform === "windows" ? "x64.exe" : `${item.target}.apk`}`;
    const binaryEntry = item.files.find(file => file.name === binaryName);
    assert.ok(binaryEntry, `Missing package binary ${binaryName}`);
    packages[key] = {
      file: binaryEntry.name,
      bytes: binaryEntry.bytes,
      sha256: normalizeHex(binaryEntry.sha256, 32, `${key} sha256`),
      ...(item.platform === "android"
        ? { certificate_sha256: normalizeHex(item.certificate_sha256, 32, `${key} certificate_sha256`) }
        : {}),
    };
  }
  assert.deepEqual(Object.keys(packages).sort(), ["android_aarch64", "android_x86_64", "windows_x64"]);
  const orderedPackages = {
    android_aarch64: packages.android_aarch64,
    android_x86_64: packages.android_x86_64,
    windows_x64: packages.windows_x64,
  };
  return {
    schema: 1,
    repository: first.repository,
    channel: first.channel,
    version: first.version,
    tag,
    source: first.source,
    tree: first.tree,
    packages: orderedPackages,
  };
}

export function signUpdateManifest({ manifest, privateKeyValue, expectedPublicKeyHex }) {
  const privateKey = privateKeyFromInput(privateKeyValue);
  const derivedPublic = publicKeyHexFromPrivateKey(privateKey);
  const expectedPublic = normalizeHex(expectedPublicKeyHex, 32, "expected Ed25519 public key");
  assert.equal(derivedPublic, expectedPublic, "Signing private key does not match expected channel public key");
  const manifestText = JSON.stringify(manifest, null, 2) + "\n";
  const manifestBytes = Buffer.from(manifestText, "utf8");
  const signatureHex = cryptoSign(null, manifestBytes, privateKey).toString("hex") + "\n";
  verifyUpdateManifest({ manifestBytes, signatureText: signatureHex, publicKeyHex: expectedPublic });
  return { manifestText, signatureHex };
}

export function verifyUpdateManifest({ manifestBytes, signatureText, publicKeyHex }) {
  const pub = publicKeyFromHex(publicKeyHex);
  const sigHex = normalizeHex(signatureText, 64, "Ed25519 signature");
  const valid = cryptoVerify(null, manifestBytes, pub, Buffer.from(sigHex, "hex"));
  assert.ok(valid, "Update manifest Ed25519 signature verification failed");
  const parsed = JSON.parse(manifestBytes.toString("utf8"));
  assert.equal(parsed.schema, 1);
  assert.equal(parsed.repository, "Zeyafix/zedone");
  androidPackage(parsed.channel, parsed.version);
  assert.equal(parsed.tag, canonicalTag(parsed.channel, parsed.version));
  normalizeHex(parsed.source, 20, "source sha");
  normalizeHex(parsed.tree, 20, "tree sha");
  assert.deepEqual(Object.keys(parsed.packages || {}).sort(), ["android_aarch64", "android_x86_64", "windows_x64"]);
  for (const [key, pkg] of Object.entries(parsed.packages)) {
    assert.ok(typeof pkg.file === "string" && pkg.file.length > 0 && !/[\\/\r\n]/.test(pkg.file));
    assert.ok(Number.isSafeInteger(pkg.bytes) && pkg.bytes > 0);
    normalizeHex(pkg.sha256, 32, `${key} sha256`);
    if (key.startsWith("android_")) {
      normalizeHex(pkg.certificate_sha256, 32, `${key} certificate_sha256`);
    } else {
      assert.equal(pkg.certificate_sha256, undefined);
    }
  }
  return parsed;
}

export function stageSignedUpdateManifest({ artifactDirs, output, privateKeyValue, expectedPublicKeyHex }) {
  const manifests = artifactDirs.map(dir => verifyArtifact(resolve(dir)));
  const manifest = buildUpdateManifest(manifests);
  const { manifestText, signatureHex } = signUpdateManifest({
    manifest,
    privateKeyValue,
    expectedPublicKeyHex,
  });
  const outDir = resolve(output);
  assert.ok(!existsSync(outDir), "Output directory already exists");
  mkdirSync(outDir, { recursive: true });
  const manifestPath = join(outDir, "update-manifest.json");
  const sigPath = join(outDir, "update-manifest.sig");
  writeFileSync(manifestPath, manifestText, "utf8");
  writeFileSync(sigPath, signatureHex, "utf8");
  const sums = [
    ...Object.values(manifest.packages).map(pkg => `${pkg.sha256}  ${pkg.file}\n`),
    `${digest(readFileSync(manifestPath))}  update-manifest.json\n`,
    `${digest(readFileSync(sigPath))}  update-manifest.sig\n`,
  ].join("");
  writeFileSync(join(outDir, "SHA256SUMS.txt"), sums, "utf8");
  return manifest;
}

export function verifySignedUpdateDirectory(directory, publicKeyHex) {
  const dir = resolve(directory);
  const manifestBytes = readFileSync(join(dir, "update-manifest.json"));
  const signatureText = readFileSync(join(dir, "update-manifest.sig"), "utf8");
  const manifest = verifyUpdateManifest({ manifestBytes, signatureText, publicKeyHex });
  const expectedSums = [
    ...Object.values(manifest.packages).map(pkg => `${pkg.sha256}  ${pkg.file}\n`),
    `${digest(manifestBytes)}  update-manifest.json\n`,
    `${digest(Buffer.from(signatureText, "utf8"))}  update-manifest.sig\n`,
  ].join("");
  assert.equal(readFileSync(join(dir, "SHA256SUMS.txt"), "utf8"), expectedSums, "SHA256SUMS.txt mismatch");
  return manifest;
}

if (import.meta.main) {
  const { values } = parseArgs({
    args: Bun.argv.slice(2),
    options: {
      sign: { type: "boolean", default: false },
      verify: { type: "string" },
      windows: { type: "string" },
      "android-aarch64": { type: "string" },
      "android-x86_64": { type: "string" },
      output: { type: "string" },
      "public-key": { type: "string" },
    },
    strict: true,
  });
  if (values.verify) {
    const pub = values["public-key"] || process.env.UPDATE_PUBLIC_KEY;
    verifySignedUpdateDirectory(values.verify, pub);
  } else {
    assert.ok(values.sign, "Specify --sign or --verify DIRECTORY");
    for (const key of ["windows", "android-aarch64", "android-x86_64", "output"]) {
      assert.ok(values[key], `--${key} is required`);
    }
    stageSignedUpdateManifest({
      artifactDirs: [values.windows, values["android-aarch64"], values["android-x86_64"]],
      output: values.output,
      privateKeyValue: process.env.UPDATE_SIGNING_KEY,
      expectedPublicKeyHex: values["public-key"] || process.env.UPDATE_PUBLIC_KEY,
    });
  }
}
