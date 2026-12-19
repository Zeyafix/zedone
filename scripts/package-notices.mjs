import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { copyFileSync, mkdirSync, readFileSync } from "node:fs";
import { resolve } from "node:path";

export const noticeInputs = ["bun.lock", "Cargo.lock", "Cargo.toml", "crates/core/Cargo.toml", "crates/storage/Cargo.toml", "crates/adapters/Cargo.toml", "crates/ui/Cargo.toml", "ui/src-tauri/Cargo.lock", "package.json", "ui/src-tauri/Cargo.toml", "ui/src-tauri/gen/android/app/build.gradle.kts", "ui/src-tauri/gen/android/build.gradle.kts", "patches/vue-draggable-plus@0.6.1.patch"];
export const digest = value => createHash("sha256").update(value).digest("hex");
export const inputDigest = value => digest(value.toString().replace(/\r\n/g, "\n"));

export function renderNotices(catalog) {
  const texts = new Map();
  const components = catalog.components.map(component => {
    assert.ok(component.id && component.license && component.source && component.notices.length, "Incomplete component notice");
    const references = component.notices.map(notice => {
      assert.ok(notice.text.trim(), `Empty notice: ${component.id}`);
      const hash = digest(notice.text);
      if (!texts.has(hash)) texts.set(hash, notice.text);
      return `${notice.name}: ${hash}`;
    });
    return [component.id, `License: ${component.license}`, `Source: ${component.source}`, ...references].join("\n");
  });
  return "ZeDone third-party notices\n\nThird-party components retain their own licenses. ZeDone's CC BY-NC-SA\nlicense does not restrict rights granted by these components' licenses.\nThis conservative inventory includes build dependencies; it is not a list\nof code necessarily linked into every platform. Component source archives\nare available at the versioned URLs below, including MPL-2.0 source.\nThe vue-draggable-plus patch is in the matching ZeDone source revision.\n\n"
    + components.join("\n\n") + "\n\nLICENSE AND NOTICE TEXTS\n\n"
    + [...texts].map(([hash, text]) => `${hash}\n${text.trim()}\n`).join("\n") + "\n";
}

export function verifyNotices(root = resolve(import.meta.dir, "..")) {
  const catalog = JSON.parse(readFileSync(resolve(root, "packaging/legal/components.json"), "utf8"));
  assert.equal(catalog.schema, 1);
  assert.deepEqual(Object.keys(catalog.inputs).sort(), [...noticeInputs].sort());
  for (const path of noticeInputs) assert.equal(inputDigest(readFileSync(resolve(root, path))), catalog.inputs[path], `Dependency notice inventory is stale: ${path}`);
  assert.equal(new Set(catalog.components.map(value => value.id)).size, catalog.components.length, "Duplicate component");
  const text = renderNotices(catalog);
  assert.equal(readFileSync(resolve(root, "packaging/legal/THIRD_PARTY_NOTICES.txt"), "utf8"), text, "Regenerate third-party notices");
  return catalog;
}

export function writeNotices(destination, root = resolve(import.meta.dir, "..")) {
  verifyNotices(root);
  mkdirSync(destination, { recursive: true });
  for (const [source, name] of [["LICENSE", "LICENSE.txt"], ["packaging/legal/CC-BY-NC-SA-4.0.txt", "CC-BY-NC-SA-4.0.txt"], ["packaging/legal/THIRD_PARTY_NOTICES.txt", "THIRD_PARTY_NOTICES.txt"], ["packaging/legal/ANDROID-SERVICES.txt", "ANDROID-SERVICES.txt"]]) {
    copyFileSync(resolve(root, source), resolve(destination, name));
  }
}

export function verifyAndroidNotices(runtime, root = resolve(import.meta.dir, "..")) {
  const catalog = verifyNotices(root).components.filter(item => item.id.startsWith("maven:"));
  assert.deepEqual(runtime.map(item => `maven:${item.id}`).sort(), catalog.map(item => item.id).sort(), "Android runtime dependency graph changed; refresh notices");
  for (const item of runtime) {
    const expected = catalog.find(component => component.id === `maven:${item.id}`);
    assert.equal(inputDigest(item.pom), expected.metadata_sha256, `Android POM changed: ${item.id}`);
    assert.deepEqual(item.notices.map(notice => inputDigest(notice.text)).sort(), expected.artifact_notice_sha256, `Android embedded notices changed: ${item.id}`);
  }
}

if (import.meta.main) {
  assert.ok(Bun.argv.length === 2 || Bun.argv.length === 4 && Bun.argv[2] === "--output", "Expected --output DIRECTORY or no arguments");
  if (Bun.argv[3]) writeNotices(resolve(Bun.argv[3]));
  else console.log(`Verified ${verifyNotices().components.length} third-party components.`);
}
