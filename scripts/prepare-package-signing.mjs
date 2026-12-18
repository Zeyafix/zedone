import assert from "node:assert/strict";
import { writeFileSync, existsSync } from "node:fs";
import { resolve } from "node:path";

const { PACKAGE_CHANNEL: channel, KEYSTORE: value, ALIAS: alias, CERTIFICATE: certificate, RUNNER_TEMP: temporary } = process.env;
assert.ok(["nightly", "stable"].includes(channel) && temporary);
assert.ok(value && /^[A-Za-z0-9+/]+={0,2}$/.test(value), "Signing keystore secret is missing or invalid");
assert.match(alias || "", /^[A-Za-z0-9_.-]+$/);
assert.match(certificate || "", /^[a-fA-F0-9]{64}$/);
const keystore = resolve(temporary, "zedone-package.jks");
assert.ok(!existsSync(keystore), "Signing path already exists");
writeFileSync(keystore, Buffer.from(value, "base64"), { mode: 0o600, flag: "wx" });
writeFileSync("docs/reports/package-signing.json", JSON.stringify({ channel, keystore, alias, certificate_sha256: certificate.toLowerCase() }), { mode: 0o600, flag: "wx" });
