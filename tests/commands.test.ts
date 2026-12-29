import { test, expect, spyOn } from "bun:test";
import { CommandClient, prepare, requestByteLimit, newSpaceId, newColumnId, newCardId, newTagId, newUploadId, newAccessCredential, newInvitation, httpTransport, ipcTransport, webIntentionStore, type Response, type IntentionStore, type Transport } from "../client/commands";
import { createHash } from "node:crypto";
import validateResponse from "../api/validate-response.js";

function fixture() {
  const values = new Map<string, string>();
  const storage = {
    get length() { return values.size; },
    key(index: number) { return [...values.keys()][index] ?? null; },
    getItem(key: string) { return values.get(key) ?? null; },
    setItem(key: string, value: string) { values.set(key, value); },
    removeItem(key: string) { values.delete(key); },
  };
  return { values, storage, store: webIntentionStore(storage, "test") };
}
const parameters = { subject: "1".repeat(32) };
const fastClient = (store: IntentionStore, transport: Transport) => new CommandClient(store, transport, { retryDelays: [0, 0, 0] });

test("space transfer retains large import intentions and validates operation-specific replies", async () => {
  const {store,storage}=fixture();
  const archive="00".repeat(2*1024*1024), subject="2".repeat(32), space=newSpaceId();
  const id=await prepare(subject,"space.import",{archive},store);
  const original=(await store.load(id))!.body;
  expect(original.length).toBeGreaterThan(65536);
  const sent:string[]=[];
  const transport=ipcTransport(async(_,args)=>{
    sent.push((args.invocation as {request:string}).request);
    if(sent.length===1)throw new Error("lost reply");
    return JSON.stringify({status:"ok",replayed:true,result:{space}});
  },async()=>({subject,key:"approved"}));
  expect((await fastClient(webIntentionStore(storage,"test"),transport).deliver(id)).status).toBe("completed");
  expect(sent).toEqual([original,original]);
  expect(validateResponse({status:"ok",replayed:false,result:{archive}},"space.export")).toBe(true);
  for(const invalid of ["", "a", "abc", "GG", "00\n", archive+"0", archive+"gg", archive+"\n"]) {
    expect(validateResponse({status:"ok",replayed:false,result:{archive:invalid}},"space.export")).toBe(false);
  }
  expect(validateResponse({status:"ok",replayed:false,result:{archive}},"space.import")).toBe(false);
  expect(validateResponse({status:"ok",replayed:false,result:{space}},"space.export")).toBe(false);
  await expect(prepare(subject,"space.create",{space,name:archive},store)).rejects.toThrow("invalid_request");
});

test("a slow staged import can confirm on its first attempt", async () => {
  const { store } = fixture();
  const space = newSpaceId();
  const id = await prepare("2".repeat(32), "space.import", {
    upload: { upload: newUploadId(), bytes: 101_261_932, sha256: "3".repeat(64) },
  }, store);
  const response: Response = { status: "ok", replayed: false, result: { space } };
  let attempts = 0;
  const client = fastClient(store, async () => {
    attempts++;
    return response;
  });

  const timeout = spyOn(globalThis, "setTimeout");
  try {
    expect(await client.deliver(id)).toEqual({ status: "completed", response });
    expect(attempts).toBe(1);
    expect(timeout.mock.calls.map(([, delay]) => delay)).toEqual([60_000]);
    expect(await store.load(id)).toBeUndefined();
  } finally {
    timeout.mockRestore();
  }
});

test.each([
  ["space.trash", "trashed"],
  ["space.restore", "active"],
] as const)("%s waits for the extended reply before retrying", async (operation, state) => {
  const { store } = fixture();
  const space = newSpaceId();
  const id = await prepare("2".repeat(32), operation, { space, expected: Array(32).fill(1) }, store);
  const response: Response = {
    status: "ok", replayed: false,
    result: { space, names: ["Board"], state, deletion_groups: [], empty: true, version: Array(32).fill(2) },
  };
  const timeout = spyOn(globalThis, "setTimeout");
  try {
    expect(await fastClient(store, async () => response).deliver(id)).toEqual({ status: "completed", response });
    expect(timeout.mock.calls.map(([, delay]) => delay)).toEqual([60_000]);
    expect(await store.load(id)).toBeUndefined();
  } finally {
    timeout.mockRestore();
  }
});

test("card history waits for a cold document before retrying", async () => {
  const { store } = fixture();
  const space = newSpaceId(), card = newCardId();
  const id = await prepare("2".repeat(32), "card.history", { space, card, after: null, limit: 100, expected: null }, store);
  const response: Response = { status: "ok", replayed: false, result: { space, card, versions: [], next: null, version: Array(32).fill(2) } };
  const timeout = spyOn(globalThis, "setTimeout");
  try {
    expect(await fastClient(store, async () => response).deliver(id)).toEqual({ status: "completed", response });
    expect(timeout.mock.calls.map(([, delay]) => delay)).toEqual([60_000]);
    expect(await store.load(id)).toBeUndefined();
  } finally {
    timeout.mockRestore();
  }
});

