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

export function pairingReadinessState({ phase, elapsedMs, marker, expectedRun, failed, metadata, process, namespace }) {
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
  };
}

export function observePairingReadiness(probes, now = Date.now) {
  const deadline = now() + 2000;
  return Object.fromEntries(["marker", "failed", "metadata", "process", "namespace"].map(name => {
    const remaining = deadline - now();
    return [name, remaining <= 0 ? undefined : probes[name](Math.min(500, remaining))];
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
