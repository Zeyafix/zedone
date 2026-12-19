import assert from "node:assert/strict";
import { createHash, randomBytes } from "node:crypto";
import { existsSync, readFileSync, writeFileSync, mkdirSync, cpSync, rmSync } from "node:fs";
import { resolve, join, relative, isAbsolute } from "node:path";
import { spawn, spawnSync } from "node:child_process";
import { parseArgs } from "node:util";

const { values } = parseArgs({
  options: Object.fromEntries(
    ["initial", "update", "recovery", "stable", "fixture", "report"].map(name => [name, { type: "string" }]),
  ),
});
for (const name of ["initial", "update", "stable", "fixture", "report"]) {
  assert.ok(values[name], `--${name} is required`);
}
assert.equal(process.platform, "win32");
const root = resolve(import.meta.dirname, "..");
const report = resolve(values.report);
const reportRel = relative(resolve(root, ".reports"), report);
assert.ok(reportRel && !reportRel.startsWith("..") && !isAbsolute(reportRel));
assert.equal(existsSync(report), false, "Use a new report directory");
mkdirSync(report, { recursive: true });
const channels = JSON.parse(readFileSync(join(root, "packaging/windows/channels.json"), "utf8"));
const programs = Object.fromEntries(
  Object.entries(channels).map(([name, c]) => [name, join(report, `Selected ${c.directory}`)]),
);
const data = Object.fromEntries(Object.keys(channels).map(name => [name, join(programs[name], "Data")]));
const temp = join(report, "tmp");
const local = join(report, "unused-local-app-data");
mkdirSync(temp);
const env = { ...process.env, TMP: temp, TEMP: temp, TMPDIR: temp, SQLITE_TMPDIR: temp, LOCALAPPDATA: local };
const binary = name => join(programs[name], "zedone-desktop.exe");
const digest = file => createHash("sha256").update(readFileSync(file)).digest("hex");
const events = [];
const hosts = new Map();
let sequence = 40;

function record(event) {
  events.push(event);
  writeFileSync(join(report, "events.json"), JSON.stringify(events, null, 2));
  console.log(event);
}

function sync(program, args) {
  return spawnSync(program, args, { cwd: root, env, encoding: "utf8", windowsHide: true, timeout: 90000 });
}

function cli(name, ...args) {
  return sync(binary(name), args);
}

function info(name) {
  const result = cli(name, "--installation-info");
  assert.equal(result.status, 0);
  return JSON.parse(result.stdout);
}

function status(name) {
  const result = cli(name, "--control", "status");
  assert.equal(result.status, 0);
  return JSON.parse(result.stdout);
}

async function processRun(program, args, label, cwd = root) {
  const child = spawn(program, args, { cwd, env, windowsHide: true, stdio: ["ignore", "pipe", "pipe"] });
  const stdout = [];
  const stderr = [];
  child.stdout.on("data", b => stdout.push(b));
  child.stderr.on("data", b => stderr.push(b));
  const code = await new Promise((accept, reject) => {
    child.on("error", reject);
    child.on("close", accept);
  });
  writeFileSync(join(report, `${label}.stdout.log`), Buffer.concat(stdout));
  writeFileSync(join(report, `${label}.stderr.log`), Buffer.concat(stderr));
  return code;
}

async function install(file, label, directory, expected = 0) {
  const options = directory ? [`/DIR=${directory}`, "/LOG"] : [];
  const result = await processRun(
    resolve(file),
    ["/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART", ...options],
    label,
  );
  if (expected === 0) assert.equal(result, 0, label);
  else assert.notEqual(result, 0, label);
}

async function uninstall(name, label, expected = 0) {
  const path = programs[name];
  assert.ok(existsSync(join(path, "Uninstall.cmd")));
  const result = await processRun(
    "cmd.exe",
    ["/d", "/c", ".\\Uninstall.cmd", "/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART"],
    label,
    path,
  );
  if (expected === 0) assert.equal(result, 0, label);
  else assert.notEqual(result, 0, label);
}

async function start(name) {
  const child = spawn(binary(name), ["--no-browser"], {
    cwd: programs[name],
    env,
    windowsHide: true,
    stdio: ["ignore", "pipe", "pipe"],
  });
  let output = "";
  const errors = [];
  child.stdout.on("data", b => {
    output += b;
  });
  child.stderr.on("data", b => errors.push(b));
  const exited = new Promise((accept, reject) => {
    child.on("error", reject);
    child.on("exit", accept);
  });
  child.once("exit", () =>
    writeFileSync(join(report, `${name}-${++sequence}.host-stderr.log`), Buffer.concat(errors)),
  );
  hosts.set(name, { child, exited });
  const deadline = Date.now() + 20000;
  while (!output.includes("http://")) {
    assert.equal(child.exitCode, null, "Host exited before readiness");
    assert.ok(Date.now() < deadline, "Host readiness timeout");
    await new Promise(r => setTimeout(r, 50));
  }
  const url = output.trim();
  assert.equal(url, `http://127.0.0.1:${channels[name].http_port}`);
  assert.equal(status(name).url, url);
  return url;
}

