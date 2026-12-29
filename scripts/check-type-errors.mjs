import assert from "node:assert/strict";
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";

const root = resolve(import.meta.dirname, "..");
assert.equal(process.argv.length, 2, "Expected no arguments");
const configPath = resolve(root, "tsconfig.contract.json");
const fixture = resolve(root, "tests/type-errors/product.ts");
const expected = JSON.parse(readFileSync(fixture + ".json", "utf8"));
const tsc = resolve(root, "node_modules/typescript/bin/tsc");

const tempDir = mkdtempSync(join(tmpdir(), "zedone-ts-errors-"));
try {
  const tempConfig = join(tempDir, "tsconfig.json");
  writeFileSync(tempConfig, JSON.stringify({
    extends: configPath,
    include: [fixture],
  }));
  const result = Bun.spawnSync([process.execPath, tsc, "-p", tempConfig, "--noEmit", "--pretty", "false"], {
    cwd: root,
    stdin: "ignore",
    stdout: "pipe",
    stderr: "pipe",
  });
  assert.ok(!result.signalCode, "TypeScript check interrupted");
  assert.notEqual(result.exitCode, 0, "Expected negative type fixture to fail compilation");
  const combined = `${result.stdout.toString()}\n${result.stderr.toString()}`;
  const diagnostics = [];
  for (const rawLine of combined.split(/\r?\n/)) {
    const line = rawLine.trimEnd();
    const match = /^(.+?)\((\d+),(\d+)\): error TS(\d+):/.exec(line);
    if (match) {
      diagnostics.push({
        file: resolve(root, match[1]),
        line: Number(match[2]),
        code: Number(match[4]),
        text: line,
      });
    } else if (/^error TS\d+:/.test(line)) {
      throw new Error(`Unexpected global TypeScript error: ${line}`);
    }
  }
  const unrelated = diagnostics.filter(d => d.file.toLowerCase() !== fixture.toLowerCase());
  assert.deepEqual(unrelated.map(d => d.text), [], "Unexpected TypeScript errors outside the negative fixture");
  const actual = diagnostics.map(d => ({ line: d.line, code: d.code }));
  assert.deepEqual(actual, expected, "Every negative type assertion must produce its expected compiler diagnostic");
  console.log(`Product TypeScript rejects ${actual.length} invalid calls/shapes.`);
} finally {
  rmSync(tempDir, { recursive: true, force: true });
}
