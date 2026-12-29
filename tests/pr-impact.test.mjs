import { test, expect } from "bun:test";
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { spawnSync } from "node:child_process";
import { githubRequest } from "../scripts/release-source.mjs";
import {
  escapeMarkdown,
  generateLocalImpactReport,
  impactCommentMarker,
  inlineCode,
  maxCommentChars,
  maxYamlBytes,
  parsePrImpactArgs,
  publishPrImpact,
  renderImpactReport,
  upsertImpactComment,
} from "../scripts/pr-impact.mjs";

const toYaml = value => `${Bun.YAML.stringify(value, null, 2)}\n`;

const root = resolve(import.meta.dir, "..");
const repository = "fixture/zedone";
const repositoryId = 42;
const baseSha = "a".repeat(40);
const headSha = "b".repeat(40);

function sampleQuality() {
  return {
    schema_version: 1,
    api: {
      openapi_version: "3.1.0",
      command_response_timeout_ms: 60000,
      command_count: 2,
      commands: {
        "/v1/commands/card.create": "card_create",
        "/v1/commands/space.list": "list",
      },
      schema_count: 2,
      schemas: ["Card", "Space"],
      error_codes: ["NotFound", "Validation"],
    },
    workspace: {
      unsafe_code_lint: "forbid",
      crates: {
        "zedone-core": {
          path: "crates/core",
          source_files: 10,
          modules: ["cards", "spaces"],
          dependencies: ["serde"],
          target_dependencies: {},
          integration_tests: ["contract.rs"],
        },
      },
    },
    ui: {
      native_rust_modules: ["lib.rs", "views.rs"],
      windows_host_modules: ["window.rs"],
      android_host_modules: ["jni.rs"],
      android_kotlin_modules: ["MainActivity.kt"],
      client_modules: ["commands.ts"],
    },
    policies: {
      comment_policy_files: 100,
      comment_violations: 0,
      third_party_components: { total: 10, cargo: 10, npm: 0, maven: 0 },
    },
    test_suites: {
      bun_tests: ["impact.test.mjs"],
      behavioral_yaml_fixtures: ["source-comments-impact.yaml"],
      native_ui_scenarios: ["workspace-crud"],
    },
  };
}

function samplePerf() {
  return {
    schema_version: 1,
    scenario: { spaces: 1, columns: 3, cards: 20, tags: 3, edits: 1, moves: 1 },
    operations: {
      card_create: { sqlite_row_writes: 3, changes_added: 1, changes_bytes_added: 500, receipt_rows_added: 1, receipt_bytes_added: 512, response_json_bytes: 507 },
      card_list: { sqlite_row_writes: 0, changes_added: 0, receipt_rows_added: 0, items: 20, response_json_bytes: 9000 },
      card_search: { sqlite_row_writes: 0, changes_added: 0, receipt_rows_added: 0, items: 20, response_json_bytes: 10000 },
      space_export: { sqlite_row_writes: 0, changes_added: 0, receipt_rows_added: 0, archive_bytes: 13000, response_json_bytes: 26000 },
    },
    totals_after_workload: {
      changes_rows: 32,
      changes_raw_bytes: 12000,
      command_results_rows: 32,
      command_results_stored_bytes: 15000,
      export_archive_bytes: 13000,
      sync_page_json_bytes: 26000,
      sqlite_page_size: 4096,
      sqlite_pages: 32,
      sqlite_bytes: 131072,
    },
  };
}

