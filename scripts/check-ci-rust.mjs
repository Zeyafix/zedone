import assert from 'node:assert/strict';
import { mkdtemp, writeFile, readFile, rm } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { resolve, dirname, basename } from 'node:path';

const root = resolve(import.meta.dir, '..');

export async function checkCiRust() {
const version = (await Bun.file(resolve(root, 'scripts/environment-versions.json')).json()).rust;
const host = Bun.YAML.parse(await Bun.file(resolve(root, '.github/actions/prepare-host-check/action.yml')).text()).runs.steps;
const android = Bun.YAML.parse(await Bun.file(resolve(root, '.github/workflows/android-environment.yml')).text()).jobs['android-checks'].steps;
const script = './scripts/prepare-ci-rust.ps1';
assert.ok(host[0].run.indexOf(script) > host[0].run.indexOf("throw 'Rust installation failed.'"));
const prepare = android.findIndex(step => step.run === script);
assert.ok(prepare > android.findIndex(step => step.name === 'Verify SDK identity and install pinned Rust targets'));
assert.ok(prepare < android.findIndex(step => step.uses?.startsWith('Swatinem/rust-cache@')));
assert.equal(android[prepare].shell, 'pwsh');
assert.equal(android[prepare].if, undefined);
const directory = await mkdtemp(resolve(tmpdir(), 'zedone-ci-rust-'));
try {
  const cases = [];
  for (const target of ['x86_64-pc-windows-msvc', 'x86_64-unknown-linux-gnu']) {
    const pinned = `${version}-${target}`, extra = `stable-${target}`;
    for (const mode of ['valid', 'already-pinned', 'local', 'self-hosted', 'compiler-failure', 'missing-host', 'wrong-release', 'missing-pin', 'list-failure', 'invalid-list', 'default-failure', 'active-failure', 'wrong-active', 'uninstall-failure', 'stale-list']) {
      cases.push({
        target, mode, pinned, extra,
        githubActions: mode === 'local' ? '' : 'true',
        runnerEnvironment: mode === 'self-hosted' ? 'self-hosted' : 'github-hosted',
        state: {
          mode, host: target, active: mode === 'already-pinned' ? pinned : extra,
          version: mode === 'wrong-release' ? '0.0.0' : version,
          installed: mode === 'missing-pin' ? [extra] : mode === 'already-pinned' ? [pinned] : [pinned, mode === 'invalid-list' ? '/unexpected/path' : extra],
        },
      });
    }
  }
  const casesFile = resolve(directory, 'cases.json');
  const resultsFile = resolve(directory, 'results.json');
  const wrapper = resolve(directory, 'fixture.ps1');
  await writeFile(casesFile, JSON.stringify(cases));
  await writeFile(wrapper, `
$ErrorActionPreference = 'Stop'
$cases = Get-Content -Raw $env:RUST_CASES | ConvertFrom-Json
$results = [System.Collections.Generic.List[object]]::new()
function rustc {
    $global:rustFixtureCalls.Add("rustc $args")
    $global:LASTEXITCODE = if ($global:rustFixtureState.mode -eq 'compiler-failure') { 23 } else { 0 }
    "release: $($global:rustFixtureState.version)"
    if ($global:rustFixtureState.mode -ne 'missing-host') { "host: $($global:rustFixtureState.host)" }
}
function rustup {
    $global:rustFixtureCalls.Add("rustup $args")
    $global:LASTEXITCODE = 0
    if ($args[0] -eq 'default') {
        if ($global:rustFixtureState.mode -eq 'default-failure') { $global:LASTEXITCODE = 23; return }
        $global:rustFixtureState.active = $args[1]
    } elseif ($args[0] -eq 'show') {
        if ($global:rustFixtureState.mode -eq 'active-failure') { $global:LASTEXITCODE = 23; return }
        if ($global:rustFixtureState.mode -eq 'wrong-active') { 'unexpected-override (environment override)' } else { "$($global:rustFixtureState.active) (default)" }
    } elseif ($args[1] -eq 'list') {
        if ($global:rustFixtureState.mode -eq 'list-failure') { $global:LASTEXITCODE = 23; return }
        foreach ($name in $global:rustFixtureState.installed) { "$name (default)" }
        if ($global:rustFixtureState.active -cnotin $global:rustFixtureState.installed) { $global:rustFixtureState.installed += $global:rustFixtureState.active }
    } else {
        if ($global:rustFixtureState.mode -eq 'uninstall-failure') { $global:LASTEXITCODE = 23; return }
        $removed = $args[2]
        if ($global:rustFixtureState.mode -ne 'stale-list') { $global:rustFixtureState.installed = @($global:rustFixtureState.installed | Where-Object { $_ -cne $removed }) }
    }
}
foreach ($item in $cases) {
    $global:rustFixtureState = $item.state
    $global:rustFixtureCalls = [System.Collections.Generic.List[string]]::new()
    $env:GITHUB_ACTIONS = $item.githubActions
    $env:RUNNER_ENVIRONMENT = $item.runnerEnvironment
    $failed = $false
    $stdout = ''
    try {
        $output = & $env:RUST_PREPARE
        $stdout = ($output | Out-String)
    } catch {
        $failed = $true
    }
    $results.Add(@{
        failed = $failed
        stdout = $stdout
        calls = @($global:rustFixtureCalls)
        state = @{ active = $global:rustFixtureState.active; installed = @($global:rustFixtureState.installed) }
    })
}
ConvertTo-Json -Depth 6 -InputObject @($results) | Set-Content $env:RUST_RESULTS
`);
  const result = Bun.spawnSync(['pwsh', '-NoProfile', '-NonInteractive', '-File', wrapper], {
    env: {
      ...process.env,
      RUST_CASES: casesFile,
      RUST_RESULTS: resultsFile,
      RUST_PREPARE: resolve(root, script),
      XDG_CACHE_HOME: directory,
      XDG_CONFIG_HOME: directory,
      XDG_DATA_HOME: directory,
      POWERSHELL_UPDATECHECK: 'Off',
      POWERSHELL_TELEMETRY_OPTOUT: '1',
    },
    stdin: 'ignore', stdout: 'pipe', stderr: 'pipe', timeout: 30000,
  });
  assert.ok(!result.signalCode, 'CI Rust batch interrupted');
  assert.equal(result.exitCode, 0, result.stderr.toString());
  const results = JSON.parse(await readFile(resultsFile, 'utf8'));
  assert.equal(results.length, cases.length);
  for (let index = 0; index < cases.length; index++) {
    const { target, mode, pinned, extra } = cases[index];
    const outcome = results[index];
    assert.equal(!outcome.failed, ['valid', 'already-pinned'].includes(mode), `${target}/${mode}`);
    const calls = outcome.calls;
    const uninstalls = calls.filter(call => call.startsWith('rustup toolchain uninstall'));
    assert.deepEqual(uninstalls, ['valid', 'uninstall-failure', 'stale-list'].includes(mode) ? [`rustup toolchain uninstall ${extra}`] : []);
    if (['local', 'self-hosted'].includes(mode)) assert.deepEqual(calls, []);
    else assert.equal(calls[0], `rustc +${version} -vV`);
    if (['valid', 'already-pinned'].includes(mode)) {
      assert.equal(outcome.state.active, pinned);
      assert.deepEqual(outcome.state.installed, [pinned], 'Read-only inventory must not silently reinstall the removed active compiler');
      assert.ok(calls.indexOf(`rustup default ${pinned}`) < calls.lastIndexOf('rustup toolchain list'));
    }
    if (mode === 'valid') assert.match(outcome.stdout, new RegExp(`Rust cache toolchain: ${pinned}`));
  }
} finally {
  assert.equal(dirname(directory), resolve(tmpdir())); assert.ok(basename(directory).startsWith('zedone-ci-rust-'));
  await rm(directory, { recursive: true });
}
console.log('CI Rust: pinned-only Windows/Linux inventory/default, no active compiler reinstallation, local/self-hosted refusal and identity/list/default/active/uninstall/postcondition failures passed.');
}

if (import.meta.main) {
  await checkCiRust();
}
