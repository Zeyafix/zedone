import {test, expect} from "bun:test";
import {pairingReadinessState, observePairingReadiness, withPairingReadinessDiagnostics} from "../scripts/pairing-readiness-diagnostics.mjs";

const probe = (stdout, exitCode = 0, stderr = "", signalCode = null) => ({stdout: Buffer.from(stdout), stderr: Buffer.from(stderr), exitCode, signalCode});
const absent = () => probe("", 1, "cat: fixture: No such file or directory");

test("readiness diagnostics distinguish process, marker and fixture states without exposing credentials", () => {
  const secret = "synthetic-private-key-pin-and-run-value";
  const state = pairingReadinessState({phase:"initial", elapsedMs:25000, expectedRun:secret, marker:probe(secret), failed:absent(), metadata:probe(JSON.stringify({pin:secret, key:secret, address:secret})), process:probe("123 456\n"), namespace:probe(secret)});
  expect(state).toEqual({phase:"initial", elapsed_ms:25000, marker:{exit_code:0, interrupted:false, state:"matched"}, failed:{exit_code:1, interrupted:false, state:"missing"}, metadata:{exit_code:0, interrupted:false, state:"json"}, process:{exit_code:0, interrupted:false, state:"running"}, namespace:{exit_code:0, interrupted:false, state:"present"}, startup:{exit_code:null, interrupted:false, state:"not_observed", process_match:null}});
  expect(JSON.stringify(state)).not.toContain(secret);
  expect(JSON.stringify(state)).not.toContain("123");
  const invalid = pairingReadinessState({phase:"restart", elapsedMs:1, expectedRun:"expected", marker:probe(secret), failed:probe(secret), metadata:probe(secret), process:probe("", 1)});
  expect(invalid.marker.state).toBe("mismatched");
  expect(invalid.failed.state).toBe("present");
  expect(invalid.metadata.state).toBe("invalid_json");
  expect(invalid.process.state).toBe("absent");
  expect(JSON.stringify(invalid)).not.toContain(secret);
});

test("interrupted or unavailable observations cannot look like a running app or missing fixture", () => {
  const interrupted = probe("private output", null, "private stderr", "SIGTERM");
  const state = pairingReadinessState({marker:interrupted, failed:{}, metadata:probe("", 1, "Permission denied: private path"), process:interrupted});
  expect(state.marker.state).toBe("interrupted");
  expect(state.failed.state).toBe("unreadable");
  expect(state.metadata.state).toBe("unreadable");
  expect(state.process.state).toBe("interrupted");
  expect(state.elapsed_ms).toBeNull();
  expect(JSON.stringify(state)).not.toContain("private");
  expect(pairingReadinessState({marker:probe("",127,"No such file or directory")}).marker.state).toBe("unreadable");
});

test("diagnostics do not run on success or retry a failed readiness check", async () => {
  let workCalls=0, observations=0, reports=0;
  const observe=async()=>{observations++;return {state:"observed"};};
  const report=()=>{reports++;};
  expect(await withPairingReadinessDiagnostics(async()=>{workCalls++;return "ready";},observe,report)).toBe("ready");
  expect([workCalls,observations,reports]).toEqual([1,0,0]);
  const original=new Error("original readiness failure");
  try {await withPairingReadinessDiagnostics(async()=>{workCalls++;throw original;},observe,report);throw new Error("Failure was swallowed");}
  catch(error){expect(error).toBe(original);}
  expect([workCalls,observations,reports]).toEqual([2,1,1]);
});

test("observer and reporter failures preserve the original failure and cannot leak their messages", async () => {
  const original=new Error("original readiness failure"),messages=[];
  try {await withPairingReadinessDiagnostics(async()=>{throw original;},async()=>{throw new Error("private observer content");},(...args)=>messages.push(args));}
  catch(error){expect(error).toBe(original);}
  expect(messages).toEqual([["Android pairing readiness:",'{"unavailable":true}']]);
  try {await withPairingReadinessDiagnostics(async()=>{throw original;},async()=>({safe:true}),()=>{throw new Error("private reporter content");});}
  catch(error){expect(error).toBe(original);}
});