function sampleNativeUi() {
  return {
    schema_version: 1,
    k1_virtualization: {
      desktop: { total_columns: 10, visible_columns: 5, offscreen_columns_skipped: 5, total_cards: 900, visible_cards: 25, offscreen_cards_skipped: 875, draw_commands: 601, semantic_nodes: 144, idle_frame_emitted: false },
      touch: { total_columns: 10, visible_columns: 2, offscreen_columns_skipped: 8, total_cards: 900, visible_cards: 9, offscreen_cards_skipped: 891, draw_commands: 255, semantic_nodes: 57, idle_frame_emitted: false },
    },
    screens: {
      board: {
        desktop: { buttons: ["Создать колонку"], cards: ["Первая"], dialogs: [], draw_commands: 119, font_scale_pct: 100, headings: ["Impact (2)"], inputs: [], offscreen_cards_skipped: 0, offscreen_columns_skipped: 0, semantic_nodes: 37, total_cards: 2, total_columns: 2, visible_cards: 2, visible_columns: 2 },
        touch: { buttons: ["Создать колонку"], cards: ["Первая"], dialogs: [], draw_commands: 116, font_scale_pct: 100, headings: ["Impact (2)"], inputs: [], offscreen_cards_skipped: 0, offscreen_columns_skipped: 0, semantic_nodes: 28, total_cards: 2, total_columns: 2, visible_cards: 2, visible_columns: 2 },
      },
    },
  };
}

function sampleFixture() {
  return {
    schema_version: 1,
    cases: [
      { id: "comment-free-source", expected: "accepted" },
      { id: "project-line-comment", expected: "rejected" },
    ],
  };
}

function wrapSnapshots(quality, perf, nativeUi) {
  return {
    quality: quality === null ? { missing: true } : { raw: typeof quality === "string" ? quality : toYaml(quality) },
    perfCounters: perf === null ? { missing: true } : { raw: typeof perf === "string" ? perf : toYaml(perf) },
    nativeUi: nativeUi === null ? { missing: true } : { raw: typeof nativeUi === "string" ? nativeUi : toYaml(nativeUi) },
  };
}

test("unchanged snapshots produce a concise zero-warning PR impact summary", () => {
  const q = sampleQuality();
  const p = samplePerf();
  const u = sampleNativeUi();
  const f = { "source-comments-impact.yaml": { raw: toYaml(sampleFixture()) } };

  const report = renderImpactReport({
    baseRef: "nightly",
    baseSha,
    headRef: "chore/no-drift",
    headSha,
    baseSnapshots: wrapSnapshots(q, p, u),
    headSnapshots: wrapSnapshots(q, p, u),
    baseFixtures: f,
    headFixtures: f,
  });

  expect(report.changed).toBe(false);
  expect(report.warnings).toEqual([]);
  expect(report.axes).toEqual({ quality: "Unchanged", perfCounters: "Unchanged", nativeUi: "Unchanged", fixtures: "Unchanged" });
  expect(report.markdown.startsWith(`${impactCommentMarker}\n`)).toBe(true);
  expect(report.markdown).toContain("All committed Impact snapshots and behavioral YAML fixtures are unchanged in this PR.");
  expect(report.markdown).toContain("Unsafe `forbid`");
  expect(report.markdown).not.toContain("<details");
  expect(report.markdown).not.toContain("[!WARNING]");
});

