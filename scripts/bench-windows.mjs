import assert from "node:assert/strict";
import { randomBytes, createHash } from "node:crypto";
import { mkdtemp, mkdir, rm, cp, readFile, writeFile } from "node:fs/promises";
import { release, cpus } from "node:os";
import { resolve } from "node:path";
import { chromium } from "playwright";
import { toYaml } from "./impact.mjs";
import { seedBoard, verifyBoard } from "./migration-workload.mjs";

const root = resolve(import.meta.dir, "..");
const desktop = resolve(root, "target/release/zedone-desktop.exe");
const fixture = resolve(root, "target/release/examples/shell-fixture.exe");
const elapsed = start => Math.round((performance.now() - start) * 100) / 100;
const sha = bytes => createHash("sha256").update(bytes).digest("hex");

function run(args) {
  const result = Bun.spawnSync(args, { cwd: root, timeout: 30000 });
  assert.equal(result.exitCode, 0, `${args[0]} failed: ${result.stderr}`);
  return result.stdout.toString().trim();
}

async function withHost(directory, work) {
  const args = [desktop, "--data-directory", directory];
  const start = performance.now();
  const host = Bun.spawn([...args, "--no-browser"], { stdout: "pipe", stderr: "inherit" });
  let timer;
  try {
    const ready = await Promise.race([
      host.stdout.getReader().read(),
      new Promise((_, reject) => { timer = setTimeout(() => reject(new Error("Desktop startup timeout")), 30000); }),
    ]);
    clearTimeout(timer);
    const url = new TextDecoder().decode(ready.value).trim();
    assert.match(url, /^http:\/\/127\.0\.0\.1:\d+$/);
    return await work({ url, start, pid: host.pid, host_ms: elapsed(start) });
  } finally {
    clearTimeout(timer);
    try {
      run([...args, "--control", "stop"]);
    } finally {
      const fallback = setTimeout(() => host.kill(), 10000);
      try { assert.equal(await host.exited, 0); } finally { clearTimeout(fallback); }
    }
  }
}

async function prepare(directory, count, archive, output) {
  run([fixture, "--prepare", directory]);
  const { key } = await Bun.file(resolve(directory, "local-session.json")).json();
  return withHost(directory, async ({ url }) => {
    const command = async (operation, parameters) => {
      const response = await fetch(`${url}/v1/commands/${operation}`, {
        method: "POST", headers: { "Content-Type": "application/json", Authorization: `Bearer ${key}` },
        body: JSON.stringify({ id: Array.from(randomBytes(16)), operation, parameters }),
        signal: AbortSignal.timeout(120000),
      });
      const value = await response.json();
      assert.equal(value.status, "ok", `${operation} failed: ${value.error?.code}`);
      return value.result;
    };
    const space = archive
      ? (await command("space.import", { archive: archive.toString("hex") })).space
      : await seedBoard(command, count);
    await verifyBoard(command, space, count);
    if (output) {
      const exported = await command("space.export", { space });
      await writeFile(output, Buffer.from(exported.archive, "hex"), { flag: "wx" });
    }
    return space;
  });
}

async function sampleProcesses(cdp, host, idle) {
  const { processInfo } = await cdp.send("SystemInfo.getProcessInfo");
  const ids = [...new Set([host, ...processInfo.map(p => p.id)])];
  assert.ok(ids.length > 1 && ids.every(Number.isSafeInteger));
  const cmd = `$ids = @(${ids.join(",")})
    $before = @(Get-Process -Id $ids -ErrorAction SilentlyContinue)
    $time = ($before | Measure-Object CPU -Sum).Sum
    $clock = [Diagnostics.Stopwatch]::StartNew()
    Start-Sleep -Milliseconds ${idle ? 3000 : 1}
    $after = @(Get-Process -Id $ids -ErrorAction SilentlyContinue)
    $seconds = $clock.Elapsed.TotalSeconds
    if ($before.Count -ne $ids.Count -or $after.Count -ne $ids.Count) { throw "Process set changed" }
    $memory = ($after | Measure-Object WorkingSet64 -Sum).Sum
    $cpu = (($after | Measure-Object CPU -Sum).Sum - $time) / $seconds
    $peaks = ($after | Measure-Object PeakWorkingSet64 -Sum).Sum
    @{ws_bytes=$memory; sum_peak_ws_bytes=$peaks; cpu_cores=$cpu; processes=$after.Count} | ConvertTo-Json -Compress`;
  return JSON.parse(run(["pwsh", "-NoProfile", "-NonInteractive", "-Command", cmd]));
}

async function paint(page) {
  await page.evaluate(() => new Promise(done => requestAnimationFrame(() => requestAnimationFrame(() => done()))));
}

