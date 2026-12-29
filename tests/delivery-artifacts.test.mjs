import { test, expect } from "bun:test";
import { generateKeyPairSync } from "node:crypto";
import { mkdtempSync, readFileSync, writeFileSync, rmSync, mkdirSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { deliverySource, deliveryGates } from "../scripts/delivery-source.mjs";
import { stageArtifact, verifyArtifact } from "../scripts/delivery-artifact.mjs";
import {
  publicKeyHexFromPrivateKey,
  stageSignedUpdateManifest,
  verifySignedUpdateDirectory,
} from "../scripts/update-manifest.mjs";
import { digest } from "../scripts/package-notices.mjs";
import { githubRequest } from "../scripts/release-source.mjs";

const repository = "Zeyafix/zedone", head = "a".repeat(40), main = "b".repeat(40), tree = "d".repeat(40);
const input = { repository, channel: "nightly", version: "0.1.0.9", expected: head, head, event: "workflow_dispatch", ref: "refs/heads/nightly" };
function api(changes = {}) {
  const checks = Object.keys(deliveryGates).map((name, index) => ({ id: index + 1, name, head_sha: head, app: { slug: "github-actions" }, status: "completed", conclusion: "success", details_url: `https://github.com/${repository}/actions/runs/${index + 1}/job/10` }));
  return async path => {
    if (path.endsWith("/git/ref/heads/nightly")) return { object: { sha: changes.branch || head } };
    if (path.endsWith("/git/ref/heads/main")) return { object: { sha: main } };
    if (path.includes("/git/ref/tags/")) return { object: { type: "tag", sha: "c".repeat(40) } };
    if (path.includes("/git/tags/")) return { object: { type: "commit", sha: changes.tag || head } };
    if (path.includes("/compare/")) return { merge_base_commit: { sha: changes.ancestor || head } };
    if (path.includes("/git/commits/")) return { tree: { sha: tree } };
    if (path.includes("/check-runs?")) return { total_count: 4, check_runs: checks.map(check => ({ ...check, ...(check.id === 1 ? changes.check : {}) })) };
    const id = Number(path.split("/").at(-1));
    return { id, head_sha: head, path: Object.values(deliveryGates)[id - 1], repository: { full_name: repository }, status: "completed", conclusion: "success", run_attempt: 1, ...changes.run };
  };
}

test("nightly and annotated stable tags retain exact source and all completed platform evidence", async () => {
  const nightly = await deliverySource(input, api());
  expect(nightly.source).toBe(head);
  expect(nightly.checks).toHaveLength(4);
  const stable = await deliverySource({ ...input, channel: "stable", version: "0.1.0.0", ref: "refs/tags/v0.1.0" }, api());
  expect(stable.tag).toBe("v0.1.0");
});

test("untrusted refs, moved sources, mismatched versions and incomplete CI fail closed", async () => {
  for (const change of [{ repository: "fork/zedone" }, { event: "pull_request" }, { expected: main }, { ref: "refs/heads/feature" }, { version: "0.1.0.1000" }, { channel: "stable", ref: "refs/heads/main", version: "0.1.0.0" }, { channel: "stable", ref: "refs/tags/v0.1.0", version: "0.1.0.1" }]) await expect(deliverySource({ ...input, ...change }, api())).rejects.toThrow();
  for (const changes of [{ branch: main }, { check: { conclusion: "failure" } }, { check: { status: "in_progress" } }, { check: { app: { slug: "other-app" } } }, { check: { details_url: "https://untrusted.invalid/1" } }, { run: { path: ".github/workflows/other.yml" } }, { run: { head_sha: main } }, { run: { conclusion: "cancelled" } }, { run: { status: "in_progress" } }]) await expect(deliverySource(input, api(changes))).rejects.toThrow();
  for (const changes of [{ tag: main }, { ancestor: main }]) await expect(deliverySource({ ...input, channel: "stable", version: "0.1.0.0", ref: "refs/tags/v0.1.0" }, api(changes))).rejects.toThrow();
  await expect(deliverySource(input, async () => { throw new Error("API unavailable"); })).rejects.toThrow();
});

test("newer pending checks and pagination cannot borrow an older success", async () => {
  const request = api();
  await expect(deliverySource(input, async path => {
    const result = await request(path);
    if (result.check_runs) { result.check_runs.push({ ...result.check_runs[0], id: 99, status: "queued", conclusion: null }); result.total_count++; }
    return result;
  })).rejects.toThrow();
  await expect(deliverySource(input, async path => path.includes("/check-runs?") ? { total_count: 101, check_runs: [] } : request(path))).rejects.toThrow();
});

test("source proof uses the production HTTP transport and rechecks moved refs", async () => {
  const fixture = api();
  const request = githubRequest("synthetic-token", async (url, options) => {
    expect(options.method).toBe("GET");
    const parsed = new URL(url);
    return Response.json(await fixture(parsed.pathname + parsed.search));
  });
  expect((await deliverySource(input, request)).tree).toBe(tree);
  let reads = 0;
  await expect(deliverySource(input, async path => {
    if (path.endsWith("/git/ref/heads/nightly") && ++reads === 2) return { object: { sha: main } };
    return fixture(path);
  })).rejects.toThrow("Nightly changed");
  let tagReads = 0;
  await expect(deliverySource({ ...input, channel: "stable", version: "0.1.0.0", ref: "refs/tags/v0.1.0" }, async path => {
    if (path.includes("/git/ref/tags/") && ++tagReads === 2) return { object: { type: "commit", sha: main } };
    return fixture(path);
  })).rejects.toThrow("Version tag changed");
});

test("staged packages have exact contents and reject dirty, changed and cross-channel receipts", async () => {
  const directory = mkdtempSync(join(tmpdir(), "zedone-delivery-"));
  try {
    const provenance = await deliverySource(input, api());
    for (const [platform, target] of [["windows", "x86_64-pc-windows-msvc"], ["android", "aarch64"], ["android", "x86_64"]]) {
      const filename = `ZeDone-nightly-0.1.0.9-${platform}-${platform === "windows" ? "x64.exe" : `${target}.apk`}`;
      const binary = join(directory, filename); writeFileSync(binary, "synthetic package fixture");
      const receipt = { source: head, source_tree: tree, channel: "nightly", version: input.version, target, dirty: false, source_status: "", installer_sha256: digest(readFileSync(binary)), sha256: digest(readFileSync(binary)), certificate_sha256: "c".repeat(64) };
      const options = { provenance, receipt, binary, platform, target, output: join(directory, platform + target) };
      for (const change of [{ source: main }, { channel: "stable" }, { target: "wrong" }, { dirty: true, source_status: " M source.rs" }, { installer_sha256: "bad", sha256: "bad" }]) expect(() => stageArtifact({ ...options, receipt: { ...receipt, ...change } })).toThrow();
      stageArtifact(options);
      expect(verifyArtifact(options.output).acceptance_only).toBe(false);
      writeFileSync(join(options.output, "private-key.jks"), "fixture");
      expect(() => verifyArtifact(options.output)).toThrow();
      rmSync(join(options.output, "private-key.jks"));
      writeFileSync(join(options.output, filename), "changed");
      expect(() => verifyArtifact(options.output)).toThrow();
    }
  } finally { rmSync(directory, { recursive: true }); }
});

test("packaging workflow never publishes or passes signing secrets to source checks", () => {
  const workflow = Bun.YAML.parse(readFileSync(resolve(import.meta.dir, "../.github/workflows/package-artifacts.yml"), "utf8"));
  expect(Object.keys(workflow.on)).toEqual(["workflow_dispatch"]);
  expect(workflow.permissions).toEqual({ contents: "read", actions: "read", checks: "read" });
  expect(JSON.stringify(workflow.jobs.source)).not.toContain("secrets.");
  expect(workflow.jobs.android.needs).toBe("source");
  expect(workflow.jobs.windows.needs).toBe("source");
  expect(workflow.jobs.android.strategy.matrix.target).toEqual(["x86_64", "aarch64"]);
  for (const name of ["android", "windows"]) {
    const steps = workflow.jobs[name].steps;
    const upload = steps.find(step => step.uses?.startsWith("actions/upload-artifact@"));
    expect(upload.with["if-no-files-found"]).toBe("error");
    expect(upload.with.path.startsWith(".reports/delivery/")).toBe(true);
    expect(steps.some(step => step.run?.includes("delivery-artifact.mjs --verify"))).toBe(true);
  }
  expect(workflow.jobs.manifest.needs).toEqual(["source", "windows", "android"]);
  expect(
    workflow.jobs.manifest.steps.some(step => step.run?.includes("update-manifest.mjs --verify")),
  ).toBe(true);
  expect(JSON.stringify(workflow)).not.toContain("contents:write");
  expect(JSON.stringify(workflow)).not.toContain("gh release");
});

test("signed update manifests verify with pinned Ed25519 keys and reject tampering or wrong keys", async () => {
  const directory = mkdtempSync(join(tmpdir(), "zedone-update-manifest-"));
  try {
    const provenance = await deliverySource(input, api());
    const stagedDirs = [];
    for (const [platform, target] of [
      ["windows", "x86_64-pc-windows-msvc"],
      ["android", "aarch64"],
      ["android", "x86_64"],
    ]) {
      const filename = `ZeDone-nightly-0.1.0.9-${platform}-${platform === "windows" ? "x64.exe" : `${target}.apk`}`;
      const binary = join(directory, filename);
      writeFileSync(binary, `synthetic-${platform}-${target}`);
      const receipt = {
        source: head,
        source_tree: tree,
        channel: "nightly",
        version: input.version,
        target,
        dirty: false,
        source_status: "",
        installer_sha256: digest(readFileSync(binary)),
        sha256: digest(readFileSync(binary)),
        certificate_sha256: "c".repeat(64),
      };
      const out = join(directory, `${platform}-${target}`);
      stageArtifact({ provenance, receipt, binary, platform, target, output: out });
      stagedDirs.push(out);
    }

    const { privateKey } = generateKeyPairSync("ed25519");
    const pkcs8Base64 = privateKey.export({ format: "der", type: "pkcs8" }).toString("base64");
    const pubHex = publicKeyHexFromPrivateKey(privateKey);
    const otherKey = generateKeyPairSync("ed25519").privateKey;
    const otherPubHex = publicKeyHexFromPrivateKey(otherKey);

    expect(() =>
      stageSignedUpdateManifest({
        artifactDirs: stagedDirs,
        output: join(directory, "bad-key"),
        privateKeyValue: pkcs8Base64,
        expectedPublicKeyHex: otherPubHex,
      }),
    ).toThrow("does not match expected channel public key");

    const signedDir = join(directory, "signed");
    const manifest = stageSignedUpdateManifest({
      artifactDirs: stagedDirs,
      output: signedDir,
      privateKeyValue: pkcs8Base64,
      expectedPublicKeyHex: pubHex,
    });
    expect(manifest.channel).toBe("nightly");
    expect(manifest.tag).toBe("nightly-v0.1.0.9");
    expect(Object.keys(manifest.packages).sort()).toEqual([
      "android_aarch64",
      "android_x86_64",
      "windows_x64",
    ]);

    expect(verifySignedUpdateDirectory(signedDir, pubHex).version).toBe("0.1.0.9");
    expect(() => verifySignedUpdateDirectory(signedDir, otherPubHex)).toThrow(
      "signature verification failed",
    );

    const manifestPath = join(signedDir, "update-manifest.json");
    const original = readFileSync(manifestPath, "utf8");
    writeFileSync(manifestPath, original.replace("0.1.0.9", "0.1.0.8"));
    expect(() => verifySignedUpdateDirectory(signedDir, pubHex)).toThrow(
      "signature verification failed",
    );
    writeFileSync(manifestPath, original);
    writeFileSync(join(signedDir, "SHA256SUMS.txt"), "tampered\n");
    expect(() => verifySignedUpdateDirectory(signedDir, pubHex)).toThrow("SHA256SUMS.txt mismatch");
  } finally {
    rmSync(directory, { recursive: true, force: true });
  }
});
