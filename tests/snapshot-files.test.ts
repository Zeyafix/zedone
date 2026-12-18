import { test, expect } from "bun:test";
import { decodeArchive, encodeArchive, fileLimit, openNativeArchive, readArchive, saveArchive, stageArchiveFile, stageNativeArchive } from "../ui/src/snapshot-files";
import contract from "../api/openapi.json";

test("file guard matches the authoritative contract and preserves binary bytes", async () => {
  expect(contract.components.schemas.ImportSpace.properties.archive.pattern).toContain(`{1,${fileLimit}}`);
  const bytes = new Uint8Array([0, 1, 127, 128, 255]);
  expect(decodeArchive(encodeArchive(bytes))).toEqual(bytes);
  expect(await readArchive(new File([bytes], "space.zedspace"))).toBe("00017f80ff");
  const large = new Uint8Array(2 * 1024 * 1024 + 1).map((_, i) => i % 256);
  expect(decodeArchive(await readArchive(new File([large], "large")))).toEqual(large);
  await expect(readArchive(new File([], "empty"))).rejects.toThrow("invalid_file");
  const tooLarge = new File([], "large");
  Object.defineProperty(tooLarge, "size", { value: fileLimit + 1 });
  Object.defineProperty(tooLarge, "slice", { value: () => { throw new Error("must not read oversized file"); } });
  await expect(readArchive(tooLarge)).rejects.toThrow("invalid_file");
  expect(fileLimit).toBe(128 * 1024 * 1024);
  for (const invalid of ["", "0", "ff\n", "f\n", "FF", "zz"]) expect(() => decodeArchive(invalid)).toThrow("invalid_file");
});

test("native file replies distinguish cancellation, failed IO and saved bytes", async () => {
  const previousWindow = Object.getOwnPropertyDescriptor(globalThis, "window");
  const previousTauri = Object.getOwnPropertyDescriptor(globalThis, "isTauri");
  let reply: any = { status: "cancelled" };
  const calls: unknown[] = [];
  const token = "1".repeat(32);
  Object.defineProperty(globalThis, "isTauri", { configurable: true, value: true });
  Object.defineProperty(globalThis, "window", { configurable: true, value: { __TAURI_INTERNALS__: { invoke: async (command: string, args: any) => {
    calls.push([command, args]);
    if (command === "snapshot_file_close") return { status: "ok" };
    if (command === "snapshot_file_write") return { status: "ok", offset: args.offset + args.archive.length / 2 };
    if (command === "snapshot_file_read") return reply;
    return reply.status === "ok" ? { status: "ok", token } : reply;
  } } } });
  try {
    expect(await openNativeArchive()).toBeUndefined();
    expect(await saveArchive("00ff")).toBe("cancelled");
    reply = { status: "unavailable" };
    await expect(openNativeArchive()).rejects.toThrow("unavailable");
    await expect(saveArchive("00ff")).rejects.toThrow("unavailable");
    reply = { status: "ok", archive: "f\n" };
    await expect(openNativeArchive()).rejects.toThrow("invalid_file");
    reply = { status: "ok", archive: "00ff", offset: 2, done: true };
    expect(await openNativeArchive()).toBe("00ff");
    expect(await saveArchive("00ff")).toBe("saved");
    expect(calls.at(-1)).toEqual(["snapshot_file_close", { token, commit: true }]);
  } finally {
    if (previousWindow) Object.defineProperty(globalThis, "window", previousWindow); else Reflect.deleteProperty(globalThis, "window");
    if (previousTauri) Object.defineProperty(globalThis, "isTauri", previousTauri); else Reflect.deleteProperty(globalThis, "isTauri");
  }
});

test("native transfers bound every bridge message, preserve bytes and abort failed streams", async () => {
  const previousWindow = Object.getOwnPropertyDescriptor(globalThis, "window");
  const previousTauri = Object.getOwnPropertyDescriptor(globalThis, "isTauri");
  const token = "a".repeat(32), chunk = 256 * 1024;
  const archive = "00ff7f80".repeat(18 * 1024 * 1024 / 4 + 1);
  let failure = "", committed = false, closed = false, written = "", largest = 0;
  Object.defineProperty(globalThis, "isTauri", { configurable: true, value: true });
  Object.defineProperty(globalThis, "window", { configurable: true, value: { __TAURI_INTERNALS__: { invoke: async (command: string, args: any) => {
    if (command === "snapshot_file_open" || command === "snapshot_file_save") { closed = false; return { status: "ok", token }; }
    if (command === "snapshot_file_close") { closed = true; committed = args.commit; return { status: "ok" }; }
    if (command === "snapshot_file_read") {
      if (failure === "read") throw new Error("io");
      const part = archive.slice(args.offset * 2, (args.offset + chunk) * 2);
      largest = Math.max(largest, part.length / 2);
      return { status: "ok", archive: part, offset: args.offset + part.length / 2 + (failure === "offset" ? 1 : 0), done: (args.offset + chunk) * 2 >= archive.length };
    }
    if (command === "snapshot_file_write") {
      largest = Math.max(largest, args.archive.length / 2);
      if (failure === "write") throw new Error("io");
      written += args.archive;
      return { status: "ok", offset: args.offset + args.archive.length / 2 };
    }
    throw new Error(command);
  } } } });
  try {
    expect(await openNativeArchive()).toBe(archive);
    expect(closed).toBe(true);
    expect(committed).toBe(false);
    expect(await saveArchive(archive)).toBe("saved");
    expect(written).toBe(archive);
    expect(largest).toBe(chunk);
    expect(committed).toBe(true);
    for (const mode of ["read", "offset"]) {
      failure = mode;
      await expect(openNativeArchive()).rejects.toThrow(mode === "read" ? "io" : "invalid_file");
      expect(closed).toBe(true);
      expect(committed).toBe(false);
    }
    failure = "write";
    await expect(saveArchive(archive)).rejects.toThrow("io");
    expect(closed).toBe(true);
    expect(committed).toBe(false);
  } finally {
    if (previousWindow) Object.defineProperty(globalThis, "window", previousWindow); else Reflect.deleteProperty(globalThis, "window");
    if (previousTauri) Object.defineProperty(globalThis, "isTauri", previousTauri); else Reflect.deleteProperty(globalThis, "isTauri");
  }
});

