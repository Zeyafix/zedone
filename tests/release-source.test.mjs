import { test, expect } from "bun:test";
import { mkdtempSync, readFileSync, writeFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { spawnSync } from "node:child_process";
import { evaluateSource, verifySource, githubRequest, sourceContext } from "../scripts/release-source.mjs";

const repository = "fixture/zedone", repositoryId = 42;
const main = "a".repeat(40), head = "b".repeat(40), nightly = "c".repeat(40);
const makePR = (ref = "nightly") => ({ number: 17, state: "open", base: { ref: "main", sha: main, repo: { id: repositoryId } }, head: { ref, sha: head, repo: { id: repositoryId } } });
const makeEvent = pr => ({ repository: { id: repositoryId, full_name: repository }, pull_request: pr });
function fixture(pr, options = {}) {
  const posts = [], calls = [];
  let reads = 0;
  const request = async (path, operation = {}) => {
    calls.push(path);
    if (operation.method === "POST") { posts.push(structuredClone(operation.body)); return {}; }
    if (options.apiFailure) throw new Error("fixture private token must not be exposed");
    if (path.endsWith("/pulls/17")) return structuredClone(reads++ > 0 && options.finalPR ? options.finalPR : pr);
    if (path.endsWith("/git/ref/heads/main")) return { object: { sha: options.main ?? main } };
    if (path.endsWith(`/git/ref/heads/${encodeURIComponent(pr.head.ref)}`)) return { object: { sha: options.source ?? head } };
    if (path.endsWith("/git/ref/heads/nightly")) return { object: { sha: nightly } };
    if (path.endsWith(`/compare/${head}...${nightly}`)) return { merge_base_commit: { sha: options.releaseBase ?? head } };
    if (path.endsWith(`/compare/${nightly}...${head}`)) return { merge_base_commit: { sha: options.shared ?? main } };
    if (path.endsWith(`/compare/${main}...${main}`)) return { merge_base_commit: { sha: main } };
    if (path.endsWith(`/compare/${nightly}...${main}`)) return { merge_base_commit: { sha: main } };
    if (path.endsWith(`/compare/${main}...${head}`)) return { merge_base_commit: { sha: options.ancestor ?? main } };
    throw new Error("Unexpected API fixture call");
  };
  return { posts, calls, request };
}

test("same repository and real provenance are required for all allowed source kinds", async () => {
  for (const ref of ["nightly", "release/v1", "hotfix/recovery"]) {
    const pr = makePR(ref), api = fixture(pr);
    expect(await evaluateSource(pr, repository, repositoryId, api.request)).toMatchObject({ allowed: true });
  }
  for (const ref of ["feature/new", "fix/new", "docs/new", "main", "release/", "release/x;exit", "hotfix/"]) {
    const pr = makePR(ref), api = fixture(pr);
    expect((await evaluateSource(pr, repository, repositoryId, api.request)).allowed).toBe(false);
    expect(api.calls).toHaveLength(0);
  }
  for (const mutate of [pr => { pr.head.repo.id++; }, pr => { pr.head.repo = null; }, pr => { pr.base.repo.id++; }, pr => { pr.base.ref = "nightly"; }, pr => { pr.state = "closed"; }]) {
    const pr = makePR(); mutate(pr);
    expect((await evaluateSource(pr, repository, repositoryId, fixture(pr).request)).allowed).toBe(false);
  }
  for (const options of [{ source: main }, { main: nightly }, { ancestor: nightly }]) {
    const pr = makePR(); expect((await evaluateSource(pr, repository, repositoryId, fixture(pr, options).request)).allowed).toBe(false);
  }
  const release = makePR("release/v1");
  expect((await evaluateSource(release, repository, repositoryId, fixture(release, { releaseBase: main }).request)).allowed).toBe(false);
  const hotfix = makePR("hotfix/v1");
  expect((await evaluateSource(hotfix, repository, repositoryId, fixture(hotfix, { shared: nightly }).request)).allowed).toBe(false);
});

test("exact-head statuses are pending then terminal; stale events and API failures cannot pass", async () => {
  for (const [pr, options, allowed] of [[makePR(), {}, true], [makePR("feature/no"), {}, false], [makePR(), { apiFailure: true }, false], [makePR(), { finalPR: makePR("release/moved") }, false]]) {
    const api = fixture(pr, options), result = await verifySource(makeEvent(pr), repository, "123", api.request);
    expect(result.allowed).toBe(allowed);
    expect(api.posts.map(post => post.state)).toEqual(["pending", allowed ? "success" : "failure"]);
    for (const post of api.posts) {
      expect(post.context).toBe(sourceContext);
      expect(post.target_url).toBe(`https://github.com/${repository}/actions/runs/123`);
      expect(post.description).toStartWith("PR #17:");
      expect(post.description).not.toContain("private token");
    }
    expect(api.calls.filter(path => path.includes("/statuses/"))).toEqual([`/repos/${repository}/statuses/${head}`, `/repos/${repository}/statuses/${head}`]);
  }
  const pr = makePR(), api = fixture(pr);
  const stale = structuredClone(pr); stale.head.sha = nightly;
  expect((await verifySource(makeEvent(stale), repository, "123", api.request)).allowed).toBe(false);
  for (const event of [{}, makeEvent({ ...pr, number: -1 }), { ...makeEvent(pr), repository: { id: 42, full_name: "other/repository" } }]) {
    const noCalls = fixture(pr);
    await expect(verifySource(event, repository, "123", noCalls.request)).rejects.toThrow();
    expect(noCalls.calls).toHaveLength(0);
  }
  await expect(verifySource(makeEvent(pr), repository, "not-a-run", fixture(pr).request)).rejects.toThrow();
  const failedStatus = async (path, operation) => { if (operation?.method === "POST") throw new Error("status unavailable"); return api.request(path, operation); };
  await expect(verifySource(makeEvent(pr), repository, "123", failedStatus)).rejects.toThrow();
});

test("GitHub transport restricts the destination, rejects redirects/errors and bounds requests", async () => {
  const calls = [];
  const request = githubRequest("fixture-secret", async (url, options) => { calls.push({ url, options }); return Response.json({ fixture: true }); });
  expect(await request(`/repos/${repository}/pulls/17`)).toEqual({ fixture: true });
  await request(`/repos/${repository}/statuses/${head}`, { method: "POST", body: { state: "failure" } });
  expect(calls[0].url).toBe(`https://api.github.com/repos/${repository}/pulls/17`);
  expect(calls[0].options.redirect).toBe("error");
  expect(calls[0].options.signal).toBeInstanceOf(AbortSignal);
  expect(calls[0].options.headers.Authorization).toBe("Bearer fixture-secret");
  expect(JSON.parse(calls[1].options.body)).toEqual({ state: "failure" });
  await expect(request("https://untrusted.invalid")).rejects.toThrow();
  await expect(request("/repos/../untrusted")).rejects.toThrow();
  expect(() => githubRequest("")).toThrow();
  const denied = githubRequest("fixture-secret", async () => new Response("fixture-secret", { status: 403 }));
  await expect(denied(`/repos/${repository}/pulls/17`)).rejects.toThrow("GitHub request failed (403).");
});

test("GitHub compare ranges reach the authenticated transport", async () => {
  const calls = [];
  const request = githubRequest("fixture-secret", async (url, options) => {
    calls.push({ url, options }); return Response.json({ merge_base_commit: { sha: main } });
  });
  expect(await request(`/repos/${repository}/compare/${main}...${head}`)).toEqual({ merge_base_commit: { sha: main } });
  expect(calls).toHaveLength(1);
  expect(calls[0].url).toBe(`https://api.github.com/repos/${repository}/compare/${main}...${head}`);
  for (const path of ["/repos/../untrusted", "/repos/%2e%2e/untrusted", "/repos/fixture/%2f../untrusted", "/repos/fixture/./untrusted", "/repos/fixture/%2e/untrusted", "/repos/fixture/\\..\\untrusted", "/repos/%invalid"]) {
    await expect(request(path)).rejects.toThrow("Invalid GitHub API path.");
  }
  expect(calls).toHaveLength(1);
});

test("accepted source policy uses production HTTP transport end to end", async () => {
  for (const [ref, options, allowed] of [["nightly", {}, true], ["release/v1", {}, true], ["hotfix/recovery", {}, true],
    ["feature/no", {}, false], ["release/unaccepted", { releaseBase: main }, false], ["hotfix/unreleased", { shared: nightly }, false]]) {
    const pr = makePR(ref), api = fixture(pr, options);
    const request = githubRequest("fixture-secret", async (url, operation) => {
      const value = await api.request(new URL(url).pathname, { method: operation.method, ...(operation.body ? { body: JSON.parse(operation.body) } : {}) });
      return Response.json(value);
    });
    expect((await verifySource(makeEvent(pr), repository, "123", request)).allowed).toBe(allowed);
    expect(api.posts.map(post => post.state)).toEqual(["pending", allowed ? "success" : "failure"]);
    expect(api.posts.at(-1).description).not.toContain("fixture-secret");
  }
});

test("real Git graph rejects disguised release/hotfix branches and retains accepted history", async () => {
  const directory = mkdtempSync(join(tmpdir(), "zedone-source-"));
  const git = args => {
    const result = spawnSync("git", args, { cwd: directory, encoding: "utf8", env: { ...process.env, GIT_CONFIG_GLOBAL: process.platform === "win32" ? "NUL" : "/dev/null", GIT_CONFIG_NOSYSTEM: "1" } });
    expect(result.status).toBe(0); return result.stdout.trim();
  };
  const commit = label => { writeFileSync(join(directory, "fixture.txt"), label); git(["add", "."]); git(["commit", "-m", label]); return git(["rev-parse", "HEAD"]); };
  try {
    git(["init", "-b", "main"]); git(["config", "user.name", "CI fixture"]); git(["config", "user.email", "fixture@users.noreply.github.com"]);
    const stable = commit("stable");
    git(["switch", "-c", "nightly"]); const accepted = commit("accepted");
    const development = commit("development");
    git(["switch", "-c", "hotfix/good", stable]); const fixed = commit("hotfix");
    git(["switch", "-c", "release/disguised", development]); const unaccepted = commit("unaccepted");
    git(["switch", "main"]); git(["merge", "--no-ff", "hotfix/good", "-m", "stable hotfix"]);
    const updatedMain = git(["rev-parse", "HEAD"]);
    git(["switch", "-c", "hotfix/second"]); const second = commit("second hotfix");
    for (const [ref, candidate, allowed, currentMain = stable] of [["nightly", development, true], ["release/v1", accepted, true], ["release/disguised", unaccepted, false], ["hotfix/good", fixed, true], ["hotfix/disguised", unaccepted, false], ["hotfix/second", second, true, updatedMain], ["nightly", development, false, updatedMain], ["release/v1", accepted, false, updatedMain]]) {
      const pr = makePR(ref); pr.base.sha = currentMain; pr.head.sha = candidate;
      const request = async path => {
        if (path.endsWith("/git/ref/heads/main")) return { object: { sha: currentMain } };
        if (path.endsWith(`/git/ref/heads/${encodeURIComponent(ref)}`)) return { object: { sha: candidate } };
        if (path.endsWith("/git/ref/heads/nightly")) return { object: { sha: development } };
        const range = /\/compare\/([a-f0-9]{40})\.\.\.([a-f0-9]{40})$/.exec(path);
        if (!range) throw new Error("Unexpected graph API fixture");
        return { merge_base_commit: { sha: git(["merge-base", range[1], range[2]]) } };
      };
      expect((await evaluateSource(pr, repository, repositoryId, request)).allowed).toBe(allowed);
    }
  } finally {
    if (!directory.startsWith(join(tmpdir(), "zedone-source-"))) throw new Error("Unexpected fixture path.");
    rmSync(directory, { recursive: true, force: true });
  }
});

test("privileged workflow executes only trusted default code and routes run policy controls", () => {
  const root = resolve(import.meta.dir, "..");
  const workflow = Bun.YAML.parse(readFileSync(join(root, ".github/workflows/release-source.yml"), "utf8"));
  expect(workflow.on).toEqual({ pull_request_target: { branches: ["main"], types: ["opened", "synchronize", "reopened", "edited"] } });
  expect(workflow.permissions).toEqual({ contents: "read", "pull-requests": "read", statuses: "write" });
  expect(workflow.jobs.source["timeout-minutes"]).toBe(3);
  const steps = workflow.jobs.source.steps;
  expect(steps[0].with).toEqual({ ref: "${{ github.sha }}", "persist-credentials": false });
  expect(steps.at(-1).run).toBe("bun scripts/release-source.mjs");
  expect(steps.at(-1).env).toEqual({ GITHUB_TOKEN: "${{ github.token }}" });
  expect(JSON.stringify(workflow)).not.toContain("pull_request.head");
  expect(JSON.stringify(workflow)).not.toContain("actions/cache");
  expect(JSON.stringify(workflow)).not.toContain("workflow_dispatch");
  const route = Bun.YAML.parse(readFileSync(join(root, ".github/actions/route-checks/action.yml"), "utf8"));
  expect(route.runs.steps.at(-1).run).toContain("tests/release-source.test.mjs");
});