test("invitation codes stay outside intentions and snapshots with operation-specific validation", async () => {
  expect(Array.from(createHash("sha256").update("zedone/invitation-code/v1\0").update(Buffer.alloc(32,0x11)).digest())).toEqual([160,43,110,0,83,115,85,137,83,155,78,186,49,97,211,197,156,4,80,67,192,21,58,56,239,144,188,212,105,92,114,175]);
  const {invitation, code, verifier}=await newInvitation();
  expect(invitation).toMatch(/^[a-f0-9]{32}$/);
  expect(code).toMatch(/^[a-f0-9]{64}$/);
  expect(verifier).toEqual(Array.from(createHash("sha256").update("zedone/invitation-code/v1\0").update(Buffer.from(code,"hex")).digest()));
  expect(verifier).not.toEqual(Array.from(createHash("sha256").update("zedone/access-key/v1\0").update(Buffer.from(code,"hex")).digest()));
  const next=await newInvitation(); expect(next.invitation).not.toBe(invitation); expect(next.code).not.toBe(code);
  const {store, values}=fixture();
  const id=await prepare("2".repeat(32),"invitation.create",{invitation,verifier},store);
  const original=(await store.load(id))!.body; expect([...values.values()].join("")).not.toContain(code);
  const result={invitation,created_at_unix_ms:100,expires_at_unix_ms:600100,status:"open" as const,version:Array(32).fill(1)};
  const response:Response={status:"ok",replayed:true,result};
  expect(validateResponse(response,"invitation.create")).toBe(true);
  expect(validateResponse(response,"access.issue")).toBe(false);
  expect(validateResponse({...response,result:{...result,verifier}},"invitation.inspect")).toBe(false);
  expect(validateResponse({...response,result:{...result,code}},"invitation.inspect")).toBe(false);
  expect(validateResponse({...response,result:{...result,status:"confirmed"}},"invitation.inspect")).toBe(false);
  expect(validateResponse({...response,result:{entries:Array(51).fill(result),next:null}},"invitation.list")).toBe(false);
  verifier[0]^=255;
  const sent:string[]=[];
  const transport=ipcTransport(async(_,args)=>{sent.push((args.invocation as {request:string}).request);if(sent.length===1)throw new Error("lost reply");return JSON.stringify(response);},async()=>({subject:"2".repeat(32),key:"approved"}));
  expect((await fastClient(store,transport).deliver(id)).status).toBe("completed");
  expect(sent).toEqual([original,original]);
});

test("recipient registration retains the secret outside intentions and uses the Rust verifier format", async () => {
  const { credential, verifier } = await newAccessCredential();
  expect(credential.subject).toMatch(/^[a-f0-9]{32}$/);
  expect(credential.key).toMatch(/^[a-f0-9]{64}$/);
  const expected = createHash("sha256").update("zedone/access-key/v1\0").update(Buffer.from(credential.key,"hex")).digest();
  expect(verifier).toEqual(Array.from(expected));
  const another = await newAccessCredential();
  expect(another.credential.subject).not.toBe(credential.subject);
  expect(another.credential.key).not.toBe(credential.key);
  const { store, values, storage } = fixture();
  const params = { subject: credential.subject, verifier, scope: { kind: "spaces" as const, spaces: { [newSpaceId()]: "read" as const } }, expires_at_unix_ms: null };
  const id = await prepare("2".repeat(32),"access.issue",params,store);
  const saved = (await store.load(id))!.body;
  expect([...values.values()].join("")).not.toContain(credential.key);
  verifier[0] = verifier[0] ^ 255;
  const result = { subject: credential.subject,scope:params.scope,expires_at_unix_ms:null,revoked:false,version:Array(32).fill(1) };
  const response: Response = {status:"ok",replayed:true,result};
  const sent:string[]=[];
  const transport = ipcTransport(async(_,args) => {
    sent.push((args.invocation as {request:string}).request);
    if (sent.length===1) throw new Error("lost reply");
    return JSON.stringify(response);
  },async()=>({subject:"2".repeat(32),key:"approved"}));
  expect((await fastClient(webIntentionStore(storage,"test"),transport).deliver(id)).status).toBe("completed");
  expect(sent).toEqual([saved,saved]);
});

test("access replacement keeps its original version and lists reject malformed or leaked registration fields", async () => {
  const {store}=fixture();
  const params={subject:"1".repeat(32),verifier:Array(32).fill(2),scope:{kind:"administration" as const},expires_at_unix_ms:null,expected:Array(32).fill(7)};
  const id=await prepare("2".repeat(32),"access.replace",params,store);
  params.expected[0]=9;
  const denied=fastClient(store,async()=>({status:"error",error:{code:"stale_state"}}));
  expect((await denied.deliver(id)).status).toBe("pending");
  expect(JSON.parse((await store.load(id))!.body).parameters.expected[0]).toBe(7);
  const entry={subject:params.subject,scope:params.scope,expires_at_unix_ms:null,revoked:true,version:Array(32).fill(1)};
  const reply={status:"ok",replayed:false,result:{entries:[entry],next:null}};
  expect(validateResponse(reply,"access.list")).toBe(true);
  expect(validateResponse(reply,"access.issue")).toBe(false);
  expect(validateResponse({...reply,result:{entries:[{...entry,verifier:Array(32).fill(2)}],next:null}},"access.list")).toBe(false);
  expect(validateResponse({...reply,result:{entries:[{...entry,key:"secret"}],next:null}},"access.list")).toBe(false);
  expect(validateResponse({...reply,result:{entries:Array(51).fill(entry),next:null}},"access.list")).toBe(false);
  expect(validateResponse({...reply,result:{entries:[{...entry,version:Array(31).fill(1)}],next:null}},"access.list")).toBe(false);
});

