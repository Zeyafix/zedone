import { test, expect } from "bun:test";
import { copyFileSync, mkdtempSync, mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { tmpdir } from "node:os";
import { inputDigest, noticeInputs, renderNotices, verifyAndroidNotices, verifyNotices, writeNotices } from "../scripts/package-notices.mjs";

const root = resolve(import.meta.dir, "..");
test("inventory renders all three dependency ecosystems without local machine paths", () => {
  const catalog = verifyNotices(root);
  for (const prefix of ["cargo:", "npm:", "maven:"]) expect(catalog.components.some(component => component.id.startsWith(prefix))).toBe(true);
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

test("APK packaging rejects changed runtime metadata, missing dependencies and omitted notices", () => {
  const catalog = verifyNotices(root);
  expect(() => verifyAndroidNotices([], root)).toThrow("dependency graph changed");
  const runtime = catalog.components.filter(component => component.id.startsWith("maven:")).map(component => ({ id: component.id.slice(6), pom: "changed POM", notices: [] }));
  expect(() => verifyAndroidNotices(runtime, root)).toThrow("POM changed");
});