async function measure({ url, start, pid, host_ms }, space) {
  const browser = await chromium.launch({ headless: true });
  try {
    const page = await browser.newPage({ viewport: { width: 1280, height: 800 } });
    page.setDefaultTimeout(65000);
    const cdp = await browser.newBrowserCDPSession();
    await page.goto(url);
    const link = page.locator(`.space-row[data-space="${space}"] a`);
    await page.waitForFunction(id => document.querySelector(`.space-row[data-space="${id}"] a`)?.getClientRects().length, space);
    await paint(page);
    const startup_ms = elapsed(start);
    await page.evaluate(() => document.addEventListener("click", () => performance.mark("board-click"), { once: true, capture: true }));
    await link.click();
    const first = page.locator(".column-panel").first().locator(".card-title").first();
    await page.waitForFunction(() => document.querySelector(".column-panel .card-title")?.getClientRects().length);
    await paint(page);
    const board_ms = await page.evaluate(() => performance.measure("board-open", "board-click").duration);
    const commands = await page.evaluate(() => {
      const click = performance.getEntriesByName("board-click")[0].startTime;
      return performance.getEntriesByType("resource")
        .filter(entry => entry.startTime >= click && entry.name.includes("/v1/commands/"))
        .map(entry => ({ operation: new URL(entry.name).pathname.split("/").at(-1), start_ms: entry.startTime - click, duration_ms: entry.duration }));
    });
    assert.ok(commands.some(command => command.operation === "space.read"));
    const board = await sampleProcesses(cdp, pid, true);
    const scroll_frames_ms = await page.locator(".column-board:has(.card-title)").first().evaluate(async element => {
      const next = () => new Promise(resolve => requestAnimationFrame(resolve));
      const distance = Math.min(600, element.scrollWidth - element.clientWidth);
      if (!distance) throw new Error(`No horizontal scroll: ${element.clientWidth}px, ${element.childElementCount} children, ${getComputedStyle(element).display}`);
      const frames = [];
      let previous = await next();
      for (let frame = 1; frame <= 60; frame++) {
        element.scrollLeft = distance * (1 - Math.abs(frame - 30) / 30);
        if (frame === 30 && element.scrollLeft < 1) throw new Error("Board did not scroll");
        const now = await next();
        frames.push(now - previous);
        previous = now;
      }
      return frames;
    });
    await first.click();
    const dialog = page.getByRole("dialog");
    await dialog.getByRole("button", { name: "Редактировать", exact: true }).click();
    const field = dialog.getByRole("textbox", { name: "Описание", exact: true });
    const original = await field.inputValue();
    assert.equal(original.split("\n").length, 200);
    await field.focus();
    await page.keyboard.press("Control+End");
    await field.evaluate(el => el.addEventListener("beforeinput", () => performance.mark("type"), { once: true }));
    await page.keyboard.insertText("Я");
    await paint(page);
    const type_ms = await page.evaluate(() => performance.measure("type-to-frame", "type").duration);
    assert.equal(await field.inputValue(), original + "Я");
    const editor = await sampleProcesses(cdp, pid, false);
    return {
      host_ms, startup_ms, board_ms, commands, scroll_frames_ms, type_ms,
      board_idle_ws_bytes: board.ws_bytes, idle_cpu_cores: board.cpu_cores, processes: board.processes,
      editor_ws_bytes: editor.ws_bytes, sum_peak_ws_bytes: editor.sum_peak_ws_bytes, browser: browser.version(),
    };
  } finally { await browser.close(); }
}

export function summary(samples) {
  assert.ok(samples.length && samples.every(Number.isFinite));
  const sorted = samples.toSorted((a, b) => a - b);
  const mid = Math.floor(sorted.length / 2);
  return { min: sorted[0], median: (sorted[mid] + sorted[sorted.length - 1 - mid]) / 2, max: sorted.at(-1) };
}

async function main() {
  const [profile, path] = Bun.argv.slice(2);
  assert.ok(["small", "k1"].includes(profile) && Bun.argv.length <= 4 && (!path || path.endsWith(".zedspace")), "Expected small|k1 [archive.zedspace]");
  assert.equal(process.platform, "win32");
  const count = profile === "small" ? 10 : 1000;
  const archive = path ? await readFile(path) : undefined;
  const exe = await readFile(desktop);
  const report = {
    schema_version: 1, timestamp_utc: new Date().toISOString(), profile_build: "release",
    git_sha: run(["git", "rev-parse", "HEAD"]), os: release(), cpu: cpus()[0].model.trim(),
    harness_sha256: sha(Buffer.concat(await Promise.all([import.meta.path, resolve(import.meta.dir, "migration-workload.mjs")].map(path => readFile(path))))),
    bun: Bun.version, profile, cards: count, archive_sha256: archive ? sha(archive) : null,
    exe_bytes: exe.length, exe_sha256: sha(exe), samples: [],
  };
  const reports = resolve(root, ".reports");
  await mkdir(reports, { recursive: true });
  const temp = await mkdtemp(resolve(reports, "board-"));
  const seed = resolve(temp, "seed");
  try {
    const output = archive ? undefined : resolve(reports, `board-${profile}-${Date.now()}.zedspace`);
    const space = await prepare(seed, count, archive, output);
    if (output) {
      report.archive_sha256 = sha(await readFile(output));
      console.log(output);
    }
    for (let i = 0; i < 3; i++) {
      const copy = resolve(temp, String(i));
      await cp(seed, copy, { recursive: true });
      const sample = await withHost(copy, host => measure(host, space));
      report.samples.push(sample);
      console.log(profile, i + 1, sample.startup_ms, sample.board_ms);
    }
    report.summary = Object.fromEntries(["host_ms", "startup_ms", "board_ms", "type_ms", "board_idle_ws_bytes", "idle_cpu_cores", "editor_ws_bytes", "sum_peak_ws_bytes"]
      .map(key => [key, summary(report.samples.map(sample => sample[key]))]));
    report.summary.scroll_frames_ms = summary(report.samples.flatMap(sample => sample.scroll_frames_ms));
    const destination = resolve(reports, `windows-${profile}-${Date.now()}.yaml`);
    await Bun.write(destination, toYaml(report));
    console.log(destination, report.summary);
  } finally { await rm(temp, { recursive: true, force: true }); }
}

if (import.meta.main) await main();