test("staged file and native uploads bound every chunk, support exact multiples and abort on failure", async () => {
  const chunk = 256 * 1024;
  const payload = new Uint8Array(chunk * 2).map((_, i) => (i * 17 + 3) & 255);
  const digest = "b".repeat(64);
  const writes: { upload: string; offset: number; length: number; final: boolean }[] = [];
  const aborts: string[] = [];
  let assembled = "";
  let failAt = -1;
  const writer = {
    async write(parameters: { upload: string; offset: number; chunk: string; final: boolean }) {
      if (writes.length === failAt) throw new Error("unavailable");
      writes.push({ upload: parameters.upload, offset: parameters.offset, length: parameters.chunk.length / 2, final: parameters.final });
      assembled += parameters.chunk;
      return {
        upload: parameters.upload,
        bytes: parameters.offset + parameters.chunk.length / 2,
        finalized: parameters.final,
        sha256: parameters.final ? digest : null,
      };
    },
    async abort(upload: string) {
      aborts.push(upload);
    },
  };
  const staged = await stageArchiveFile(new File([payload], "exact.zedspace"), writer);
  expect(staged.bytes).toBe(payload.length);
  expect(staged.sha256).toBe(digest);
  expect(writes.length).toBe(2);
  expect(writes.every(entry => entry.length <= chunk)).toBe(true);
  expect(decodeArchive(assembled)).toEqual(payload);
  expect(aborts).toEqual([]);

  writes.length = 0; assembled = ""; failAt = 1;
  await expect(stageArchiveFile(new File([payload], "fail.zedspace"), writer)).rejects.toThrow("unavailable");
  expect(aborts.length).toBe(1);
  expect(aborts[0]).toBe(writes[0]!.upload);

  const previousWindow = Object.getOwnPropertyDescriptor(globalThis, "window");
  const previousTauri = Object.getOwnPropertyDescriptor(globalThis, "isTauri");
  const token = "c".repeat(32);
  const hex = encodeArchive(payload);
  let closeFails = false;
  Object.defineProperty(globalThis, "isTauri", { configurable: true, value: true });
  Object.defineProperty(globalThis, "window", { configurable: true, value: { __TAURI_INTERNALS__: { invoke: async (command: string, args: any) => {
    if (command === "snapshot_file_open") return { status: "ok", token };
    if (command === "snapshot_file_close") return closeFails ? { status: "unavailable" } : { status: "ok" };
    if (command === "snapshot_file_read") {
      if (args.offset === payload.length) return { status: "ok", archive: "", offset: payload.length, done: true };
      const part = hex.slice(args.offset * 2, (args.offset + chunk) * 2);
      return { status: "ok", archive: part, offset: args.offset + part.length / 2, done: false };
    }
    throw new Error(command);
  } } } });
  try {
    writes.length = 0; aborts.length = 0; assembled = ""; failAt = -1;
    const nativeStaged = await stageNativeArchive(writer);
    expect(nativeStaged?.bytes).toBe(payload.length);
    expect(nativeStaged?.sha256).toBe(digest);
    expect(writes.length).toBe(3);
    expect(writes[2]).toEqual({ upload: nativeStaged!.upload, offset: payload.length, length: 0, final: true });
    expect(decodeArchive(assembled)).toEqual(payload);
    expect(aborts).toEqual([]);

    writes.length = 0; aborts.length = 0; assembled = ""; closeFails = true;
    await expect(stageNativeArchive(writer)).rejects.toThrow("file_read");
    expect(aborts.length).toBe(1);
  } finally {
    if (previousWindow) Object.defineProperty(globalThis, "window", previousWindow); else Reflect.deleteProperty(globalThis, "window");
    if (previousTauri) Object.defineProperty(globalThis, "isTauri", previousTauri); else Reflect.deleteProperty(globalThis, "isTauri");
  }
});
