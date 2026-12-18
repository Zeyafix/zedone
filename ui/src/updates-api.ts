import { CommandClient, prepare } from "../../client/commands";
import { intentionStore } from "./intention-store";
import type { components } from "../../api/schema";
import { localCredential, localTransport } from "./connection";
import validateResponse from "../../api/validate-response.js";

export type UpdateView = components["schemas"]["UpdateView"];
export type UpdateCommand = components["schemas"]["UpdateCommand"];
const store = () => intentionStore("updates");
export async function inspectUpdates(): Promise<UpdateView> {
  const controller = new AbortController();
  let timer: ReturnType<typeof setTimeout> | undefined;
  try {
    const read = (async () => {
      const credential = await localCredential(controller.signal);
      const operation = "updates.execute";
      const response = await localTransport()({ subject: credential.subject, operation, body: JSON.stringify({ id: Array.from(crypto.getRandomValues(new Uint8Array(16))), operation, parameters: { action: "inspect" } }) }, controller.signal);
      if (!validateResponse(response, operation)) throw new Error("unavailable");
      if (response.status !== "ok") throw new Error(response.error.code);
      return response.result as UpdateView;
    })();
    return await Promise.race([read, new Promise<never>((_, reject) => {
      timer = setTimeout(() => { controller.abort(); reject(new Error("unavailable")); }, 10_000);
    })]);
  } finally { clearTimeout(timer); controller.abort(); }
}
export async function pendingUpdates(): Promise<string[]> { return store().list(); }
export async function prepareUpdate(command: UpdateCommand): Promise<string> {
  if ((await pendingUpdates()).length) throw new Error("pending_exists");
  const credential = await localCredential();
  return prepare(credential.subject, "updates.execute", command, store());
}
export async function deliverUpdate(id: string): Promise<void> {
  const result = await new CommandClient(store(), localTransport()).deliver(id);
  if (result.status !== "completed" || result.response.status !== "ok") throw new Error(result.response?.status === "error" ? result.response.error.code : "outcome_unknown");
}
export async function forgetUpdate(id: string): Promise<void> { await store().remove(id); }