test("column group previews are validated and retries retain the confirmed scope version", async () => {
  const {store,storage}=fixture();
  const space=newSpaceId(),column=newColumnId(),subject="2".repeat(32);
  const params={space,column,expected:Array(32).fill(7)};
  const id=await prepare(subject,"column.trash",params,store);
  const original=(await store.load(id))!.body;
  params.expected[0]=8;
  const denied=fastClient(store,async()=>({status:"error",error:{code:"stale_state"}}));
  expect((await denied.deliver(id)).status).toBe("pending");
  const card={space,card:newCardId(),titles:["Task"],descriptions:["Saved"],columns:[column],positions:[0],completed:[true],tags:[],state:"trashed" as const,deletion_groups:[`trash:${subject}:${"3".repeat(32)}`],version:Array(32).fill(9)};
  const result={space,column,names:["Column"],positions:[0],empty:false,state:"trashed" as const,deletion_groups:card.deletion_groups,contents:[card],version:Array(32).fill(10)};
  const reply:Response={status:"ok",replayed:true,result};
  expect(validateResponse(reply,"column.trash")).toBe(true);
  expect(validateResponse({...reply,result:{...result,contents:[{...card,completed:["true"]}]}},"column.trash")).toBe(false);
  expect(validateResponse({...reply,result:{...result,contents:[{...card,extra:true}]}},"column.read")).toBe(false);
  const sent:string[]=[];
  const transport=ipcTransport(async(_,args)=>{sent.push((args.invocation as {request:string}).request);if(sent.length===1)throw new Error("lost reply");return JSON.stringify(reply);},async()=>({subject,key:"approved"}));
  expect((await fastClient(webIntentionStore(storage,"test"),transport).deliver(id)).status).toBe("completed");
  expect(sent).toEqual([original,original]);
  expect(JSON.parse(original).parameters.expected[0]).toBe(7);
});

test("search keeps its original query and scope on retry and validates nested results", async () => {
  const { store } = fixture();
  const space = newSpaceId(), card = newCardId();
  const params = { query: " Café Straße % ", scope: { kind: "space" as const, space } };
  const id = await prepare("2".repeat(32), "card.search", params, store);
  const saved = (await store.load(id))!.body;
  params.query = "";
  const result = { spaces: [{ space: {space,names:["Board"],state:"active",deletion_groups:[],empty:false,version:Array(32).fill(1)}, hits: [{card:{space,card,columns:[newColumnId()],positions:[0],titles:["Café Straße %"],descriptions:[""],completed:[true],tags:[],state:"active",deletion_groups:[],version:Array(32).fill(2)},placement_conflict:false}]}] };
  const response = {status:"ok",replayed:true,result};
  expect(validateResponse(response,"card.search")).toBe(true);
  expect(validateResponse(response,"card.list")).toBe(false);
  expect(validateResponse({...response,result:{spaces:[{...result.spaces[0],hits:[{...result.spaces[0].hits[0],placement_conflict:"false"}]}]}},"card.search")).toBe(false);
  const sent: string[] = [];
  const transport = ipcTransport(async (_, args) => {
    sent.push((args.invocation as {request:string}).request);
    if (sent.length===1) throw new Error("lost reply");
    return JSON.stringify(response);
  }, async () => ({subject: "2".repeat(32), key: "approved"}));
  expect((await fastClient(store,transport).deliver(id)).status).toBe("completed");
  expect(sent).toEqual([saved,saved]);
  expect(JSON.parse(saved).parameters.query).toBe(" Café Straße % ");
  expect(JSON.parse(saved).parameters.scope).toEqual({kind:"space",space});
});

test("tag intentions retain spelling, identities, explicit removal and both original versions", async () => {
  const tag=newTagId(),space=newSpaceId(),card=newCardId();
  expect(tag).toMatch(/^[a-f0-9]{32}$/);expect(newTagId()).not.toBe(tag);
  const actions = [
    ["tag.create",{space,tag,name:" Café Все Всё 😀 "}],
    ["tag.rename",{space,tag,name:"Новое",expected:Array(32).fill(7)}],
    ["tag.delete",{space,tag,expected:Array(32).fill(7)}],
    ["tag.resolve_deletion",{space,tag,keep:false,expected:Array(32).fill(7)}],
    ["tag.resolve_deletion",{space,tag,keep:true,expected:Array(32).fill(7)}],
    ["card.set_tag",{space,tag,card,present:false,expected:Array(32).fill(7),expected_tag:Array(32).fill(8)}],
  ] as const;
  for(const [operation,params] of actions) {
    const {store,storage}=fixture();
    const id=await prepare("2".repeat(32),operation,params,store);
    const saved=(await store.load(id))!.body;
    expect((await fastClient(store,async()=>({status:"error",error:{code:"stale_state"}})).deliver(id)).status).toBe("pending");
    const result=operation==="card.set_tag"
      ? {space,card,columns:[newColumnId()],positions:[0],titles:["Task"],descriptions:[""],completed:[false],tags:[],state:"active" as const,deletion_groups:[],version:Array(32).fill(9)}
      : {space,tag,names:["Новое"],state:operation==="tag.delete" ? "deleted" as const : "active" as const,version:Array(32).fill(9)};
    const response:Response={status:"ok",replayed:true,result};
    expect(validateResponse(response,operation)).toBe(true);
    expect(validateResponse({...response,result:{...result,extra:true}},operation)).toBe(false);
    expect(validateResponse(response,"tag.list")).toBe(false);
    const sent:string[]=[];
    const transport=ipcTransport(async(_,args)=>{sent.push((args.invocation as {request:string}).request);if(sent.length===1)throw new Error("lost reply");return JSON.stringify(response);},async()=>({subject:"2".repeat(32),key:"approved"}));
    expect((await fastClient(webIntentionStore(storage,"test"),transport).deliver(id)).status).toBe("completed");
    expect(sent).toEqual([saved,saved]);expect(JSON.parse(saved).parameters).toEqual(params);
    if(operation==="card.set_tag") {expect(JSON.parse(saved).parameters.present).toBe(false);expect(JSON.parse(saved).parameters.expected_tag[0]).toBe(8);}
  }
});
const success: Response = { status: "ok", replayed: true, result: {
  subject: parameters.subject, scope: { kind: "administration" }, expires_at_unix_ms: null, revoked: true, version: Array(32).fill(1),
} };

