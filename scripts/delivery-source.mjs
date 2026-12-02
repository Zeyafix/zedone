import assert from "node:assert/strict";
import { writeFileSync } from "node:fs";
import { githubRequest } from "./release-source.mjs";
import { androidPackage } from "./android-package.mjs";

export const deliveryGates = {
  "check (ubuntu-24.04)": ".github/workflows/prototype-foundation.yml",
  "check (windows-2025)": ".github/workflows/prototype-foundation.yml",
  android: ".github/workflows/android-environment.yml",
  "environment (windows-2025)": ".github/workflows/windows-environment.yml",
};
const sha = /^[a-f0-9]{40}$/;

export async function deliverySource({ repository, channel, version, expected, event, ref, head }, request) {
  assert.equal(repository, "Zeyafix/zedone", "Unexpected source repository");
  assert.equal(event, "workflow_dispatch", "Artifact builds require explicit dispatch");
  assert.ok(sha.test(expected) && head === expected, "Source SHA changed");
  androidPackage(channel, version);
  const prefix = `/repos/${repository}`;
  let tag = null;
  let tagObject = null;
  if (channel === "nightly") {
    assert.equal(ref, "refs/heads/nightly", "Nightly requires the nightly branch");
    assert.equal((await request(`${prefix}/git/ref/heads/nightly`)).object?.sha, expected, "Nightly advanced; dispatch the chosen current SHA again");
  } else {
    assert.ok(version.endsWith(".0"), "Stable package build component must be zero");
    tag = `v${version.slice(0, -2)}`;
    assert.equal(ref, `refs/tags/${tag}`, "Stable requires its exact version tag");
    let object = (await request(`${prefix}/git/ref/tags/${tag}`)).object;
    tagObject = object;
    for (let depth = 0; object?.type === "tag" && depth < 4; depth++) object = (await request(`${prefix}/git/tags/${object.sha}`)).object;
    assert.ok(object?.type === "commit" && object.sha === expected, "Version tag does not identify the candidate");
    const main = (await request(`${prefix}/git/ref/heads/main`)).object?.sha;
    assert.ok(sha.test(main ?? ""), "Main is unavailable");
    assert.equal((await request(`${prefix}/compare/${expected}...${main}`)).merge_base_commit?.sha, expected, "Stable source is not accepted in main");
  }
  const checks = [];
  for (let page = 1; ; page++) {
    assert.ok(page <= 20, "Unexpected check pagination");
    const result = await request(`${prefix}/commits/${expected}/check-runs?filter=latest&per_page=100&page=${page}`);
    assert.ok(Array.isArray(result.check_runs) && Number.isSafeInteger(result.total_count) && result.total_count >= 0, "Missing check results");
    checks.push(...result.check_runs);
    if (checks.length >= result.total_count) break;
    assert.equal(result.check_runs.length, 100, "Incomplete check pagination");
  }
  const evidence = [];
  for (const [name, path] of Object.entries(deliveryGates)) {
    const check = checks.filter(check => check.name === name).sort((a, b) => b.id - a.id)[0];
    assert.ok(check && check.head_sha === expected && check.app?.slug === "github-actions" && check.status === "completed" && check.conclusion === "success", `Required gate is not successful: ${name}`);
    const match = new RegExp(`^https://github\\.com/${repository}/actions/runs/(\\d+)/job/\\d+$`).exec(check.details_url || "");
    assert.ok(match, "Check has no canonical workflow run");
    const run = await request(`${prefix}/actions/runs/${match[1]}`);
    assert.ok(run.head_sha === expected && run.path === path && run.status === "completed" && run.conclusion === "success" && run.repository?.full_name === repository, `Unaccepted workflow: ${name}`);
    evidence.push({ name, check: check.id, run: run.id, attempt: run.run_attempt, path });
  }
  const tree = (await request(`${prefix}/git/commits/${expected}`)).tree?.sha;
  assert.ok(sha.test(tree ?? ""), "Source tree is unavailable");
  if (tag) assert.deepEqual((await request(`${prefix}/git/ref/tags/${tag}`)).object, tagObject, "Version tag changed during verification");
  else assert.equal((await request(`${prefix}/git/ref/heads/nightly`)).object?.sha, expected, "Nightly changed during verification");
  return { schema: 1, repository, channel, version, source: expected, tree, tag, checks: evidence };
}

if (import.meta.main) {
  try {
    const env = process.env;
    const result = await deliverySource({ repository: env.GITHUB_REPOSITORY, channel: env.PACKAGE_CHANNEL, version: env.PACKAGE_VERSION, expected: env.SOURCE_SHA, event: env.GITHUB_EVENT_NAME, ref: env.GITHUB_REF, head: env.GITHUB_SHA }, githubRequest(env.GITHUB_TOKEN));
    writeFileSync(env.DELIVERY_PROVENANCE || "docs/reports/delivery-provenance.json", JSON.stringify(result, null, 2) + "\n");
    console.log(`Accepted ${result.channel} source ${result.source}.`);
  } catch (error) {
    console.error(`Artifact source rejected: ${error.message}`);
    process.exitCode = 1;
  }
}