async function waitStopped(name) {
  assert.equal(await hosts.get(name).exited, 0);
  hosts.delete(name);
}

async function stop(name) {
  const result = cli(name, "--prepare-update");
  assert.equal(result.status, 0, "Safe stop failed");
  if (hosts.has(name)) await waitStopped(name);
}

async function commandRaw(name, operation, parameters, keyOverride = null, idOverride = null) {
  const session = JSON.parse(readFileSync(join(data[name], "local-session.json"), "utf8"));
  const key = keyOverride ?? session.key;
  const id = idOverride ?? Array(16).fill(++sequence);
  const response = await fetch(`http://127.0.0.1:${channels[name].http_port}/v1/commands/${operation}`, {
    method: "POST",
    headers: { "content-type": "application/json", authorization: `Bearer ${key}` },
    body: JSON.stringify({ id, operation, parameters }),
  }).then(r => r.json());
  return { response, id };
}

async function command(name, operation, parameters) {
  const { response } = await commandRaw(name, operation, parameters);
  assert.equal(response.status, "ok", `Command ${operation} failed: ${JSON.stringify(response)}`);
  return response.result;
}

async function assertNoWebBundle(name) {
  const base = `http://127.0.0.1:${channels[name].http_port}`;
  for (const path of ["/", "/app.js", "/index.css"]) {
    const res = await fetch(`${base}${path}`);
    const payload = await res.json();
    assert.equal(payload.status, "error", `Unexpected web asset on ${path}`);
    assert.equal(payload.error.code, "invalid_request");
  }
}

for (const name of Object.keys(channels)) {
  assert.equal(existsSync(programs[name]), false, `Refusing an existing ${name} installation`);
  assert.equal(existsSync(data[name]), false, `Refusing existing ${name} data`);
}