test("card edit retains its original text and version after denial and restart; validation includes paired history", async () => {
  const {store, storage}=fixture();
  const card=newCardId(),space=newSpaceId(),column=newColumnId();
  expect(card).toMatch(/^[a-f0-9]{32}$/);expect(newCardId()).not.toBe(card);
  const params={space,card,title:"Ёж 😀",description:"<b>raw</b>",expected:Array(32).fill(7)};
  const id=await prepare("2".repeat(32),"card.edit",params,store);
  const saved=(await store.load(id))!.body;
  params.title="later input";params.expected[0]=8;
  const response: Response={status:"error",error:{code:"stale_state"}};
  expect((await fastClient(store,async()=>response).deliver(id)).status).toBe("pending");
  const restarted=webIntentionStore(storage,"test");expect((await restarted.load(id))!.body).toBe(saved);
  const result={space,card,titles:["Ёж 😀"],descriptions:["<b>raw</b>"],columns:[column],positions:[0],completed:[false],tags:[],state:"active" as const,deletion_groups:[],version:Array(32).fill(9)};
  const completed: Response={status:"ok",replayed:true,result};
  expect(validateResponse(completed,"card.edit")).toBe(true);
  expect(validateResponse(completed,"column.rename")).toBe(false);
  expect(validateResponse({...completed,result:{cards:[result]}},"card.list")).toBe(true);
  const history={space,card,versions:[{id:"version",subject:"2".repeat(32),sequence:1,title:"Ёж 😀",description:"<b>raw</b>"}],next:null,version:Array(32).fill(9)};
  expect(validateResponse({...completed,result:history},"card.history")).toBe(true);
  expect(validateResponse({...completed,result:{...history,versions:[{...history.versions[0],description:42}]}},"card.history")).toBe(false);
  expect(validateResponse({...completed,result:{...result,completed:["false"]}},"card.edit")).toBe(false);
  expect((await fastClient(restarted,async intention=>{expect(intention.body).toBe(saved);return completed;}).deliver(id)).status).toBe("completed");
  expect(JSON.parse(saved).parameters.title).toBe("Ёж 😀");expect(JSON.parse(saved).parameters.expected[0]).toBe(7);
});

test("completion retries preserve the explicit value and original version after stale state and restart", async () => {
  for (const completed of [true, false]) {
    const { store, storage } = fixture();
    const params = { space: newSpaceId(), card: newCardId(), completed, expected: Array(32).fill(7) };
    const id = await prepare("2".repeat(32), "card.set_completed", params, store);
    const saved = (await store.load(id))!.body;
    params.completed = !completed; params.expected[0] = 8;
    let calls = 0;
    expect((await fastClient(store, async () => { calls++; return {status:"error",error:{code:"stale_state"}}; }).deliver(id)).status).toBe("pending");
    expect(calls).toBe(1);
    const reopened = webIntentionStore(storage, "test");
    const response: Response = {status:"ok",replayed:true,result:{
      space: params.space, card: params.card, titles:["Task"], descriptions:[""],
      columns:[newColumnId()], positions:[0], completed:[completed], tags:[],
      state:"active", deletion_groups:[], version:Array(32).fill(9),
    }};
    const sent: string[] = [];
    const transport = ipcTransport(async (_, args) => {
      sent.push((args.invocation as {request:string}).request);
      if (sent.length === 1) throw new Error("lost reply");
      return JSON.stringify(response);
    }, async () => ({subject:"2".repeat(32),key:"approved"}));
    expect((await fastClient(reopened, transport).deliver(id)).status).toBe("completed");
    expect(sent).toEqual([saved, saved]);
    expect(JSON.parse(saved).parameters).toEqual({...params, completed, expected:Array(32).fill(7)});
    expect(await reopened.load(id)).toBeUndefined();
  }
});

test("column intentions preserve their parent, ID and original version across restart and verify their own result", async () => {
  const {store, storage}=fixture();
  const space=newSpaceId(), column=newColumnId();
  expect(column).toMatch(/^[a-f0-9]{32}$/); expect(newColumnId()).not.toBe(column);
  const parameters={space,column,expected:Array(32).fill(7)};
  const id=await prepare("2".repeat(32),"column.trash",parameters,store);
  const saved=(await store.load(id))!.body;
  parameters.expected[0]=8;
  const restarted=webIntentionStore(storage,"test");
  const wrong: Response={status:"ok",replayed:true,result:{space,names:["Board"],state:"trashed",deletion_groups:[],empty:true,version:Array(32).fill(9)}};
  expect(validateResponse(wrong,"column.trash")).toBe(false);
  expect((await fastClient(restarted,async()=>wrong).deliver(id)).status).toBe("pending");
  const result={space,column,names:["Ёж 😀"],positions:[0],state:"trashed" as const,deletion_groups:["original group"],empty:true,version:Array(32).fill(9)};
  const response: Response={status:"ok",replayed:true,result};
  expect(validateResponse(response,"column.trash")).toBe(true);
  expect(validateResponse(response,"column.list")).toBe(false);
  expect(validateResponse({...response,result:{columns:[result]}},"column.list")).toBe(true);
  expect(validateResponse({...response,result:{...result,positions:["0"]}},"column.trash")).toBe(false);
  expect(validateResponse({...response,result:{...result,owner:true}},"column.trash")).toBe(false);
  expect((await fastClient(restarted,async intention=>{expect(intention.body).toBe(saved);return response;}).deliver(id)).status).toBe("completed");
  expect(JSON.parse(saved).parameters.expected[0]).toBe(7);
});

