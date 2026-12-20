import type { components } from "../api/schema";
import { prepare, type IntentionStore, type Results } from "../client/commands";

function typedResults(
  space: Results["space.read"],
  history: Results["card.history"],
  catalog: Results["sync.catalog"],
  access: Results["access.inspect"],
) {
  const spaceId: string = space.space;
  const versionCount: number = history.versions.length;
  const protocol: number = catalog.protocol;
  const subject: string = access.subject;
  return { spaceId, versionCount, protocol, subject };
}
void typedResults;

function typedCommands(store: IntentionStore) {
  void prepare("2".repeat(32), "access.inspect", { subject: "1".repeat(32) }, store);
  void prepare("2".repeat(32), "access.list", { after: null }, store);
  void prepare("2".repeat(32), "access.issue", { subject: "1".repeat(32), verifier: Array(32).fill(1), scope: { kind: "spaces", spaces: { ["3".repeat(32)]: "read" } }, expires_at_unix_ms: null }, store);
  void prepare("2".repeat(32), "access.revoke", { subject: "1".repeat(32), expected: Array(32).fill(1) }, store);
  void prepare("2".repeat(32), "space.create", { space: "3".repeat(32), name: "空間" }, store);
  void prepare("2".repeat(32), "space.list", { include_trashed: false }, store);
}
void typedCommands;

const combinedScope: components["schemas"]["AccessScope"] = {
  kind: "administration_and_spaces", spaces: { a: "read_write", b: "read" },
};
void combinedScope;

type Request = components["schemas"]["CommandRequest_Value"];
type Response = components["schemas"]["CommandResponse_Value"];
type ErrorCode = components["schemas"]["ErrorCode"];

const id: Request["id"] = [1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
const request = { id, operation: "fixture.only", parameters: { title: "Ёж 😀" } } satisfies Request;

function consume(response: Response): unknown {
  if (response.status === "ok") {
    const replayed: boolean = response.replayed;
    return { result: response.result, replayed };
  }
  const code: ErrorCode = response.error.code;
  switch (code) {
    case "invalid_request": case "incompatible_sync": case "access_denied": case "not_found":
    case "stale_state": case "conflict": case "command_mismatch": case "unavailable":
    case "outcome_unknown": return code;
    default: {
      const exhaustive: never = code;
      return exhaustive;
    }
  }
}

consume({ status: "ok", result: null, replayed: true });
consume({ status: "error", error: { code: "outcome_unknown" } });