let failure;
try {
  for (const name of Object.keys(channels)) {
    const seed = join(report, `seed-${name}`);
    const prepared = sync(resolve(values.fixture), ["--prepare", seed]);
    assert.equal(prepared.status, 0);
    mkdirSync(data[name], { recursive: true });
    for (const file of ["zedone.sqlite", "local-session.json"]) {
      cpSync(join(seed, file), join(data[name], file));
    }
    mkdirSync(join(programs[name], "Backups"));
    writeFileSync(join(programs[name], "Backups", "retained-backup.bin"), randomBytes(256));
  }
  const backupFile = name => join(programs[name], "Backups", "retained-backup.bin");
  const backupHashes = Object.fromEntries(Object.keys(channels).map(name => [name, digest(backupFile(name))]));

  await install(values.initial, "missing-directory", null, 1);
  assert.equal(existsSync(binary("nightly")), false);
  await install(values.initial, "initial", programs.nightly);
  await install(values.stable, "stable", programs.stable);
  const stableHash = digest(binary("stable"));
  await install(values.initial, "wrong-channel-directory", programs.stable, 1);
  assert.equal(digest(binary("stable")), stableHash);
  const before = info("nightly");
  const stableInfo = info("stable");
  assert.equal(before.channel, "nightly");
  assert.equal(stableInfo.channel, "stable");
  record("Explicit directories were accepted and missing or foreign channel directories were refused.");

  const nightlyUrl = await start("nightly");
  await start("stable");
  assert.equal(existsSync(local), false, "The packages used LOCALAPPDATA");
  for (const name of Object.keys(channels)) {
    assert.ok(existsSync(join(programs[name], "Uninstall.cmd")));
    await assertNoWebBundle(name);
  }
  record("Both native packages omitted embedded web assets, stayed installation-local and provided uninstall launchers.");

  const secondLaunch = cli("nightly", "--no-browser");
  assert.equal(secondLaunch.status, 0, "Second --no-browser launch must reuse live host");
  const openControl = cli("nightly", "--control", "open");
  assert.equal(openControl.status, 0, "Owner control open must succeed on native host");
  const deniedControl = cli("nightly", "--control", "stop", "--key-file", join(data.nightly, "local-session.json"));
  assert.notEqual(deniedControl.status, 0, "Business key must not stop host");

  const spaces = Object.fromEntries(Object.keys(channels).map(name => [name, randomBytes(16).toString("hex")]));
  const replayId = Array(16).fill(++sequence);
  for (const name of Object.keys(channels)) {
    const denied = await commandRaw(name, "space.list", { include_trashed: false }, "0".repeat(64));
    assert.equal(denied.response.error.code, "access_denied");
    if (name === "nightly") {
      const first = await commandRaw(name, "space.create", { space: spaces[name], name: `Installer ${name}` }, null, replayId);
      assert.equal(first.response.status, "ok");
      assert.equal(first.response.replayed, false);
    } else {
      await command(name, "space.create", { space: spaces[name], name: `Installer ${name}` });
    }
  }
  const stableSpaces = (await command("stable", "space.list", { include_trashed: false })).spaces;
  assert.equal(stableSpaces.some(s => s.space === spaces.nightly), false);
  record("Native hosts verified second launch, window open control, auth denial and channel isolation.");

  await install(values.update, "upgrade", programs.nightly);
  await waitStopped("nightly");
  assert.notEqual(info("nightly").version, before.version);
  assert.equal(status("stable").stopping, false);
  assert.equal(await start("nightly"), nightlyUrl);
  await assertNoWebBundle("nightly");
  const replayed = await commandRaw("nightly", "space.create", { space: spaces.nightly, name: "Installer nightly" }, null, replayId);
  assert.equal(replayed.response.status, "ok");
  assert.equal(replayed.response.replayed, true);
  assert.deepEqual((await command("nightly", "space.read", { space: spaces.nightly })).names, ["Installer nightly"]);
  record("Upgrade drained the running native host, preserved data/port and replayed the exact saved command idempotently.");

  const updatedHash = digest(binary("nightly"));
  await install(values.initial, "downgrade", programs.nightly, 1);
  assert.equal(digest(binary("nightly")), updatedHash);

  const programMarker = join(programs.nightly, "installation.ini");
  const originalMarker = readFileSync(programMarker);
  try {
    writeFileSync(programMarker, "[Package]\r\nChannel=stable\r\n");
    await install(values.update, "foreign-program-identity", programs.nightly, 1);
    assert.equal(hosts.get("nightly").child.exitCode, null);
    assert.equal(digest(binary("nightly")), updatedHash);
  } finally {
    writeFileSync(programMarker, originalMarker);
  }

  const ownerPath = join(data.nightly, "zedone.sqlite.maintenance/owner.json");
  const owner = readFileSync(ownerPath);
  try {
    writeFileSync(ownerPath, "invalid");
    await install(values.update, "denied-update", programs.nightly, 1);
    await uninstall("nightly", "denied-uninstall", 1);
    assert.equal(digest(binary("nightly")), updatedHash);
    assert.equal(hosts.get("nightly").child.exitCode, null);
  } finally {
    writeFileSync(ownerPath, owner);
  }
  assert.equal(status("nightly").stopping, false);
  record("Downgrade and denied owner-control update/uninstall were refused without replacing files or killing the host.");

  await uninstall("nightly", "uninstall-running");
  await waitStopped("nightly");
  assert.equal(existsSync(binary("nightly")), false);
  assert.equal(status("stable").stopping, false);
  const retainedDb = digest(join(data.nightly, "zedone.sqlite"));
  assert.equal(digest(backupFile("nightly")), backupHashes.nightly);
  await install(values.initial, "downgrade-after-uninstall", programs.nightly, 1);
  await install(values.update, "reinstall", programs.nightly);
  assert.equal(digest(join(data.nightly, "zedone.sqlite")), retainedDb);
  assert.equal(await start("nightly"), nightlyUrl);
  assert.deepEqual((await command("nightly", "space.read", { space: spaces.nightly })).names, ["Installer nightly"]);
  assert.deepEqual((await command("stable", "space.read", { space: spaces.stable })).names, ["Installer stable"]);
  for (const name of Object.keys(channels)) {
    assert.equal(digest(backupFile(name)), backupHashes[name]);
  }
  record("Uninstall preserved database bytes and backups; reinstall restored the native binary and data intact.");

  const recoveryInstaller = values.recovery || values.update;
  await stop("nightly");
  rmSync(binary("nightly"));
  assert.equal(existsSync(binary("nightly")), false);
  const dbBeforeRecovery = digest(join(data.nightly, "zedone.sqlite"));
  await install(recoveryInstaller, "recovery-build", programs.nightly);
  assert.equal(existsSync(binary("nightly")), true);
  assert.equal(digest(join(data.nightly, "zedone.sqlite")), dbBeforeRecovery);
  assert.equal(await start("nightly"), nightlyUrl);
  await assertNoWebBundle("nightly");
  assert.deepEqual((await command("nightly", "space.read", { space: spaces.nightly })).names, ["Installer nightly"]);
  assert.equal(cli("nightly", "--control", "open").status, 0);
  assert.equal(digest(backupFile("nightly")), backupHashes.nightly);
  record(`Recovery build (${info("nightly").version}) repaired the missing binary while preserving all data and backups.`);
} catch (error) {
  failure = error;
  throw error;
} finally {
  const cleanupErrors = [];
  for (const name of Object.keys(channels)) {
    try {
      if (existsSync(binary(name))) {
        await stop(name);
        await uninstall(name, `cleanup-${name}`);
        assert.equal(existsSync(binary(name)), false);
      }
      if (existsSync(join(data[name], "host-namespace-v1"))) {
        assert.equal(sync(resolve(values.fixture), ["--cleanup-devices", data[name]]).status, 0, "OS secret cleanup failed");
      }
    } catch (error) {
      cleanupErrors.push(error);
    }
  }
  if (cleanupErrors.length) {
    throw new AggregateError(failure ? [failure, ...cleanupErrors] : cleanupErrors, "Installation verification and cleanup");
  }
  if (!failure) {
    assert.equal(existsSync(local), false);
    record("Test programs were uninstalled and data stayed in the selected test directories.");
  }
}