test("semantic before-to-after diffs and invariant warnings are reported across all four axes", () => {
  const baseQ = sampleQuality();
  const headQ = structuredClone(baseQ);
  headQ.api.command_count = 3;
  headQ.api.commands["/v1/commands/card.pin"] = "card_pin";
  headQ.api.schema_count = 3;
  headQ.api.schemas.push("PinCard");
  headQ.workspace.unsafe_code_lint = "warn";
  headQ.workspace.crates["zedone-core"].source_files = 11;
  headQ.workspace.crates["zedone-core"].dependencies.push("extra-crate");
  headQ.policies.comment_violations = 2;
  headQ.policies.third_party_components = { total: 12, cargo: 10, npm: 1, maven: 1 };
  headQ.test_suites.bun_tests.push("pr-impact.test.mjs");

  const baseP = samplePerf();
  const headP = structuredClone(baseP);
  headP.operations.card_create.response_json_bytes = 531;
  headP.operations.card_list.sqlite_row_writes = 1;
  headP.totals_after_workload.sqlite_pages = 33;
  headP.totals_after_workload.sqlite_bytes = 135168;

  const baseU = sampleNativeUi();
  const headU = structuredClone(baseU);
  headU.k1_virtualization.desktop.idle_frame_emitted = true;
  headU.k1_virtualization.desktop.draw_commands = 615;
  headU.screens.board.desktop.buttons.push("Закрепить карточку");
  headU.screens.board.desktop.draw_commands = 123;
  headU.screens.audit = structuredClone(headU.screens.board);

  const baseF = { "source-comments-impact.yaml": { raw: toYaml(sampleFixture()) } };
  const mutatedFixture = sampleFixture();
  mutatedFixture.cases.push({ id: "new-policy-case", expected: "rejected" });
  const headF = {
    "source-comments-impact.yaml": { raw: toYaml(mutatedFixture) },
    "new-behavior.yaml": { raw: toYaml({ schema_version: 1, cases: [{ id: "added-case" }] }) },
  };

  const report = renderImpactReport({
    baseRef: "nightly",
    baseSha,
    headRef: "feat/demo",
    headSha,
    baseSnapshots: wrapSnapshots(baseQ, baseP, baseU),
    headSnapshots: wrapSnapshots(headQ, headP, headU),
    baseFixtures: baseF,
    headFixtures: headF,
    runUrl: `https://github.com/${repository}/actions/runs/99`,
  });

  expect(report.changed).toBe(true);
  expect(report.axes).toEqual({ quality: "Changed", perfCounters: "Changed", nativeUi: "Changed", fixtures: "Changed" });
  expect(report.warnings.length).toBe(5);
  expect(report.markdown).toContain("> [!WARNING]");
  expect(report.markdown).toContain("/v1/commands/card.pin");
  expect(report.markdown).toContain("extra-crate");
  expect(report.markdown).toContain("pr-impact.test.mjs");
  expect(report.markdown).toContain("| `card_create` | `response_json_bytes` | 507 | 531 | +24 B |");
  expect(report.markdown).toContain("Закрепить карточку");
  expect(report.markdown).toContain("`+` `audit`");
  expect(report.markdown).toContain("new-policy-case");
  expect(report.markdown).toContain("new-behavior.yaml");
  expect(report.markdown).toContain(`https://github.com/${repository}/actions/runs/99`);
});

test("untrusted YAML values are escaped against HTML, Markdown links and table breakout, and oversized payloads are bounded", () => {
  expect(escapeMarkdown("<script>alert(1)</script> [click](https://evil.invalid) | col")).not.toContain("<script>");
  expect(inlineCode("a|b`c\nd", { inTable: true })).toBe("``a\\|b`c d``");

  const baseU = sampleNativeUi();
  const hostileU = structuredClone(baseU);
  hostileU.screens.board.desktop.buttons.push("<img src=x onerror=alert(1)> | [evil](https://evil.invalid) | ``backtick``\nnewline");

  const report = renderImpactReport({
    baseRef: "nightly",
    baseSha,
    headRef: "fork/untrusted",
    headSha,
    baseSnapshots: wrapSnapshots(sampleQuality(), samplePerf(), baseU),
    headSnapshots: wrapSnapshots(sampleQuality(), samplePerf(), hostileU),
  });
  expect(report.markdown).toContain("```<img src=x onerror=alert(1)> | [evil](https://evil.invalid) | ``backtick`` newline```");
  expect(report.markdown).not.toContain("\n<img");

  const invalidAndHuge = renderImpactReport({
    baseRef: "main",
    baseSha,
    headRef: "nightly",
    headSha,
    baseSnapshots: wrapSnapshots(null, null, null),
    headSnapshots: {
      quality: { raw: ":\n  - [\ninvalid" },
      perfCounters: { raw: "a".repeat(maxYamlBytes + 10) },
      nativeUi: { raw: toYaml(sampleNativeUi()) },
    },
  });
  expect(invalidAndHuge.axes.quality).toBe("Invalid");
  expect(invalidAndHuge.axes.perfCounters).toBe("Invalid");
  expect(invalidAndHuge.axes.nativeUi).toBe("Added");

  const hugeQ = sampleQuality();
  hugeQ.api.schemas = Array.from({ length: 600 }, (_, i) => `SyntheticSchemaName_${i}_${"x".repeat(120)}`);
  const hugeU = sampleNativeUi();
  for (let s = 0; s < 120; s++) {
    hugeU.screens[`screen_${s}`] = structuredClone(baseU.screens.board);
    hugeU.screens[`screen_${s}`].desktop.buttons = Array.from({ length: 40 }, (_, i) => `Button_${s}_${i}_${"y".repeat(80)}`);
  }
  const capped = renderImpactReport({
    baseRef: "nightly",
    baseSha,
    headRef: "feat/huge",
    headSha,
    baseSnapshots: wrapSnapshots(sampleQuality(), samplePerf(), sampleNativeUi()),
    headSnapshots: wrapSnapshots(hugeQ, samplePerf(), hugeU),
  });
  expect(capped.markdown.length).toBeLessThanOrEqual(maxCommentChars);
});