test("space creation preserves its target and exact Unicode name across lost replies and client restart", async () => {
  const {store, storage, values}=fixture();
  const space=newSpaceId();
  expect(space).toMatch(/^[a-f0-9]{32}$/);expect(newSpaceId()).not.toBe(space);
  const params={space,name:"Ёж 空間 😀\nnotes"};
  const id=await prepare("2".repeat(32),"space.create",params,store);
  const saved=(await store.load(id))!.body;
  params.name="Unsent later input";
  const sent: string[]=[];
  expect((await fastClient(store,async intention=>{sent.push(intention.body);throw new Error("lost response");}).deliver(id)).status).toBe("pending");
  const restored=webIntentionStore(storage,"test");
  expect((await restored.load(id))!.body).toBe(saved);
  const response: Response={status:"ok",replayed:true,result:{space,names:["Ёж 空間 😀\nnotes"],state:"active",deletion_groups:[],empty:true,version:Array(32).fill(9)}};
  const client=fastClient(restored,ipcTransport(async (_,args)=>{
    sent.push((args.invocation as {request:string}).request);
    return JSON.stringify(response);
  },async()=>({subject:"2".repeat(32),key:"approved"})));
  expect((await client.deliver(id)).status).toBe("completed");
  expect(sent).toHaveLength(4);expect(sent.every(body=>body===saved)).toBe(true);
  expect(JSON.parse(saved).parameters.space).toBe(space);
  expect(JSON.parse(saved).parameters.name).toBe("Ёж 空間 😀\nnotes");
  expect([...values.values()].join()).not.toContain("approved");
});

test("a valid response for another operation cannot confirm a space creation", async () => {
  const {store}=fixture();
  const space=newSpaceId();
  const id=await prepare("2".repeat(32),"space.create",{space,name:"One"},store);
  expect(validateResponse(success,"access.inspect")).toBe(true);
  expect(validateResponse(success,"space.create")).toBe(false);
  expect((await fastClient(store,async()=>success).deliver(id)).status).toBe("pending");
  expect(await store.load(id)).toBeDefined();
  const response: Response={status:"ok",replayed:true,result:{space,names:["One"],state:"active",deletion_groups:[],empty:true,version:Array(32).fill(1)}};
  expect(validateResponse(response,"space.create")).toBe(true);
  expect(validateResponse(response,"space.list")).toBe(false);
  expect(validateResponse({...response,result:{spaces:[response.result]}},"space.list")).toBe(true);
  expect(validateResponse({...response,result:{...response.result,state:"deleted"}},"space.create")).toBe(false);
  expect(validateResponse({...response,result:{...response.result,owner:true}},"space.create")).toBe(false);
  expect((await fastClient(store,async()=>response).deliver(id)).status).toBe("completed");
});

test("combined administration and exact spaces use the Rust-derived validator and normal delivery", async () => {
  const response: Response = { ...success, result: { ...success.result,
    scope: { kind: "administration_and_spaces", spaces: { a: "read_write", b: "read" } },
  } };
  expect(validateResponse(response)).toBe(true);
  for (const scope of [
    {kind:"administration_and_spaces"},
    {kind:"administration_and_spaces",spaces:{a:"owner"}},
    {kind:"administration_and_spaces",spaces:{a:"read"},create_spaces:true},
    {kind:"administration",spaces:{a:"read_write"}},
  ]) expect(validateResponse({...response, result:{...response.result,scope}})).toBe(false);
  const { store } = fixture();
  const id = await prepare("2".repeat(32), "access.inspect", parameters, store);
  expect((await fastClient(store, async () => response).deliver(id)).status).toBe("completed");
  expect(await store.list()).toEqual([]);
});

test("fresh cryptographic intentions preserve Unicode, original versions, and independent IDs", async () => {
  const { store } = fixture();
  const params = { subject: "空間", expected: Array(32).fill(7) };
  const id = await prepare("2".repeat(32), "access.revoke", params, store);
  const other = await prepare("2".repeat(32), "access.revoke", params, store);
  expect(id).toMatch(/^[a-f0-9]{32}$/); expect(id).not.toBe(other);
  params.expected[0] = 9;
  const saved = (await store.load(id))!;
  expect(JSON.parse(saved.body).parameters.expected[0]).toBe(7);
  expect(JSON.parse(saved.body).parameters.subject).toBe("空間");
  expect(JSON.parse(saved.body).id).toHaveLength(16);
});

test("failed durable save prevents any delivery and stores never contain credentials", async () => {
  const { store, values } = fixture();
  const failed: IntentionStore = { ...store, async save() { throw new Error("quota"); } };
  await expect(prepare("2".repeat(32), "access.inspect", parameters, failed)).rejects.toThrow("quota");
  const id = await prepare("2".repeat(32), "access.inspect", parameters, store);
  const client = fastClient(store, ipcTransport(async (_, args) => {
    expect(args.credential).toBe("private key");
    expect([...values.values()].join()).not.toContain("private key");
    return JSON.stringify(success);
  }, async () => ({subject:"2".repeat(32),key:"private key"})));
  expect((await client.deliver(id)).status).toBe("completed");
  expect(await store.list()).toEqual([]);
});

test("lost replies and automatic attempts preserve exact HTTP bytes, ID and preconditions", async () => {
  const { store } = fixture();
  const id = await prepare("2".repeat(32), "access.revoke", { ...parameters, expected: Array(32).fill(3) }, store);
  const original = (await store.load(id))!.body;
  const sent: string[] = [];
  const fake = (async (request: Request) => {
    expect(request.url).toBe("http://127.0.0.1:9999/v1/commands/access.revoke");
    expect(request.headers.get("authorization")).toBe("Bearer secret");
    expect(request.redirect).toBe("error");
    sent.push(await request.text());
    if (sent.length === 1) throw new Error("lost reply after commit");
    return new globalThis.Response(JSON.stringify(success), { headers: { "content-type": "application/json" } });
  }) as typeof fetch;
  const result = await fastClient(store, httpTransport("http://127.0.0.1:9999", async () => ({subject:"2".repeat(32),key:"secret"}), fake)).deliver(id);
  expect(result.status).toBe("completed");
  expect(sent).toEqual([original, original]);
});

