function probeState(result) {
  return { exit_code: Number.isSafeInteger(result?.exitCode) ? result.exitCode : null, interrupted: !!result?.signalCode };
}

function fileState(result, present) {
  const status = probeState(result);
  if (!result) return { ...status, state: "not_observed" };
  if (status.interrupted) return { ...status, state: "interrupted" };
  if (status.exit_code === 0) return { ...status, state: present(result.stdout?.toString() ?? "") };
  return { ...status, state: status.exit_code === 1 && result.stderr?.toString().includes("No such file or directory") ? "missing" : "unreadable" };
}

function processState(result) {
  const status = probeState(result);
  let state = "unavailable";
  if (!result) state = "not_observed";
  else if (status.interrupted) state = "interrupted";
  else if (status.exit_code === 0 && /^\d+(?:\s+\d+)*\s*$/.test(result.stdout?.toString() ?? "")) state = "running";
  else if (status.exit_code === 1 && !result.stdout?.length && !result.stderr?.length) state = "absent";
  return { ...status, state };
}

function startupState(startup, process) {
  let process_match = null;
  const file = fileState(startup, value => {
    const match = /^(\d+):(storage|bootstrap|namespace|host_start|listener_shutdown|load_identity|listener_start|publish)$/.exec(value);
    if (!match) return "invalid";
    const state = processState(process).state;
    if (state === "absent") process_match = false;
    if (state === "running") process_match = process.stdout.toString().trim().split(/\s+/).includes(match[1]);
    return match[2];
  });
  return { ...file, process_match };
}

export function pairingReadinessState({ phase, elapsedMs, marker, expectedRun, failed, metadata, process, namespace, startup }) {
  return {
    phase: ["initial", "restart"].includes(phase) ? phase : "unknown",
    elapsed_ms: Number.isSafeInteger(elapsedMs) && elapsedMs >= 0 ? elapsedMs : null,
    marker: fileState(marker, value => value === expectedRun ? "matched" : "mismatched"),
    failed: fileState(failed, () => "present"),
    metadata: fileState(metadata, value => {
      try { JSON.parse(value); return "json"; }
      catch { return "invalid_json"; }
    }),
    process: processState(process),
    namespace: fileState(namespace, () => "present"),
    startup: startupState(startup, process),
  };
}

export function observePairingReadiness(probes, now = Date.now) {
  const deadline = now() + 2000;
  return Object.fromEntries(["marker", "failed", "metadata", "process", "namespace", "startup"].map(name => {
    const remaining = deadline - now();
    return [name, remaining <= 0 || !probes[name] ? undefined : probes[name](Math.min(500, remaining))];
  }));
}

export async function withPairingReadinessDiagnostics(work, observe, report = console.error) {
  try { return await work(); }
  catch (error) {
    try { report("Android pairing readiness:", JSON.stringify(pairingReadinessState(await observe()))); }
    catch {
      try { report("Android pairing readiness:", '{"unavailable":true}'); }
      catch {}
    }
    throw error;
  }
}