test("sticky comment upsert creates, updates, skips unchanged, ignores spoofed user comments and paginates", async () => {
  const actions = [];
  let pages = [
    [
      { id: 1, user: { type: "User", login: "attacker" }, body: `${impactCommentMarker}\nspoofed` },
      { id: 2, user: { type: "Bot", login: "other-bot[bot]" }, body: `${impactCommentMarker}\nother bot` },
    ],
  ];
  const request = async (path, options = {}) => {
    actions.push({ path, method: options.method || "GET", body: options.body || null });
    if (options.method === "POST") return { id: 99 };
    if (options.method === "PATCH") return { id: Number(path.split("/").at(-1)) };
    const page = Number(new URL(`https://api.github.com${path}`).searchParams.get("page") || "1");
    return pages[page - 1] || [];
  };

  const bodyA = `${impactCommentMarker}\n## PR Impact\nA\n`;
  expect(await upsertImpactComment(request, repository, 17, bodyA)).toEqual({ action: "created", commentId: 99 });
  expect(actions.at(-1)).toEqual({ path: `/repos/${repository}/issues/17/comments`, method: "POST", body: { body: bodyA } });

  const filler = Array.from({ length: 100 }, (_, i) => ({ id: i + 10, user: { type: "User", login: "dev" }, body: "hi" }));
  pages = [filler, [{ id: 555, user: { type: "Bot", login: "github-actions[bot]" }, body: bodyA }]];
  expect(await upsertImpactComment(request, repository, 17, bodyA)).toEqual({ action: "unchanged", commentId: 555 });

  const bodyB = `${impactCommentMarker}\n## PR Impact\nB\n`;
  expect(await upsertImpactComment(request, repository, 17, bodyB)).toEqual({ action: "updated", commentId: 555 });
  expect(actions.at(-1)).toEqual({ path: `/repos/${repository}/issues/comments/555`, method: "PATCH", body: { body: bodyB } });
});