test("failure reporting allows only classified fields even when an observer returns extra private data", async () => {
  const original=new Error("readiness failure"),secret="synthetic-sensitive-value",messages=[];
  try {await withPairingReadinessDiagnostics(async()=>{throw original;},async()=>({phase:secret,expectedRun:secret,marker:probe(secret),metadata:probe(secret),password:secret}),(...args)=>messages.push(args));}
  catch(error){expect(error).toBe(original);}
  expect(messages).toHaveLength(1);
  expect(JSON.stringify(messages)).not.toContain(secret);
  expect(JSON.parse(messages[0][1]).phase).toBe("unknown");
});

test("observation budgets stop probes after two seconds without retrying or extending readiness", () => {
  let time=0;const calls=[];
  const probes=Object.fromEntries(["marker","failed","metadata","process","namespace"].map(name=>[name,timeout=>{calls.push([name,timeout]);time+=name==="process"?200:600;return absent();}]));
  const state=observePairingReadiness(probes,()=>time);
  expect(calls).toEqual([["marker",500],["failed",500],["metadata",500],["process",200]]);
  expect(state.process.exitCode).toBe(1);
  expect(state.namespace).toBeUndefined();
  time=0;calls.length=0;probes.marker=timeout=>{calls.push(["marker",timeout]);time=2000;return absent();};
  const expired=observePairingReadiness(probes,()=>time);
  expect(calls).toEqual([["marker",500]]);
  expect([expired.failed,expired.metadata,expired.process]).toEqual([undefined,undefined,undefined]);
  expect(pairingReadinessState(expired).failed.state).toBe("not_observed");
  expect(pairingReadinessState(expired).process.state).toBe("not_observed");
});

test("metadata arriving during diagnostics cannot turn the original readiness timeout into success", async () => {
  const original=new Error("readiness deadline reached"),messages=[];
  try {await withPairingReadinessDiagnostics(async()=>{throw original;},async()=>({phase:"initial",elapsedMs:25001,metadata:probe('{"pin":"synthetic-sensitive-pin"}')}),(...args)=>messages.push(args));throw new Error("Late metadata bypassed the deadline");}
  catch(error){expect(error).toBe(original);}
  expect(JSON.parse(messages[0][1]).metadata.state).toBe("json");
  expect(JSON.stringify(messages)).not.toContain("synthetic-sensitive-pin");
});

test("startup stages distinguish the current process from an old launch without reporting process IDs", () => {
  const classify = (startup, process) => pairingReadinessState({startup, process}).startup;
  expect(classify(probe('123:host_start'),probe('123\n'))).toEqual({exit_code:0,interrupted:false,state:'host_start',process_match:true});
  expect(classify(probe('123:load_identity'),probe('456\n')).process_match).toBe(false);
  expect(classify(probe('123:storage'),probe('',1)).process_match).toBe(false);
  expect(classify(probe('123:namespace'),probe('',null,'','SIGTERM')).process_match).toBeNull();
  for (const privateValue of ['synthetic-private-content','123:private-stage','123:host_start\nprivate']) {
    const state=classify(probe(privateValue),probe('123\n'));
    expect(state.state).toBe('invalid');
    expect(JSON.stringify(state)).not.toContain(privateValue);
    expect(JSON.stringify(state)).not.toContain('123');
  }
  expect(classify(absent(),probe('123\n')).state).toBe('missing');
});

test("the startup probe shares the existing two second diagnostic budget", () => {
  let time=0;const calls=[];
  const names=['marker','failed','metadata','process','namespace','startup'];
  const probes=Object.fromEntries(names.map(name=>[name,timeout=>{calls.push([name,timeout]);time+=350;return absent();}]));
  const state=observePairingReadiness(probes,()=>time);
  expect(calls.at(-1)).toEqual(['startup',250]);
  expect(state.startup.exitCode).toBe(1);
  time=0;calls.length=0;probes.namespace=timeout=>{calls.push(['namespace',timeout]);time=2000;return absent();};
  expect(observePairingReadiness(probes,()=>time).startup).toBeUndefined();
  expect(calls.some(([name])=>name==='startup')).toBe(false);
});
