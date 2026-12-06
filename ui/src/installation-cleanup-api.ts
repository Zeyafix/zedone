import { isTauri, invoke } from "@tauri-apps/api/core";
import { CommandClient, prepare, httpTransport, ipcTransport, type Intention } from "../../client/commands";
import { intentionStore } from "./intention-store";
import type { components } from "../../api/schema";
import validateResponse from "../../api/validate-response.js";
import { maintenanceCredential } from "./maintenance-api";

export type CleanupView = components["schemas"]["CleanupView"];
export type CleanupCommand = components["schemas"]["CleanupCommand"];
const store = () => intentionStore("installation-cleanup");
const transport = () => isTauri() ? ipcTransport(invoke, maintenanceCredential) : httpTransport(`${location.origin}/`, maintenanceCredential);
export async function inspectCleanup(): Promise<CleanupView> {
  const controller = new AbortController();
  let timer: ReturnType<typeof setTimeout> | undefined;
  try {
    const read = (async () => {
      const credential = await maintenanceCredential(controller.signal);
      const intention: Intention = { subject: credential.subject, operation: "installation.cleanup", body: JSON.stringify({ id: Array.from(crypto.getRandomValues(new Uint8Array(16))), operation: "installation.cleanup", parameters: { action: "inspect" } }) };
      const response = await transport()(intention, controller.signal);
      if (!validateResponse(response, "installation.cleanup")) throw new Error("outcome_unknown");
      if (response.status !== "ok") throw new Error(response.error.code);
      return response.result as CleanupView;
    })();
    return await Promise.race([read, new Promise<never>((_, reject) => { timer = setTimeout(() => { controller.abort(); reject(new Error("unavailable")); }, 10_000); })]);
  } finally { clearTimeout(timer); controller.abort(); }
}
export async function pendingCleanup(): Promise<string[]> { return store().list(); }
export async function prepareCleanup(command: CleanupCommand): Promise<string> {
  if ((await pendingCleanup()).length) throw new Error("pending_exists");
  const credential = await maintenanceCredential();
  return prepare(credential.subject, "installation.cleanup", command, store());
}
export async function deliverCleanup(id: string): Promise<CleanupView> {
  const result = await new CommandClient(store(), transport()).deliver(id);
  if (result.status !== "completed" || result.response.status !== "ok") throw new Error(result.response?.status === "error" ? result.response.error.code : "outcome_unknown");
  return result.response.result as CleanupView;
}
export async function forgetCleanup(id: string): Promise<void> { await store().remove(id); }
export const cleanupError = (cause: unknown) => ({
  access_denied: "Для очистки нужны полномочия владельца всей установки. Обычный и выданный служебный доступ её не разрешают.",
  stale_state: "Состав или состояние изменились. Отмените подготовку, проверьте файлы и подготовьте новое действие.",
  conflict: "Сначала завершите или отмените текущую подготовку. Начатое удаление можно только продолжить.",
  invalid_request: "Выбор или подтверждение не приняты. Проверьте выбранные данные.",
  not_found: "Подготовленный план больше не найден. Проверьте текущие сведения.",
  command_mismatch: "Сохранённая команда отличается от исходной. Её состав не менялся автоматически.",
  pending_exists: "Сначала проверьте результат незавершённого действия.",
} as Record<string, string>)[cause instanceof Error ? cause.message : ""] ?? "Результат не подтверждён. Проверьте доступность файлов и папки копий. Если действие осталось в списке, повторите исходную команду.";
