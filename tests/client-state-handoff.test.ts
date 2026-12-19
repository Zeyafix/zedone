import { expect, test } from "bun:test";
import { mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { resolve } from "node:path";
import { chromium } from "playwright";
import {
  BUNDLE_FORMAT,
  DRAFT_KEY_PREFIX,
  LEGACY_PENDING_KEY_PREFIX,
  buildClientStateBundle,
  exportLegacyLocalStorageBundle,
  httpClientStateBridge,
  ipcClientStateBridge,
  verifyClientStateBundle,
  type ClientScope,
  type EditorDraft,
  type PendingIntention,
} from "../client/client-state-handoff";

function memoryStorage() {
  const map = new Map<string, string>();
  return {
    map,
    storage: {
      get length() {
        return map.size;
      },
      key(index: number) {
        return [...map.keys()][index] ?? null;
      },
      getItem(key: string) {
        return map.get(key) ?? null;
      },
      setItem(key: string, value: string) {
        map.set(key, value);
      },
      removeItem(key: string) {
        map.delete(key);
      },
    },
  };
}

const goldenScope: ClientScope = {
  installation: "0123456789abcdef0123456789abcdef",
  channel: "nightly",
  subject: "fedcba9876543210fedcba9876543210",
};

test("canonical bundle SHA-256 and validation match Rust golden vector byte-for-byte", async () => {
  const draft: EditorDraft = {
    id: "11111111111111111111111111111111",
    subject: goldenScope.subject,
    space: "22222222222222222222222222222222",
    card: "33333333333333333333333333333333",
    version: Array.from({ length: 32 }, (_, index) => index),
    title: "Черновик \"кавычки\" \\ e\u0301 🚀",
    description: "Line 1\nLine\t2\r\nBell\u0007",
    savedTitle: "Base",
    savedDescription: "",
  };
  const cmdBytes = [0xaa, 0xbb, 0xcc, 0xdd, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12];
  const cmdId = cmdBytes.map(b => b.toString(16).padStart(2, "0")).join("");
  const intention: PendingIntention = {
    namespace: "shell",
    id: cmdId,
    subject: goldenScope.subject,
    operation: "space.create",
    body: JSON.stringify({
      id: cmdBytes,
      operation: "space.create",
      parameters: {
        space: "44444444444444444444444444444444",
        name: "Пространство ✨",
      },
    }),
  };

  const bundle = await buildClientStateBundle(
    goldenScope,
    {
      kind: "android_web_view",
      origin: "https://tauri.localhost",
      cleanup_epoch: "epoch-alpha",
    },
    [draft],
    [intention],
  );
  expect(bundle.format).toBe(BUNDLE_FORMAT);
  expect(bundle.sha256).toBe("992b7b4b6ac1003fdfaffde387ff1013acd3fb973b95523e447846365460d7d2");
  await expect(verifyClientStateBundle(bundle)).resolves.toBeUndefined();
  await expect(
    verifyClientStateBundle({ ...bundle, sha256: "0".repeat(64) }),
  ).rejects.toThrow("corrupt_data");
});

test("legacy localStorage recovery preserves source and rejects wrong identity or corrupt records", async () => {
  const { storage, map } = memoryStorage();
  const draft: EditorDraft = {
    id: "12".repeat(16),
    subject: goldenScope.subject,
    space: "13".repeat(16),
    card: "14".repeat(16),
    version: Array.from({ length: 32 }, () => 3),
    title: "Legacy draft",
    description: "Text",
    savedTitle: "Base",
    savedDescription: "Base",
  };
  const cmdBytes = Array.from({ length: 16 }, () => 0x22);
  const cmdId = "22".repeat(16);
  const body = JSON.stringify({
    id: cmdBytes,
    operation: "space.create",
    parameters: { space: "15".repeat(16), name: "Legacy Space" },
  });
  storage.setItem(DRAFT_KEY_PREFIX + draft.id, JSON.stringify(draft));
  storage.setItem(
    `${LEGACY_PENDING_KEY_PREFIX}shell.${cmdId}`,
    JSON.stringify({ subject: goldenScope.subject, operation: "space.create", body }),
  );
  storage.setItem("unrelated-key", "stay");

  const snapshotBefore = [...map.entries()];
  const bundle = await exportLegacyLocalStorageBundle(goldenScope, "http://127.0.0.1:41234", storage);
  expect([...map.entries()]).toEqual(snapshotBefore);
  expect(bundle.source.kind).toBe("legacy_local_storage");
  expect(bundle.drafts).toHaveLength(1);
  expect(bundle.intentions).toHaveLength(1);

  await expect(
    exportLegacyLocalStorageBundle(
      { ...goldenScope, subject: "aa".repeat(16) },
      null,
      storage,
    ),
  ).rejects.toThrow("identity_changed");

  storage.setItem(DRAFT_KEY_PREFIX + "99".repeat(16), "{bad-json");
  await expect(
    exportLegacyLocalStorageBundle(goldenScope, null, storage),
  ).rejects.toThrow("corrupt_data");
});

test("HTTP and IPC client-state bridges enforce endpoint trust and propagate typed replies", async () => {
  expect(() =>
    httpClientStateBridge("http://example.com/", async () => ({ subject: goldenScope.subject, key: "a".repeat(64) })),
  ).toThrow("untrusted_endpoint");

  const seenRequests: Array<{ url: string; method: string; auth: string | null }> = [];
  const httpBridge = httpClientStateBridge(
    "http://127.0.0.1:45555/",
    async () => ({ subject: goldenScope.subject, key: "b".repeat(64) }),
    (async (input, init) => {
      const headers = new Headers(init?.headers);
      seenRequests.push({
        url: String(input),
        method: init?.method ?? "GET",
        auth: headers.get("Authorization"),
      });
      if (String(input).endsWith("/host/client-state/status")) {
        return new Response(
          JSON.stringify({
            status: "ok",
            result: {
              scope: goldenScope,
              handoff: {
                phase: "not_attempted",
                source_kind: null,
                bundle_sha256: null,
                reason: null,
                drafts_imported: 0,
                intentions_imported: 0,
                source_cleaned: false,
                updated_at_unix_ms: 0,
              },
              drafts: 0,
              intentions: 0,
            },
          }),
          { status: 200, headers: { "content-type": "application/json" } },
        );
      }
      return new Response(
        JSON.stringify({ status: "error", code: "identity_changed" }),
        { status: 409, headers: { "content-type": "application/json" } },
      );
    }) as typeof fetch,
  );

  const status = await httpBridge.status();
  expect(status.scope).toEqual(goldenScope);
  expect(seenRequests[0]?.auth).toBe(`Bearer ${"b".repeat(64)}`);
  await expect(httpBridge.verify("1".repeat(64))).rejects.toThrow("identity_changed");

  const ipcCalls: Array<{ command: string; args: Record<string, unknown> }> = [];
  const ipcBridge = ipcClientStateBridge(
    async (command, args) => {
      ipcCalls.push({ command, args });
      if (command === "client_state_record_skip") {
        return {
          status: "ok",
          result: {
            phase: "explicitly_skipped",
            source_kind: null,
            bundle_sha256: null,
            reason: "later",
            drafts_imported: 0,
            intentions_imported: 0,
            source_cleaned: false,
            updated_at_unix_ms: 10,
          },
        };
      }
      return { status: "error", code: "import_not_verified" };
    },
    async () => ({ subject: goldenScope.subject, key: "c".repeat(64) }),
  );
  const skipped = await ipcBridge.recordSkip("later");
  expect(skipped.phase).toBe("explicitly_skipped");
  expect(ipcCalls[0]?.command).toBe("client_state_record_skip");
  await expect(ipcBridge.markCleaned("2".repeat(64))).rejects.toThrow("import_not_verified");
});

test("real Chromium browser profile exercises skipped upgrade, verified cleanup, concurrent edit preservation, and rollback", async () => {
  const built = await Bun.build({
    entrypoints: ["tests/client-state-handoff.browser.ts"],
    target: "browser",
    write: false,
  });
  expect(built.success).toBe(true);
  const source = await built.outputs[0]!.text();

  const browserPaths: Array<string | undefined> = process.env.UI_BROWSER_PATHS
    ? JSON.parse(process.env.UI_BROWSER_PATHS)
    : [undefined];
  for (const executablePath of browserPaths) {
    const prefix = resolve(tmpdir(), "zedone-handoff-browser-");
    const directory = await mkdtemp(prefix);
    const context = await chromium.launchPersistentContext(directory, { executablePath, headless: true });
    try {
      await context.route("https://zedone.test/", route =>
        route.fulfill({ contentType: "text/html", body: "<title>ZeDone Handoff</title>" }),
      );
      await context.route("https://zedone.test/handoff.js", route =>
        route.fulfill({ contentType: "text/javascript", body: source }),
      );
      const page = await context.newPage();
      await page.goto("https://zedone.test/");

      const skippedBundle = await page.evaluate(
        async scope => (await import("/handoff.js")).runSkippedReleaseBrowserCheck(scope),
        goldenScope,
      );
      await expect(verifyClientStateBundle(skippedBundle)).resolves.toBeUndefined();

      const fullResult = await page.evaluate(
        async scope => (await import("/handoff.js")).runFullBrowserHandoffAndRollbackCheck(scope),
        goldenScope,
      );
      expect(fullResult.sha256).toHaveLength(64);
      expect(fullResult.drafts).toBe(2);
      expect(fullResult.intentions).toBe(1);
    } finally {
      await context.close();
      await rm(directory, { recursive: true, force: true });
    }
  }
}, 60_000);