test("publishPrImpact verifies PR identity, supports fork PRs and base 404s, writes step summary and rejects invalid events", async () => {
  const encoded = obj => Buffer.from(toYaml(obj), "utf8").toString("base64");
  const makePR = ({ baseRef = "nightly", fork = false, state = "open" } = {}) => ({
    number: 25,
    state,
    base: { ref: baseRef, sha: baseSha, repo: { id: repositoryId } },
    head: { ref: "feat/x", sha: headSha, repo: { id: fork ? repositoryId + 1 : repositoryId } },
  });
  const makeEvent = pr => ({ repository: { id: repositoryId, full_name: repository }, pull_request: pr });

  const buildTransport = (pr, { missingBase = false, finalPR = null, pullRefSha = headSha } = {}) => {
    const writes = [];
    const seenUrls = [];
    let pullReads = 0;
    const transport = githubRequest("fixture-secret", async (url, options) => {
      seenUrls.push(url);
      const parsed = new URL(url);
      const ref = parsed.searchParams.get("ref");
      if (options.method === "POST" || options.method === "PATCH") {
        writes.push({ method: options.method, path: parsed.pathname, body: JSON.parse(options.body) });
        return Response.json({ id: 700 });
      }
      if (parsed.pathname === `/repos/${repository}/pulls/25`) {
        return Response.json(pullReads++ > 0 && finalPR ? finalPR : pr);
      }
      if (parsed.pathname === `/repos/${repository}/git/ref/pull/25/head`) {
        return Response.json({ object: { sha: pullRefSha } });
      }
      if (parsed.pathname === `/repos/${repository}/issues/25/comments`) {
        return Response.json([]);
      }
      if (missingBase && ref === baseSha) {
        return new Response("not found", { status: 404 });
      }
      if (parsed.pathname === `/repos/${repository}/contents/impact/quality.yaml`) {
        const q = sampleQuality();
        if (ref === headSha) q.policies.comment_policy_files += 2;
        return Response.json({ type: "file", encoding: "base64", size: 1000, content: encoded(q) });
      }
      if (parsed.pathname === `/repos/${repository}/contents/impact/perf-counters.yaml`) {
        return Response.json({ type: "file", encoding: "base64", size: 1000, content: encoded(samplePerf()) });
      }
      if (parsed.pathname === `/repos/${repository}/contents/impact/native-ui.yaml`) {
        return Response.json({ type: "file", encoding: "base64", size: 1000, content: encoded(sampleNativeUi()) });
      }
      if (parsed.pathname === `/repos/${repository}/contents/tests/fixtures`) {
        return Response.json([{ type: "file", name: "source-comments-impact.yaml" }]);
      }
      if (parsed.pathname === `/repos/${repository}/contents/tests/fixtures/source-comments-impact.yaml`) {
        return Response.json({ type: "file", encoding: "base64", size: 500, content: encoded(sampleFixture()) });
      }
      return new Response("unexpected", { status: 404 });
    });
    return { writes, seenUrls, transport };
  };

  const tempDir = mkdtempSync(join(tmpdir(), "zedone-pr-impact-summary-"));
  try {
    const summaryPath = join(tempDir, "summary.md");
    const pr = makePR({ baseRef: "main", fork: true });
    const api = buildTransport(pr, { missingBase: true });
    const result = await publishPrImpact(makeEvent(pr), repository, "321", api.transport, { summaryPath });
    expect(result.action).toBe("created");
    expect(result.axes).toEqual({ quality: "Added", perfCounters: "Added", nativeUi: "Added", fixtures: "Changed" });
    expect(api.writes).toHaveLength(1);
    expect(api.writes[0].body.body).toStartWith(`${impactCommentMarker}\n`);
    expect(api.writes[0].body.body).not.toContain("fixture-secret");
    expect(api.seenUrls.every(url => url.startsWith(`https://api.github.com/repos/${repository}/`))).toBe(true);
    expect(readFileSync(summaryPath, "utf8")).toContain("## PR Impact");

    const movedPr = makePR();
    const movedFinal = makePR();
    movedFinal.head.sha = "c".repeat(40);
    const raced = buildTransport(movedPr, { finalPR: movedFinal });
    expect((await publishPrImpact(makeEvent(movedPr), repository, "321", raced.transport)).action).toBe("skipped");
    expect(raced.writes).toHaveLength(0);

    const badForkRef = makePR({ fork: true });
    const badForkApi = buildTransport(badForkRef, { pullRefSha: "d".repeat(40) });
    expect((await publishPrImpact(makeEvent(badForkRef), repository, "321", badForkApi.transport)).action).toBe("skipped");
    expect(badForkApi.writes).toHaveLength(0);

    for (const invalidEvent of [
      {},
      makeEvent({ ...makePR(), base: { ref: "feature/other", sha: baseSha, repo: { id: repositoryId } } }),
      makeEvent({ ...makePR(), number: 0 }),
      { ...makeEvent(makePR()), repository: { id: repositoryId, full_name: "other/repo" } },
    ]) {
      await expect(publishPrImpact(invalidEvent, repository, "321", api.transport)).rejects.toThrow("Invalid pr-impact event.");
    }
  } finally {
    rmSync(tempDir, { recursive: true, force: true });
  }
});

