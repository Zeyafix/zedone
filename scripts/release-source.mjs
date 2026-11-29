import { readFileSync } from "node:fs";

export const sourceContext = "release-source";
const shaPattern = /^[a-f0-9]{40}$/;
const repositoryPattern = /^[A-Za-z0-9_.-]+\/[A-Za-z0-9_.-]+$/;
const reject = message => ({ allowed: false, message });

function identity(pr) {
  return JSON.stringify([pr.number, pr.state, pr.head?.ref, pr.head?.sha, pr.head?.repo?.id, pr.base?.ref, pr.base?.sha, pr.base?.repo?.id]);
}

export async function evaluateSource(pr, repository, repositoryId, request) {
  if (pr.state !== "open" || pr.base?.ref !== "main" || pr.base?.repo?.id !== repositoryId || pr.head?.repo?.id !== repositoryId) {
    return reject("source must belong to the base repository");
  }
  const ref = pr.head.ref, head = pr.head.sha;
  const kind = ref === "nightly" ? "nightly" : /^(release|hotfix)\/[A-Za-z0-9][A-Za-z0-9._/-]*$/.exec(ref)?.[1];
  if (!kind || !shaPattern.test(head)) return reject("use nightly, release/* or hotfix/*");
  const prefix = `/repos/${repository}`;
  const main = (await request(`${prefix}/git/ref/heads/main`)).object?.sha;
  const source = (await request(`${prefix}/git/ref/heads/${encodeURIComponent(ref)}`)).object?.sha;
  if (!shaPattern.test(main ?? "") || source !== head || pr.base.sha !== main || head === main) return reject("source or base changed; refresh the PR");
  const ancestry = await request(`${prefix}/compare/${main}...${head}`);
  if (ancestry.merge_base_commit?.sha !== main) return reject("source must retain current main history");
  if (kind !== "nightly") {
    const nightly = (await request(`${prefix}/git/ref/heads/nightly`)).object?.sha;
    if (!shaPattern.test(nightly ?? "")) return reject("nightly is unavailable");
    if (kind === "release") {
      const accepted = await request(`${prefix}/compare/${head}...${nightly}`);
      if (accepted.merge_base_commit?.sha !== head) return reject("release must be contained in nightly");
    } else {
      const shared = (await request(`${prefix}/compare/${nightly}...${head}`)).merge_base_commit?.sha;
      if (!shaPattern.test(shared ?? "")) return reject("hotfix history is unavailable");
      const stable = await request(`${prefix}/compare/${shared}...${main}`);
      if (stable.merge_base_commit?.sha !== shared) return reject("hotfix contains unreleased nightly history");
    }
  }
  return { allowed: true, message: `accepted ${kind} source` };
}

export async function verifySource(event, repository, runId, request) {
  const pr = event.pull_request, repositoryId = event.repository?.id;
  if (!repositoryPattern.test(repository ?? "") || event.repository?.full_name?.toLowerCase() !== repository.toLowerCase()
    || !Number.isSafeInteger(repositoryId) || repositoryId <= 0 || !Number.isSafeInteger(pr?.number) || pr.number <= 0
    || !shaPattern.test(pr.head?.sha ?? "") || pr.base?.ref !== "main" || !/^\d+$/.test(runId ?? "")) {
    throw new Error("Invalid release-source event.");
  }
  const prefix = `/repos/${repository}`;
  const status = (state, message) => request(`${prefix}/statuses/${pr.head.sha}`, {
    method: "POST", body: { state, context: sourceContext, description: `PR #${pr.number}: ${message}`,
      target_url: `https://github.com/${repository}/actions/runs/${runId}` },
  });
  let result;
  try {
    await status("pending", "verifying source provenance");
    const current = await request(`${prefix}/pulls/${pr.number}`);
    if (identity(current) !== identity(pr)) throw new Error("PR metadata changed.");
    result = await evaluateSource(current, repository, repositoryId, request);
    const final = await request(`${prefix}/pulls/${pr.number}`);
    if (identity(final) !== identity(current)) throw new Error("PR metadata changed.");
  } catch {
    result = reject("verification failed; refresh the PR");
  }
  await status(result.allowed ? "success" : "failure", result.message);
  return result;
}

export function githubRequest(token, fetcher = fetch) {
  if (!token) throw new Error("Missing status token.");
  return async (path, options = {}) => {
    let decoded;
    try { decoded = decodeURIComponent(path.split(/[?#]/, 1)[0]); }
    catch { throw new Error("Invalid GitHub API path."); }
    if (!path.startsWith("/repos/") || decoded.includes("\\") || /(?:^|\/)\.{1,2}(?:\/|$)/.test(decoded)) {
      throw new Error("Invalid GitHub API path.");
    }
    const response = await fetcher(`https://api.github.com${path}`, {
      method: options.method ?? "GET", redirect: "error", signal: AbortSignal.timeout(15000),
      headers: { Authorization: `Bearer ${token}`, Accept: "application/vnd.github+json", "X-GitHub-Api-Version": "2026-03-10", "Content-Type": "application/json", "User-Agent": "ZeDone-CI" },
      ...(options.body ? { body: JSON.stringify(options.body) } : {}),
    });
    if (!response.ok) throw new Error(`GitHub request failed (${response.status}).`);
    return response.json();
  };
}

if (import.meta.main) {
  try {
    const result = await verifySource(JSON.parse(readFileSync(process.env.GITHUB_EVENT_PATH, "utf8")),
      process.env.GITHUB_REPOSITORY, process.env.GITHUB_RUN_ID, githubRequest(process.env.GITHUB_TOKEN));
    console.log(result.message);
    if (!result.allowed) process.exitCode = 1;
  } catch {
    console.error("Release source verification could not complete.");
    process.exitCode = 1;
  }
}
