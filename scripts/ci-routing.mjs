import { appendFileSync, readFileSync } from "node:fs";
import { spawnSync } from "node:child_process";

export function changedPaths(eventName, event, git = args => spawnSync("git", args, { encoding: "utf8", maxBuffer: 32 * 1024 * 1024 })) {
  if (eventName === "workflow_dispatch") return null;
  const base = eventName === "pull_request" ? event.pull_request?.base?.sha : event.before;
  const head = eventName === "pull_request" ? event.pull_request?.head?.sha : event.after;
  if (!["push", "pull_request"].includes(eventName) || !/^[a-f0-9]{40}$/.test(base ?? "") || !/^[a-f0-9]{40}$/.test(head ?? "")) {
    throw new Error("Expected a supported event with exact base and head commits.");
  }
  if (/^0+$/.test(base)) return null;
  const range = eventName === "pull_request" ? [`${base}...${head}`] : [base, head];
  const result = git(["diff", "--name-only", "--no-renames", "-z", ...range, "--"]);
  if (result.error || result.status !== 0) return null;
  return result.stdout.split("\0").filter(Boolean);
}

export function requiresChecks(workflow, paths) {
  if (!["host", "android", "windows-environment"].includes(workflow)) throw new Error("Unknown CI workflow.");
  if (paths === null) return true;
  if (workflow === "windows-environment") {
    return paths.some(path => path.startsWith(".github/") || [
      "scripts/environment-versions.json", "scripts/check-windows-environment.ps1",
      "scripts/ci-routing.mjs", "tests/ci-routing.test.mjs",
    ].includes(path));
  }
  return paths.some(path => !(/^(docs\/|\.agents\/)/.test(path) && path.endsWith(".md")) && !/^[^/]+\.md$/.test(path));
}

if (import.meta.main) {
  const workflow = process.argv[2];
  const event = JSON.parse(readFileSync(process.env.GITHUB_EVENT_PATH, "utf8"));
  const required = requiresChecks(workflow, changedPaths(process.env.GITHUB_EVENT_NAME, event));
  appendFileSync(process.env.GITHUB_OUTPUT, `required=${required}\n`);
  console.log(`${workflow}: checks ${required ? "required" : "not affected"}`);
}
