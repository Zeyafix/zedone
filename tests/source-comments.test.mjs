import { test, expect } from "bun:test";
import { mkdtempSync, mkdirSync, writeFileSync, readFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { resolve, dirname, sep } from "node:path";
import { comments, checkSources, watched, withoutComments } from "../scripts/source-comments.mjs";

const cases = [
  ["a.rs", 'fn f() {} // trailing\n/// doc\n/* outer /* inner */ end */', 3],
  ["a.rs", 'fn f<\'a>(s: &\'a str) { let a = r###"/* text */ // text"###; let b = b"//"; let c = \'/\'; }', 0],
  ["a.ts", 'const a = "https://host/*"; const r = /https?:\\/\\//; const t = `// ${"/*"}`;', 0],
  ["a.ts", 'const t = `${ /* expression */ 1}`; /** doc */ const a = 1; // end', 3],
  ["a.d.ts", '/** API */ export declare const v: number;', 1],
  ["a.xml", '<root><![CDATA[<!-- text -->]]><!-- comment --></root>', 1],
  ["a.kt", 'val a = "//"; val b = """/* text */"""; /* a /* b */ c */ // end', 2],
  ["a.kt", 'val a = "${ /* expression */ 1 }"; val b = """${ /* nested */ "// text" }"""', 2],
  ["a.java", 'String s = "https://host"; /* comment */', 1],
  ["a.sql", "select '-- text', '/* text */', 'it''s -- text'; -- comment\n/* block */", 2],
  ["a.sh", '#!/bin/sh\na="https://host/#text"\n# comment\necho hi # end\ncat <<\'TEXT\'\n# data\nTEXT\n', 2],
  ["a.sh", 'a="$(printf x # command\n)"\nb=`printf y # legacy\n`\nc=${missing:- # data}\n', 2],
  ["a.ps1", '#Requires -Version 7.0\n$a = "# text"\n<# block #>\nWrite-Output $a # comment', 2],
  ["a.pro", '# comment\n-keep class app.Main # end', 2],
  ["a.pro", '-injars "libs/#data.jar"', 0],
  ["a.iss", '[Setup]\nAppPublisherURL=https://example.org/\n; forbidden\n[Code]\nvar S: String;\nS := \'{app} and it\'\'s // data\'; { forbidden } (* forbidden *) // forbidden', 4],
  ["a.iss", '#define Name "https://example.org" // forbidden\n[Setup]\nAppName={#Name}\n[Files]\nSource: "a"; DestDir: "{app}"', 1],
];

for (const [file, text, count] of cases) test(`distinguishes comments and data in ${file}: ${text.slice(0, 35)}`, () => {
  expect(comments(text, file)).toHaveLength(count);
  expect(comments(withoutComments(text, file), file)).toHaveLength(0);
});

test("rejects comments in new sources and preserves non-policy exclusions", () => {
  const root = mkdtempSync(resolve(tmpdir(), "zedone-comment-policy-"));
  try {
    mkdirSync(resolve(root, "client"), { recursive: true });
    writeFileSync(resolve(root, "client/new.ts"), 'export const url = "https://host";');
    expect(checkSources(root)).toContain("client/new.ts");
    writeFileSync(resolve(root, "client/new.ts"), "// forbidden\nexport const value = 1;");
    expect(() => checkSources(root)).toThrow("client/new.ts:1");
    writeFileSync(resolve(root, "client/new.ts"), "export const value = 1;");
    mkdirSync(resolve(root, ".reports"));
    writeFileSync(resolve(root, ".reports/example.ts"), "// non-policy path example");
    expect(checkSources(root)).toEqual(["client/new.ts"]);
  } finally { rmSync(root, { recursive: true, force: true }); }
});

const impact = Bun.YAML.parse(readFileSync(new URL("./fixtures/source-comments-impact.yaml", import.meta.url), "utf8"));
for (const scenario of impact.cases) test(`PR impact: ${scenario.id}`, () => {
  const root = mkdtempSync(resolve(tmpdir(), "zedone-comment-impact-"));
  try {
    const file = resolve(root, scenario.file);
    expect(file.startsWith(root + sep)).toBe(true);
    mkdirSync(dirname(file), { recursive: true });
    writeFileSync(file, scenario.source);
    if (scenario.expected === "rejected") expect(() => checkSources(root)).toThrow(scenario.diagnostic);
    else {
      expect(scenario.expected).toBe("accepted");
      expect(() => checkSources(root)).not.toThrow();
    }
    if (scenario.recovery_source !== undefined) {
      writeFileSync(file, scenario.recovery_source);
      expect(() => checkSources(root)).not.toThrow();
    }
  } finally { rmSync(root, { recursive: true, force: true }); }
});

test("scoped Cargo comment checks watch only the target crate without cross-crate invalidation", () => {
  const root = mkdtempSync(resolve(tmpdir(), "zedone-comment-scope-"));
  try {
    mkdirSync(resolve(root, "crates/core/src"), { recursive: true });
    mkdirSync(resolve(root, "crates/ui/src"), { recursive: true });
    mkdirSync(resolve(root, "scripts"), { recursive: true });
    writeFileSync(resolve(root, "crates/core/src/lib.rs"), "pub fn core() {}\n");
    writeFileSync(resolve(root, "crates/ui/src/lib.rs"), "// forbidden outside core scope\npub fn ui() {}\n");
    writeFileSync(resolve(root, "scripts/helper.ps1"), "# forbidden outside core scope\nWrite-Output 1\n");

    const coreWatched = watched(root, "crates/core");
    expect(coreWatched.files).toEqual(["crates/core/src/lib.rs"]);
    expect(coreWatched.directories).toEqual(["crates/core", "crates/core/src"]);
    expect(checkSources(root, { scope: "crates/core" })).toEqual(["crates/core/src/lib.rs"]);
    expect(() => checkSources(root, { scope: "crates/ui" })).toThrow("crates/ui/src/lib.rs:1");
    expect(() => checkSources(root)).toThrow("crates/ui/src/lib.rs:1");
  } finally { rmSync(root, { recursive: true, force: true }); }
});

test("source-comments CLI --cargo scopes rerun directives to CARGO_MANIFEST_DIR", () => {
  const repoRoot = resolve(import.meta.dir, "..");
  const coreManifest = resolve(repoRoot, "crates/core");
  const result = Bun.spawnSync([process.execPath, resolve(repoRoot, "scripts/source-comments.mjs"), "--cargo"], {
    cwd: repoRoot,
    env: { ...process.env, CARGO_MANIFEST_DIR: coreManifest },
    stdout: "pipe",
    stderr: "pipe",
  });
  expect(result.exitCode).toBe(0);
  const lines = result.stdout.toString().trim().split(/\r?\n/);
  expect(lines).toContain("cargo:rerun-if-changed=src");
  expect(lines.some(line => line.includes("comment-policy.json"))).toBe(true);
  expect(lines.some(line => line.includes("adapters") || line.includes("shell"))).toBe(false);
});
