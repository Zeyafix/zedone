import { test, expect } from "bun:test";
import { mkdtempSync, mkdirSync, readFileSync, writeFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { spawnSync } from "node:child_process";
import { runInNewContext } from "node:vm";
import { changedPaths, requiresChecks } from "../scripts/ci-routing.mjs";

const root = resolve(import.meta.dir, "..");
const workflows = ["host", "android", "windows-environment"];
const sha = "a".repeat(40), next = "b".repeat(40);
const bash = process.platform === "win32" ? join(process.env.ProgramFiles || "C:/Program Files", "Git/bin/bash.exe") : "bash";
const load = async path => Bun.YAML.parse(await Bun.file(join(root, path)).text());

test("documentation completes gates; source and CI changes select complete matrices", () => {
  for (const kind of workflows) {
    expect(requiresChecks(kind, ["README.md", "AGENTS.md", ".agents/skills/example/SKILL.md"])).toBe(false);
    expect(requiresChecks(kind, null)).toBe(true);
    for (const path of [".github/workflows/prototype-foundation.yml", ".github/actions/route-checks/action.yml", "scripts/ci-routing.mjs", "tests/ci-routing.test.mjs", "scripts/environment-versions.json"]) {
      expect(requiresChecks(kind, [path])).toBe(true);
    }
  }
  for (const kind of ["host", "android"]) {
    for (const path of ["crates/core/src/lib.rs", "crates/ui/src/lib.rs", "android/app/src/main/java/app/zedone/local/MainActivity.kt", "client/commands.ts", "api/openapi.json", "impact/quality.yaml", "Cargo.lock", "bun.lock", "scripts/new-script.mjs", ".agents/fixture.sql", "unknown/new.file", ".agents/README.md\nui/payload.rs"]) {
      expect(requiresChecks(kind, ["README.md", path])).toBe(true);
    }
  }
  expect(requiresChecks("windows-environment", ["crates/core/src/lib.rs"])).toBe(false);
  expect(requiresChecks("windows-environment", ["scripts/check-windows-environment.ps1"])).toBe(true);
  expect(() => requiresChecks("unknown", [])).toThrow();
});

test("event ranges and unavailable history cannot silently skip checks", () => {
  const calls = [];
  const git = args => { calls.push(args); return { status: 0, stdout: "crates/ui/src/lib.rs\0README.md\0" }; };
  expect(changedPaths("pull_request", { pull_request: { base: { sha }, head: { sha: next } } }, git)).toEqual(["crates/ui/src/lib.rs", "README.md"]);
  expect(calls[0]).toEqual(["diff", "--name-only", "--no-renames", "-z", `${sha}...${next}`, "--"]);
  changedPaths("push", { before: sha, after: next }, git);
  expect(calls[1].slice(-3)).toEqual([sha, next, "--"]);
  for (const failure of [{ status: 1 }, { status: null, error: new Error("unavailable") }]) {
    expect(changedPaths("push", { before: sha, after: next }, () => failure)).toBe(null);
  }
  expect(changedPaths("push", { before: "0".repeat(40), after: next }, () => { throw new Error("must not diff"); })).toBe(null);
  expect(changedPaths("workflow_dispatch", {})).toBe(null);
  for (const [kind, event] of [["schedule", {}], ["push", {}], ["pull_request", {}], ["push", { before: "--option", after: next }]]) {
    expect(() => changedPaths(kind, event, git)).toThrow();
  }
});

test("real git detects deleted and renamed code, divergence and more than 300 files", () => {
  const temporary = mkdtempSync(join(tmpdir(), "zedone-ci-route-"));
  const git = args => {
    const result = spawnSync("git", args, { cwd: temporary, encoding: "utf8", env: { ...process.env, GIT_CONFIG_GLOBAL: process.platform === "win32" ? "NUL" : "/dev/null", GIT_CONFIG_NOSYSTEM: "1" } });
    expect(result.status).toBe(0);
    return result;
  };
  try {
    git(["init", "-b", "main"]);
    git(["config", "user.name", "CI fixture"]);
    git(["config", "user.email", "fixture@users.noreply.github.com"]);
    mkdirSync(join(temporary, ".agents/skills"), { recursive: true });
    writeFileSync(join(temporary, "code.ts"), "export const fixture = 1;\n");
    git(["add", "."]); git(["commit", "-m", "fixture base"]);
    const base = git(["rev-parse", "HEAD"]).stdout.trim();
    git(["switch", "-c", "feature"]);
    git(["mv", "code.ts", ".agents/skills/code.md"]);
    for (let index = 0; index < 305; index++) writeFileSync(join(temporary, `.agents/skills/${index}.md`), "fixture\n");
    git(["add", "."]); git(["commit", "-m", "fixture changes"]);
    const head = git(["rev-parse", "HEAD"]).stdout.trim();
    git(["switch", "main"]);
    writeFileSync(join(temporary, "other.ts"), "export {};\n");
    git(["add", "."]); git(["commit", "-m", "fixture base advances"]);
    const advanced = git(["rev-parse", "HEAD"]).stdout.trim();
    const paths = changedPaths("pull_request", { pull_request: { base: { sha: advanced }, head: { sha: head } } }, git);
    expect(paths.length).toBe(307);
    expect(paths).toContain("code.ts");
    expect(paths).not.toContain("other.ts");
    expect(requiresChecks("host", paths)).toBe(true);
    expect(changedPaths("push", { before: base, after: head }, git)).toContain("code.ts");
    writeFileSync(join(temporary, "README.md"), "fixture documentation\n");
    git(["add", "."]); git(["commit", "-m", "fixture documentation"]);
    const docsHead = git(["rev-parse", "HEAD"]).stdout.trim();
    for (const [before, after, required] of [[base, head, true], [advanced, docsHead, false]]) {
      const eventPath = join(temporary, "event.json"), outputPath = join(temporary, "outputs.txt");
      writeFileSync(eventPath, JSON.stringify({ before, after }));
      writeFileSync(outputPath, "");
      const cli = spawnSync(process.execPath, [join(root, "scripts/ci-routing.mjs"), "host"], {
        cwd: temporary, encoding: "utf8", env: { ...process.env, GITHUB_EVENT_NAME: "push", GITHUB_EVENT_PATH: eventPath, GITHUB_OUTPUT: outputPath },
      });
      expect(cli.status).toBe(0);
      expect(readFileSync(outputPath, "utf8")).toBe(`required=${required}\n`);
    }
  } finally {
    if (!temporary.startsWith(join(tmpdir(), "zedone-ci-route-"))) throw new Error("Unexpected fixture path.");
    rmSync(temporary, { recursive: true, force: true });
  }
});

test("actual aggregate rejects failures, cancellations, missing results and unexpected skips", () => {
  const cases = [];
  for (const routing of ["success", "failure", "cancelled", "skipped", ""]) {
    for (const required of ["true", "false", ""]) {
      for (const result of ["success", "failure", "cancelled", "skipped", ""]) {
        cases.push({
          routing,
          required,
          result,
          expected: routing === "success" && (required === "true" && result === "success" || required === "false" && result === "skipped"),
        });
      }
    }
  }
  const script = [
    'while IFS="|" read -r routing required result; do',
    '  ( ROUTING="$routing" REQUIRED="$required" RESULT="$result" source scripts/ci-gate.sh )',
    '  echo $?',
    'done',
  ].join("\n");
  const input = cases.map(item => `${item.routing}|${item.required}|${item.result}`).join("\n") + "\n";
  const outcome = spawnSync(bash, ["-c", script], { cwd: root, input, encoding: "utf8" });
  expect(outcome.error).toBeUndefined();
  expect(outcome.status).toBe(0);
  const actual = outcome.stdout.trim().split(/\r?\n/);
  expect(actual).toHaveLength(cases.length);
  for (let index = 0; index < cases.length; index++) {
    expect(actual[index] === "0").toBe(cases[index].expected);
  }
});

test("all workflows route integration branches without event path filters and retain strict gates", async () => {
  const gateNames = [];
  for (const [file, kind, matrices, gates] of [
    ["prototype-foundation", "host", ["linux-checks", "windows-checks"], ["linux", "windows"]],
    ["android-environment", "android", ["android-checks"], ["android"]],
    ["windows-environment", "windows-environment", ["windows-checks"], ["windows"]],
  ]) {
    const workflow = await load(`.github/workflows/${file}.yml`);
    for (const event of ["push", "pull_request"]) expect(workflow.on[event]).toMatchObject({ branches: ["main", "nightly"] });
    for (const event of ["push", "pull_request"]) expect(workflow.on[event].paths).toBeUndefined();
    expect(workflow.on.pull_request.types).toContain("edited");
    expect(workflow.permissions).toEqual({ contents: "read" });
    expect(workflow.concurrency["cancel-in-progress"]).toBe(true);
    expect(workflow.jobs.routing.steps[0].with).toMatchObject({ "fetch-depth": 0, "persist-credentials": false });
    expect(workflow.jobs.routing.steps[1].with.workflow).toBe(kind);
    for (let index = 0; index < matrices.length; index++) {
      const matrix = workflow.jobs[matrices[index]], gate = workflow.jobs[gates[index]];
      expect(matrix.needs).toBe("routing");
      expect(matrix.if).toBe("needs.routing.outputs.required == 'true'");
      if (file !== "windows-environment") {
        const expectedBudget = suite => file === "android-environment" ? 15
          : matrices[index] === "linux-checks" ? 10
          : suite === "native" ? 20
          : suite === "product" ? 15 : 12;
        for (const suite of matrix.strategy.matrix.suite) {
          const raw = matrix["timeout-minutes"];
          const budget = typeof raw === "number" ? raw : runInNewContext(raw.replace(/^\$\{\{\s*|\s*\}\}$/g, ""), { matrix: { suite } });
          expect(budget).toBe(expectedBudget(suite));
        }
      }
      expect(gate.needs).toEqual(["routing", matrices[index]]);
      expect(gate.if).toBe("always()");
      expect(gate.steps.at(-1)).toMatchObject({ run: "bash scripts/ci-gate.sh", env: {
        ROUTING: "${{ needs.routing.result }}", REQUIRED: "${{ needs.routing.outputs.required }}", RESULT: "${{ needs." + matrices[index] + ".result }}",
      } });
      gateNames.push(gate.name);
    }
  }
  expect(gateNames).toEqual(["check (ubuntu-24.04)", "check (windows-2025)", "android", "environment (windows-2025)"]);
  const action = await load(".github/actions/route-checks/action.yml");
  expect(action.runs.steps.at(-1).run).toContain("bun test ./tests/ci-routing.test.mjs");
});

test("Rust and Gradle cache writers recognize integration branches and reject other refs", async () => {
  const host = (await load(".github/actions/prepare-host-check/action.yml")).runs.steps;
  const android = (await load(".github/workflows/android-environment.yml")).jobs["android-checks"].steps;
  const rust = host.find(step => step.uses?.startsWith("Swatinem/rust-cache@"));
  const gradle = android.find(step => step.uses?.startsWith("actions/setup-java@"));
  const evaluate = (expression, context) => runInNewContext(expression.replace(/^\$\{\{\s*|\s*\}\}$/g, ""), context);
  for (const ref of ["refs/heads/main", "refs/heads/nightly", "refs/heads/feature", "refs/pull/1/merge", "refs/tags/v1.0.0"]) {
    const trusted = ["refs/heads/main", "refs/heads/nightly"].includes(ref);
    expect(evaluate(rust.with["save-if"], { github: { ref } })).toBe(trusted);
    expect(evaluate(gradle.with["cache-read-only"], { github: { ref } })).toBe(!trusted);
  }
  for (const path of [".github/actions/prepare-host-check/action.yml", ".github/workflows/android-environment.yml"]) {
    const source = await Bun.file(join(root, path)).text();
    for (const line of source.split("\n").filter(line => line.includes("refs/heads/main"))) {
      expect(line).toContain("refs/heads/nightly");
      expect(line).not.toContain("refs/heads/migration/rust-native");
    }
  }
});