test("bounded failure remains pending and explicit retry after restart loads the original intention", async () => {
  const { store, storage } = fixture();
  const id = await prepare("2".repeat(32), "access.inspect", parameters, store);
  let attempts = 0;
  const original = (await store.load(id))!.body;
  const first = await fastClient(store, async () => { attempts++; throw new Error("offline"); }).deliver(id);
  expect(first.status).toBe("pending"); expect(attempts).toBe(3);
  const reopened = webIntentionStore(storage, "test");
  expect(await reopened.list()).toEqual([id]);
  const resumed = await fastClient(reopened, async intention => { expect(intention.body).toBe(original); return success; }).deliver(id);
  expect(resumed.status).toBe("completed");
});

test("denial, stale state and mismatch never create or automatically send a new intention", async () => {
  for (const code of ["access_denied", "stale_state", "command_mismatch", "invalid_request", "not_found"] as const) {
    const { store } = fixture();
    const id = await prepare("2".repeat(32), "access.inspect", parameters, store);
    let attempts = 0;
    const result = await fastClient(store, async () => { attempts++; return {status:"error",error:{code}}; }).deliver(id);
    expect(result.status).toBe("pending"); expect(attempts).toBe(1);
    expect(await store.list()).toEqual([id]);
  }
});

test("uncertain server results and malformed replies cannot confirm completion", async () => {
  for (const response of [{status:"error",error:{code:"outcome_unknown"}}, {status:"ok"}, undefined]) {
    const { store } = fixture();
    const id = await prepare("2".repeat(32), "access.inspect", parameters, store);
    let attempts = 0;
    const result = await fastClient(store, async () => { attempts++; return response as Response; }).deliver(id);
    expect(result.status).toBe("pending"); expect(attempts).toBe(3);
    expect(await store.load(id)).toBeDefined();
  }
});

test("IPC timeout does not cancel admitted work or lose its original ID", async () => {
  const { store } = fixture();
  const id = await prepare("2".repeat(32), "access.inspect", parameters, store);
  const sent: string[] = [];
  const started = Promise.withResolvers<void>();
  const client = fastClient(store, async intention => {
    sent.push(intention.body);
    if (sent.length === 1) {
      started.resolve();
      return new Promise<Response>(() => {});
    }
    return success;
  });
  const timeout = spyOn(globalThis, "setTimeout");
  try {
    const delivery = client.deliver(id);
    await started.promise;
    const [expire, delay] = timeout.mock.calls[0];
    expect(delay).toBe(60_000);
    (expire as () => void)();
    expect((await delivery).status).toBe("completed");
    expect(sent).toHaveLength(2); expect(sent[0]).toBe(sent[1]);
  } finally {
    timeout.mockRestore();
  }
});

test("HTTP key cannot follow redirects or be embedded in endpoint URLs", () => {
  for (const endpoint of ["http://example.com", "https://user:pass@example.com", "https://example.com/?key=secret", "https://example.com/#key"]) {
    expect(() => httpTransport(endpoint, async () => ({subject:"2".repeat(32),key:"secret"}))).toThrow();
  }
});

test("damaged stored ID or operation cannot silently become another intention after restart", async () => {
  const { store, storage, values } = fixture();
  const id = await prepare("2".repeat(32), "access.inspect", parameters, store);
  const itemKey = [...values.keys()][0];
  const saved = JSON.parse(values.get(itemKey)!);
  const request = JSON.parse(saved.body); request.id[0] ^= 1;
  storage.setItem(itemKey, JSON.stringify({ ...saved, body: JSON.stringify(request) }));
  let deliveries = 0;
  const client = fastClient(store, async () => { deliveries++; return success; });
  await expect(client.deliver(id)).rejects.toThrow("invalid_intention");
  expect(deliveries).toBe(0);
});

test("switching credential identity leaves the old intention pending without delivering it as another subject", async () => {
  const { store } = fixture();
  const id = await prepare("2".repeat(32), "access.inspect", parameters, store);
  let invocations = 0;
  const transport = ipcTransport(async () => { invocations++; return JSON.stringify(success); },
    async () => ({subject:"3".repeat(32),key:"different approved principal"}));
  expect(await fastClient(store, transport).deliver(id)).toEqual({status:"pending",reason:"identity_changed"});
  expect(invocations).toBe(0);
  expect(await store.load(id)).toBeDefined();
});

test("Rust-derived runtime validation rejects malformed nested results without a parallel handwritten schema", async () => {
  expect(validateResponse(success)).toBe(true);
  for (const mutation of [
    (value: any) => { value.result = {}; },
    (value: any) => { value.result.version = [1]; },
    (value: any) => { value.result.version[0] = 256; },
    (value: any) => { value.result.revoked = "true"; },
    (value: any) => { value.result.scope.kind = "owner"; },
    (value: any) => { value.result.scope.extra = "must not be accepted"; },
    (value: any) => { value.error = {code:"outcome_unknown"}; },
    (value: any) => { value.result.secret = "must not be accepted"; },
  ]) {
    const value = structuredClone(success); mutation(value);
    expect(validateResponse(value)).toBe(false);
  }
  const { store } = fixture();
  const id = await prepare("2".repeat(32), "access.inspect", parameters, store);
  const malformed = { ...success, result:{} } as Response;
  expect((await fastClient(store, async () => malformed).deliver(id)).status).toBe("pending");
  expect(await store.load(id)).toBeDefined();
});


