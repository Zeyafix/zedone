import { test, expect } from "bun:test";
import { copyFileSync, mkdtempSync, mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { tmpdir } from "node:os";
import { inputDigest, noticeInputs, renderNotices, verifyAndroidNotices, verifyNotices, writeNotices } from "../scripts/package-notices.mjs";

const root = resolve(import.meta.dir, "..");
test("inventory renders native Cargo dependencies without shipped npm/Maven runtime bloat or local paths", () => {
  const catalog = verifyNotices(root);
  expect(catalog.components.some(component => component.id.startsWith("cargo:"))).toBe(true);
  expect(catalog.components.some(component => component.id.startsWith("npm:"))).toBe(false);
  expect(catalog.components.some(component => component.id.startsWith("maven:"))).toBe(false);
  const text = renderNotices(catalog);
  expect(text).not.toMatch(/[A-Z]:\\Users\\|\/home\/runner\//);
  expect(inputDigest("fixture\r\n")).toBe(inputDigest("fixture\n"));
  expect(() => renderNotices({ components: [{ id: "fixture", license: "MIT", source: "fixture", notices: [] }] })).toThrow();
  expect(() => renderNotices({ components: [{ id: "fixture", license: "MIT", source: "fixture", notices: [{ name: "LICENSE", text: "" }] }] })).toThrow();
});

test("dependency changes invalidate notices instead of shipping an incomplete inventory", () => {
  const temporary = mkdtempSync(join(tmpdir(), "zedone-notices-"));
  try {
    for (const path of [...noticeInputs, "packaging/legal/components.json", "packaging/legal/THIRD_PARTY_NOTICES.txt"]) {
      mkdirSync(dirname(join(temporary, path)), { recursive: true });
      copyFileSync(join(root, path), join(temporary, path));
    }
    expect(() => verifyNotices(temporary)).not.toThrow();
    writeFileSync(join(temporary, "bun.lock"), "modified fixture");
    expect(() => verifyNotices(temporary)).toThrow("inventory is stale");
    writeNotices(join(temporary, "output"), root);
    expect(readFileSync(join(temporary, "output/CC-BY-NC-SA-4.0.txt"), "utf8")).toContain("Section 8 -- Interpretation");
  } finally { rmSync(temporary, { recursive: true }); }
});

test("APK packaging accepts zero Maven runtime dependencies and rejects undeclared Maven libraries", () => {
  expect(() => verifyAndroidNotices([], root)).not.toThrow();
  expect(() => verifyAndroidNotices([{ id: "androidx.core:core:1.0.0", pom: "<project/>", notices: [] }], root)).toThrow("dependency graph changed");
});
