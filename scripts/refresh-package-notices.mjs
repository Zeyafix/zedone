import assert from "node:assert/strict";
import { readFileSync, readdirSync, writeFileSync, existsSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { parseArgs } from "node:util";
import { inputDigest, noticeInputs, renderNotices } from "./package-notices.mjs";

const root = resolve(import.meta.dir, "..");
const { values } = parseArgs({ args: Bun.argv.slice(2), options: { windows: { type: "string" }, android: { type: "string" }, runtime: { type: "string" } }, strict: true });
for (const key of ["windows", "android"]) assert.ok(values[key], `--${key} required`);
const supplements = JSON.parse(readFileSync(resolve(root, "packaging/legal/supplements.json"), "utf8"));
const components = new Map();
const read = path => readFileSync(path, "utf8").replace(/\r\n/g, "\n");
function texts(directory, prefix = "", depth = 0) {
  return readdirSync(directory, { withFileTypes: true }).sort((a, b) => a.name.localeCompare(b.name, "en")).flatMap(entry => {
    const path = join(directory, entry.name), name = prefix + entry.name;
    if (entry.isFile() && /^(licen[sc]e|copying|notice|copyright)([._-]|$)/i.test(entry.name)) return [{ name, text: read(path) }];
    if (entry.isDirectory() && depth < 4 && !["node_modules", ".git", "target", "tests", "test", "examples"].includes(entry.name)) return texts(path, `${name}/`, depth + 1);
    return [];
  });
}
for (const platform of ["windows", "android"]) {
  const metadata = JSON.parse(read(values[platform]));
  const ids = new Set(metadata.resolve.nodes.map(node => node.id));
  for (const pkg of metadata.packages.filter(pkg => pkg.source && ids.has(pkg.id))) {
    assert.ok(pkg.source.startsWith("registry+"), "Review non-registry dependency notices explicitly");
    const id = `cargo:${pkg.name}@${pkg.version}`;
    if (components.has(id)) continue;
    const notices = texts(dirname(pkg.manifest_path));
    if (supplements[id]) notices.push(...supplements[id]);
    assert.ok(notices.length, `Missing notices: ${id}`);
    components.set(id, { id, license: pkg.license, source: `https://crates.io/api/v1/crates/${pkg.name}/${pkg.version}/download`, notices });
  }
}
function javascript(name, importer) {
  let directory = importer;
  while (!existsSync(join(directory, "node_modules", name, "package.json"))) {
    const parent = dirname(directory);
    assert.notEqual(directory, parent, `Missing installed dependency: ${name}`);
    directory = parent;
  }
  directory = join(directory, "node_modules", name);
  const pkg = JSON.parse(read(join(directory, "package.json"))), id = `npm:${pkg.name}@${pkg.version}`;
  if (components.has(id)) return;
  const notices = texts(directory);
  assert.ok(notices.length && pkg.license, `Missing JS notices: ${id}`);
  components.set(id, { id, license: typeof pkg.license === "string" ? pkg.license : pkg.license.type, source: `https://registry.npmjs.org/${pkg.name}/-/${pkg.name.split("/").at(-1)}-${pkg.version}.tgz`, notices });
  for (const dependency of Object.keys(pkg.dependencies || {}).sort()) javascript(dependency, directory);
}
for (const name of Object.keys(JSON.parse(read(resolve(root, "package.json"))).dependencies || {}).sort()) javascript(name, root);
const runtimeItems = values.runtime ? JSON.parse(read(values.runtime)) : [];
for (const item of runtimeItems) {
  const extra = supplements[`maven:${item.id}`] || [];
  const licenseBlock = /<licenses>([\s\S]*?)<\/licenses>/.exec(item.pom)?.[1]
    || extra.map(value => /<licenses>([\s\S]*?)<\/licenses>/.exec(value.text)?.[1]).find(Boolean);
  const names = [...(licenseBlock || "").matchAll(/<name>([\s\S]*?)<\/name>/g)].map(match => match[1].trim());
  assert.ok(names.length && names.every(name => /apache|android software development kit|ML Kit Terms of Service/i.test(name) || name === "BSD License" && extra.length), `Review Maven license: ${item.id}: ${names.join(", ")}`);
  const notices = [{ name: "Published POM license declaration", text: licenseBlock }, ...item.notices, ...extra];
  if (names.some(name => /apache/i.test(name))) notices.push({ name: "Apache-2.0", text: read(resolve(root, "packaging/legal/Apache-2.0.txt")) });
  else notices.push({ name: "Google Android services terms", text: read(resolve(root, "packaging/legal/ANDROID-SERVICES.txt")) });
  components.set(`maven:${item.id}`, { id: `maven:${item.id}`, license: names.join("; "), source: item.id.startsWith("com.google.") || item.id.startsWith("androidx.") ? "https://maven.google.com/" : "https://repo.maven.apache.org/maven2/", metadata_sha256: inputDigest(item.pom), artifact_notice_sha256: item.notices.map(notice => inputDigest(notice.text)).sort(), notices });
}
const catalog = { schema: 1, inputs: Object.fromEntries(noticeInputs.map(path => [path, inputDigest(readFileSync(resolve(root, path)))])), components: [...components.values()].sort((a, b) => a.id.localeCompare(b.id, "en")) };
writeFileSync(resolve(root, "packaging/legal/components.json"), JSON.stringify(catalog, null, 2) + "\n");
writeFileSync(resolve(root, "packaging/legal/THIRD_PARTY_NOTICES.txt"), renderNotices(catalog));
console.log(`Generated notices for ${catalog.components.length} components.`);