test("relative moves preserve the original destination, anchor and version across lost replies and restart", async () => {
  for (const operation of ["card.move", "column.move"] as const) {
    const { store, storage } = fixture();
    const space=newSpaceId(), column=newColumnId(), card=newCardId(), before=newCardId();
    const params=operation === "card.move" ? {space,card,column,before,expected:Array(32).fill(7)} : {space,column,before,expected:Array(32).fill(7)};
    const id=await prepare("2".repeat(32),operation,params,store);
    const saved=(await store.load(id))!.body;
    params.before=newCardId();params.expected[0]=8;
    let calls=0;
    expect((await fastClient(store,async()=>{calls++;return {status:"error",error:{code:"stale_state"}};}).deliver(id)).status).toBe("pending");
    expect(calls).toBe(1);
    const reopened=webIntentionStore(storage,"test");
    const rank=[{digit:12,id:card}];
    const result=operation === "card.move" ? {space,card,columns:[column],positions:[rank],placements:[{column,rank}],titles:["Task"],descriptions:[""],completed:[false],tags:[],state:"active" as const,deletion_groups:[],version:Array(32).fill(9)} : {space,column,names:["Column"],positions:[rank],state:"active" as const,deletion_groups:[],empty:true,version:Array(32).fill(9)};
    const response:Response={status:"ok",replayed:true,result};
    expect(validateResponse(response,operation)).toBe(true);
    expect(validateResponse({...response,result:{...result,positions:[[{digit:"12",id:card}]]}},operation)).toBe(false);
    const sent:string[]=[];
    const transport=ipcTransport(async(_,args)=>{sent.push((args.invocation as {request:string}).request);if(sent.length===1)throw new Error("lost reply");return JSON.stringify(response);},async()=>({subject:"2".repeat(32),key:"approved"}));
    expect((await fastClient(reopened,transport).deliver(id)).status).toBe("completed");
    expect(sent).toEqual([saved,saved]);expect(JSON.parse(saved).parameters.before).toBe(before);expect(JSON.parse(saved).parameters.expected[0]).toBe(7);
  }
});


test("editing sessions and restoration keep original session, pair and version on uncertain delivery", async () => {
  const space=newSpaceId(),card=newCardId(),subject="2".repeat(32),session="3".repeat(32),expected=Array(32).fill(7);
  const actions=[
    ["card.begin_editing",{space,card,expected}],
    ["card.autosave",{space,card,session,title:"Ёж",description:"Saved pair",expected}],
    ["card.finish_editing",{space,card,session,expected}],
    ["card.restore_text",{space,card,text_version:`${subject}:${session}`,expected}],
  ] as const;
  for(const [operation,params] of actions) {
    const {store,storage}=fixture();
    const id=await prepare(subject,operation,params,store);
    const original=(await store.load(id))!.body;
    expect((await fastClient(store,async()=>({status:"error",error:{code:"stale_state"}})).deliver(id)).status).toBe("pending");
    const response:Response={status:"ok",replayed:true,result:{space,card,titles:["Ёж"],descriptions:["Saved pair"],columns:[newColumnId()],positions:[0],completed:[false],tags:[],state:"active",deletion_groups:[],version:Array(32).fill(8)}};
    expect(validateResponse(response,operation)).toBe(true);
    const sent:string[]=[];
    const transport=ipcTransport(async(_,args)=>{sent.push((args.invocation as {request:string}).request);if(sent.length===1)throw new Error("lost reply");return JSON.stringify(response);},async()=>({subject,key:"approved"}));
    expect((await fastClient(webIntentionStore(storage,"test"),transport).deliver(id)).status).toBe("completed");
    expect(sent).toEqual([original,original]);
    expect(JSON.parse(original).parameters).toEqual(params);
  }
});


test("cleanup intentions retain the confirmed scope and condition across restart and uncertain replies", async () => {
  const subject="2".repeat(32),space=newSpaceId(),card=newCardId(),column=newColumnId(),expected=Array(32).fill(7);
  const selection={kind:"objects" as const,columns:[column],cards:[]};
  const trash={space,selection,includes_space:false,columns:[],cards:[],conflicts:[],version:expected};
  const history={space,card:null,entries:[],text_bytes:0,removable_bytes:0,version:expected};
  const actions=[
    ["trash.inspect",{space,selection},trash],
    ["trash.purge",{space,selection,expected},trash],
    ["history.inspect",{space,card:null},history],
    ["history.clear",{space,card:null,expected},history],
  ] as const;
  for(const [operation,params,result] of actions) {
    const {store,storage}=fixture();const id=await prepare(subject,operation,params,store);
    const original=(await store.load(id))!.body;
    const response:Response={status:"ok",replayed:true,result};
    expect(validateResponse(response,operation)).toBe(true);
    expect(validateResponse({...response,result:{...result,version:[7]}},operation)).toBe(false);
    const sent:string[]=[];
    const transport=ipcTransport(async(_,args)=>{sent.push((args.invocation as {request:string}).request);if(sent.length===1)throw new Error("lost reply");return JSON.stringify(response);},async()=>({subject,key:"approved"}));
    expect((await fastClient(webIntentionStore(storage,"test"),transport).deliver(id)).status).toBe("completed");
    expect(sent).toEqual([original,original]);
    expect(JSON.parse(original).parameters).toEqual(params);
  }
  const {store}=fixture();const id=await prepare(subject,"card.restore",{space,card,column,expected_column:expected,expected},store);
  expect(JSON.parse((await store.load(id))!.body).parameters.column).toBe(column);
  expect(validateResponse({status:"ok",replayed:false,result:trash},"history.clear")).toBe(false);
});


