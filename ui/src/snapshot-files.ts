import { isTauri, invoke } from "@tauri-apps/api/core";
import { archiveByteLimit } from "../../api/validate-response.js";

export const fileLimit = archiveByteLimit;
export const fileLimitLabel = `${fileLimit / 1024 / 1024} МиБ`;
const chunkBytes = 64 * 1024;
function validateArchive(archive: string) {
  if (!archive.length || archive.length > fileLimit * 2 || archive.length % 2 || /[^0-9a-f]/.test(archive)) throw new Error("invalid_file");
}
export function encodeArchive(bytes: Uint8Array): string {
  if (!bytes.length || bytes.length > fileLimit) throw new Error("invalid_file");
  const parts: string[] = [];
  const digits = "0123456789abcdef";
  for (let offset = 0; offset < bytes.length; offset += 8192) {
    let part = "";
    for (const byte of bytes.subarray(offset, offset + 8192)) part += digits.charAt(byte >>> 4) + digits.charAt(byte & 15);
    parts.push(part);
  }
  return parts.join("");
}
export function decodeArchive(archive: string): Uint8Array<ArrayBuffer> {
  validateArchive(archive);
  const bytes = new Uint8Array(archive.length / 2);
  for (let i = 0; i < bytes.length; i++) bytes[i] = parseInt(archive.slice(i * 2, i * 2 + 2), 16);
  return bytes;
}
export async function readArchive(file: File): Promise<string> {
  if (!file.size || file.size > fileLimit) throw new Error("invalid_file");
  return encodeArchive(new Uint8Array(await file.slice(0, fileLimit + 1).arrayBuffer()));
}
export const nativeFiles = () => isTauri();
type FileReply = { status: "ok"; token?: string; archive?: string; offset?: number; done?: boolean } | { status: "cancelled" | "unavailable" | "invalid_file" };
function selectedToken(reply: FileReply): string | undefined {
  if (reply.status === "cancelled") return undefined;
  if (reply.status !== "ok") throw new Error(reply.status);
  if (typeof reply.token !== "string" || !/^[0-9a-f]{32}$/.test(reply.token)) throw new Error("invalid_file");
  return reply.token;
}
export async function openNativeArchive(): Promise<string | undefined> {
  const token = selectedToken(await invoke<FileReply>("snapshot_file_open"));
  if (!token) return undefined;
  const parts: string[] = [];
  let offset = 0;
  let read = false;
  try {
    for (;;) {
      const reply = await invoke<FileReply>("snapshot_file_read", { token, offset });
      if (reply.status !== "ok") throw new Error(reply.status);
      const hex = reply.archive;
      if (typeof hex !== "string" || hex.length > chunkBytes * 2 || hex.length % 2 || /[^0-9a-f]/.test(hex)
          || typeof reply.done !== "boolean" || !hex.length && !reply.done
          || reply.offset !== offset + hex.length / 2 || reply.offset > fileLimit) throw new Error("invalid_file");
      parts.push(hex);
      offset = reply.offset;
      if (reply.done) break;
    }
    if (!offset) throw new Error("invalid_file");
    read = true;
    return parts.join("");
  } finally {
    try {
      const closed = await invoke<FileReply>("snapshot_file_close", { token, commit: false });
      if (closed.status !== "ok") throw new Error("file_read");
    } catch (error) { if (read) throw error; }
  }
}
export async function saveArchive(archive: string): Promise<"saved" | "cancelled" | "download"> {
  validateArchive(archive);
  if (nativeFiles()) {
    const token = selectedToken(await invoke<FileReply>("snapshot_file_save"));
    if (!token) return "cancelled";
    let closed = false;
    try {
      for (let offset = 0; offset < archive.length / 2;) {
        const part = archive.slice(offset * 2, offset * 2 + chunkBytes * 2);
        const reply = await invoke<FileReply>("snapshot_file_write", { token, offset, archive: part });
        if (reply.status !== "ok" || reply.offset !== offset + part.length / 2) throw new Error("file_save");
        offset = reply.offset;
      }
      const reply = await invoke<FileReply>("snapshot_file_close", { token, commit: true });
      if (reply.status !== "ok") throw new Error("file_save");
      closed = true;
      return "saved";
    } finally {
      if (!closed) await invoke<FileReply>("snapshot_file_close", { token, commit: false }).catch(() => {});
    }
  }
  const bytes = decodeArchive(archive);
  const url = URL.createObjectURL(new Blob([bytes], { type: "application/octet-stream" }));
  const link = document.createElement("a");
  link.href = url; link.download = "space.zedspace";
  document.body.append(link);
  try { link.click(); }
  finally { link.remove(); setTimeout(() => URL.revokeObjectURL(url), 60_000); }
  return "download";
}