test("local git report mode compares base and working tree and validates CLI flags", () => {
  expect(parsePrImpactArgs([])).toEqual({ publishPr: false, base: null, head: null, output: null });
  expect(parsePrImpactArgs(["--base", "nightly", "--head", "HEAD", "--output", ".reports/out.md"])).toEqual({
    publishPr: false,
    base: "nightly",
    head: "HEAD",
    output: ".reports/out.md",
  });
  expect(parsePrImpactArgs(["--publish-pr"])).toEqual({ publishPr: true, base: null, head: null, output: null });
  for (const bad of [["--publish-pr", "--base", "nightly"], ["--publish-pr", "--output", ".reports/a.md"], ["--unknown"]]) {
    expect(() => parsePrImpactArgs(bad)).toThrow();
  }

  const dir = mkdtempSync(join(tmpdir(), "zedone-local-impact-report-"));
  const git = args => {
    const res = spawnSync("git", args, {
      cwd: dir,
      encoding: "utf8",
      env: { ...process.env, GIT_CONFIG_GLOBAL: process.platform === "win32" ? "NUL" : "/dev/null", GIT_CONFIG_NOSYSTEM: "1" },
    });
    expect(res.status).toBe(0);
    return res.stdout.trim();
  };
  try {
    git(["init", "-b", "nightly"]);
    git(["config", "user.name", "Fixture"]);
    git(["config", "user.email", "fixture@users.noreply.github.com"]);
    mkdirSync(join(dir, "impact"), { recursive: true });
    mkdirSync(join(dir, "tests/fixtures"), { recursive: true });
    writeFileSync(join(dir, "impact/quality.yaml"), toYaml(sampleQuality()));
    writeFileSync(join(dir, "impact/perf-counters.yaml"), toYaml(samplePerf()));
    writeFileSync(join(dir, "impact/native-ui.yaml"), toYaml(sampleNativeUi()));
    writeFileSync(join(dir, "tests/fixtures/source-comments-impact.yaml"), toYaml(sampleFixture()));
    git(["add", "."]);
    git(["commit", "-m", "baseline"]);

    const updatedQ = sampleQuality();
    updatedQ.policies.comment_policy_files = 102;
    writeFileSync(join(dir, "impact/quality.yaml"), toYaml(updatedQ));

    const report = generateLocalImpactReport(dir, { base: "nightly" });
    expect(report.changed).toBe(true);
    expect(report.axes).toEqual({ quality: "Changed", perfCounters: "Unchanged", nativeUi: "Unchanged", fixtures: "Unchanged" });
    expect(report.markdown).toContain("Comment policy files");
    expect(report.markdown).toContain("100 → 102 (+2)");

    const badOutput = spawnSync(process.execPath, [resolve(root, "scripts/pr-impact.mjs"), "--base", "HEAD", "--output", "impact/forbidden.md"], {
      cwd: root,
      encoding: "utf8",
    });
    expect(badOutput.status).not.toBe(0);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test("privileged PR impact workflow executes only trusted default-branch code and is wired into route-checks", () => {
  const workflow = Bun.YAML.parse(readFileSync(join(root, ".github/workflows/pr-impact.yml"), "utf8"));
  expect(workflow.on).toEqual({
    pull_request_target: {
      branches: ["main", "nightly"],
      types: ["opened", "synchronize", "reopened", "edited"],
    },
  });
  expect(workflow.permissions).toEqual({ contents: "read", "pull-requests": "write" });
  expect(workflow.concurrency["cancel-in-progress"]).toBe(true);
  const job = workflow.jobs["impact-comment"];
  expect(job["timeout-minutes"]).toBe(3);
  expect(job.steps[0].with).toEqual({
    ref: "${{ github.event.repository.default_branch }}",
    "persist-credentials": false,
  });
  expect(job.steps.at(-1).run).toBe("bun scripts/pr-impact.mjs --publish-pr");
  expect(job.steps.at(-1).env).toEqual({ GITHUB_TOKEN: "${{ github.token }}" });
  expect(JSON.stringify(workflow)).not.toContain("pull_request.head");
  expect(JSON.stringify(workflow)).not.toContain("actions/cache");
  expect(JSON.stringify(workflow)).not.toContain("workflow_dispatch");

  const route = Bun.YAML.parse(readFileSync(join(root, ".github/actions/route-checks/action.yml"), "utf8"));
  expect(route.runs.steps.at(-1).run).toContain("tests/pr-impact.test.mjs");
});