test("pairing decisions retain explicit authority and original intention across lost replies", async () => {
  const {store,values}=fixture();
  const request="3".repeat(32);
  const p={request,expected:Array(32).fill(1),scope:{kind:"spaces" as const,spaces:{["4".repeat(32)]:"read" as const}},expires_at_unix_ms:null};
  const id=await prepare("2".repeat(32),"pairing.confirm",p,store);
  const original=(await store.load(id))!.body;
  const result={request,invitation:"5".repeat(32),label:"Phone",created_at_unix_ms:100,status:"confirmed" as const,subject:request,version:Array(32).fill(2)};
  const response:Response={status:"ok",replayed:true,result};
  expect(validateResponse(response,"pairing.confirm")).toBe(true);
  expect(validateResponse({...response,result:{...result,status:"rejected",subject:null}},"pairing.reject")).toBe(true);
  expect(validateResponse({...response,result:{...result,status:"unlinked"}},"pairing.unlink")).toBe(true);
  expect(validateResponse({...response,result:{...result,verifier:Array(32).fill(3)}},"pairing.confirm")).toBe(false);
  expect(validateResponse({...response,result:{...result,status:"automatic"}},"pairing.inspect")).toBe(false);
  expect(validateResponse(response,"access.issue")).toBe(false);
  const sent:string[]=[];
  const client=fastClient(store,ipcTransport(async(_,args)=>{sent.push((args.invocation as {request:string}).request);if(sent.length===1)throw new Error("lost reply");return JSON.stringify(response);},async()=>({subject:"2".repeat(32),key:"approved"})));
  expect((await client.deliver(id)).status).toBe("completed");
  expect(sent).toEqual([original,original]);
  expect([...values.values()].join("")).not.toContain("approved");
});

test("ipcTransport accepts parsed JSON objects from streaming IPC responses as well as JSON strings", async () => {
  const { store } = fixture();
  const space = newSpaceId();
  const id = await prepare("2".repeat(32), "space.create", { space, name: "Board" }, store);
  const response: Response = {
    status: "ok",
    replayed: false,
    result: { space, names: ["Board"], state: "active", deletion_groups: [], empty: true, version: Array(32).fill(5) },
  };
  const transport = ipcTransport(async () => response, async () => ({ subject: "2".repeat(32), key: "approved" }));
  const delivered = await fastClient(store, transport).deliver(id);
  expect(delivered.status).toBe("completed");
});

test("sync.push and archive.upload.write follow generated request byte limits", async () => {
  const { store } = fixture();
  const subject = "2".repeat(32);
  const space = newSpaceId();
  expect(requestByteLimit("sync.push")).toBe(3 * 1024 * 1024);
  expect(requestByteLimit("archive.upload.write")).toBe(2 * 1024 * 1024 + 65536);
  expect(requestByteLimit("access.inspect")).toBe(65536);

  const largeChange = "ab".repeat(50 * 1024);
  const syncId = await prepare(
    subject,
    "sync.push",
    { protocol: 1, space, base: [], changes: [largeChange] },
    store,
  );
  expect((await store.load(syncId))!.body.length).toBeGreaterThan(65536);
  await expect(
    prepare(
      subject,
      "sync.push",
      { protocol: 1, space, base: [], changes: ["ab".repeat(2 * 1024 * 1024)] },
      store,
    ),
  ).rejects.toThrow("invalid_request");

  const uploadId = newUploadId();
  const chunkId = await prepare(
    subject,
    "archive.upload.write",
    { upload: uploadId, offset: 0, chunk: "00".repeat(40 * 1024) },
    store,
  );
  expect((await store.load(chunkId))!.body.length).toBeGreaterThan(65536);
  await expect(
    prepare(
      subject,
      "archive.upload.write",
      { upload: uploadId, offset: 0, chunk: "00".repeat(2 * 1024 * 1024) },
      store,
    ),
  ).rejects.toThrow("invalid_request");
});

test("transport error or malformed reply after unavailable resets pending response to unknown outcome", async () => {
  for (const mode of ["throw", "malformed"] as const) {
    const { store } = fixture();
    const id = await prepare("2".repeat(32), "access.inspect", parameters, store);
    let attempts = 0;
    const result = await fastClient(store, async () => {
      attempts++;
      if (attempts === 1) return { status: "error", error: { code: "unavailable" } };
      if (mode === "throw") throw new Error("network timeout");
      return { status: "ok" } as unknown as Response;
    }).deliver(id);
    expect(attempts).toBe(3);
    expect(result.status).toBe("pending");
    expect(result.response).toBeUndefined();
    expect(await store.load(id)).toBeDefined();
  }
});

test("default retry backoff schedules 250ms and 1000ms delays", async () => {
  const { store } = fixture();
  const id = await prepare("2".repeat(32), "access.inspect", parameters, store);
  const delays: number[] = [];
  const realSetTimeout = globalThis.setTimeout;
  const timeout = spyOn(globalThis, "setTimeout").mockImplementation(((fn: (...args: unknown[]) => void, ms?: number, ...args: unknown[]) => {
    delays.push(ms ?? 0);
    if (ms === 250 || ms === 1000) {
      queueMicrotask(() => fn(...args));
      return 0 as unknown as ReturnType<typeof setTimeout>;
    }
    return realSetTimeout(fn, ms, ...args);
  }) as typeof setTimeout);
  try {
    let attempts = 0;
    const result = await new CommandClient(store, async () => {
      attempts++;
      throw new Error("offline");
    }).deliver(id);
    expect(result.status).toBe("pending");
    expect(attempts).toBe(3);
    expect(delays).toEqual([60_000, 250, 60_000, 1000, 60_000]);
  } finally {
    timeout.mockRestore();
  }
});
