import assert from "node:assert/strict";
import { randomUUID as defaultRandomUUID } from "node:crypto";
import { cp, mkdtemp, rm, symlink } from "node:fs/promises";
import { tmpdir } from "node:os";
import { basename, dirname, relative, resolve } from "node:path";
import { checkChannelPair as defaultCheckChannelPair } from "./check-channel-pair.mjs";
import { withoutComments } from "./source-comments.mjs";

const defaultRoot = resolve(import.meta.dir, "..");
export const PRODUCT_MODES = Object.freeze([
  undefined,
  "--write-openapi",
  "--check-openapi",
  "--write-types",
  "--check-types",
  "--host-tests",
  "--host-build",
  "--android",
  "--android-native",
  "--android-prepare",
  "--android-runtime",
  "--android-x86_64",
  "--android-arm64",
  "--android-abi",
]);
export const SEARCH_PROBE = "cards::tests::search::search_thousand_card_probe_uses_authoritative_graph_without_an_index";
export const ISOLATED_TEST_ARGS = Object.freeze(["--ignored", "--exact", "--nocapture", "--test-threads=1"]);
export const HOST_CI_GUARD_SCRIPTS = Object.freeze([
  "scripts/check-host-ci-suites.mjs",
  "scripts/check-ci-rust.mjs",
]);

function requireSearchProbe(output, log) {
  log(output);
  const results = [...output.matchAll(/test result: (\w+)\. (\d+) passed; (\d+) failed;/g)];
  assert.ok(results.every(result => result[1] === "ok" && Number(result[3]) === 0), "Search probe must not fail");
  assert.equal(results.reduce((count, result) => count + Number(result[2]), 0), 1, "Exactly one search probe must pass");
}

export async function checkWithClients(checkNative, label, {
  root = defaultRoot,
  execPath = process.execPath,
  env = { ...process.env, CARGO_TARGET_DIR: resolve(root, "target") },
  spawn = Bun.spawn,
  log = console.log,
} = {}) {
  const command = [execPath, "test", resolve(root, "tests/commands.test.ts")];
  log(`> ${command.join(" ")}`);
  const clients = spawn(command, { cwd: root, env, stdin: "ignore", stdout: "inherit", stderr: "inherit" });
  const results = await Promise.allSettled([
    clients.exited.then(code => {
      assert.ok(!clients.signalCode, "Client tests interrupted");
      assert.equal(code, 0, "Client tests failed");
    }),
    Promise.resolve().then(checkNative),
  ]);
  const errors = results.filter(result => result.status === "rejected").map(result => result.reason);
  if (errors.length) throw new AggregateError(errors, label);
}

export async function runProductCheck({
  mode,
  root = defaultRoot,
  bunVersion = Bun.version,
  execPath = process.execPath,
  platform = process.platform,
  env: baseEnv = process.env,
  spawn = Bun.spawn,
  spawnSync = Bun.spawnSync,
  readFileText = path => Bun.file(path).text(),
  readFileBytes = async path => Buffer.from(await Bun.file(path).arrayBuffer()),
  fileExists = path => Bun.file(path).exists(),
  writeFile = (path, content) => Bun.write(path, content),
  randomUUID = defaultRandomUUID,
  checkUnsafe: checkUnsafeOverride,
  checkContracts: checkContractsOverride,
  checkChannelPair = defaultCheckChannelPair,
  log = console.log,
  writeStderr = data => process.stderr.write(data),
} = {}) {
  const versions = JSON.parse(await readFileText(resolve(root, "scripts/environment-versions.json")));
  assert.equal(bunVersion, versions.bun, "Use pinned Bun");
  assert.ok(PRODUCT_MODES.includes(mode), `Unknown product check mode: ${mode}`);
  const env = { ...baseEnv, CARGO_TARGET_DIR: resolve(root, "target") };
  const suffix = platform === "win32" ? ".exe" : "";
  const cargo = args => ["cargo", `+${versions.rust}`, ...args];
  const locked = ["--locked", "--offline"];

  function run(command, { cwd = root, extraEnv = {}, capture = false, failure = false } = {}) {
    log(`> ${command.join(" ")}`);
    const result = spawnSync(command, {
      cwd, env: { ...env, ...extraEnv }, stdin: "ignore",
      stdout: capture || failure ? "pipe" : "inherit",
      stderr: failure ? "pipe" : "inherit",
    });
    assert.ok(!result.signalCode, `Command interrupted: ${command[0]}`);
    if (!failure && result.exitCode !== 0 && capture) writeStderr(result.stdout);
    if (!failure) assert.equal(result.exitCode, 0, `Command failed: ${command[0]}`);
    return result;
  }

  const metadata = JSON.parse(run(cargo(["metadata", "--no-deps", "--format-version", "1", ...locked]), { capture: true }).stdout);
  const packages = metadata.packages.filter(pkg => metadata.workspace_members.includes(pkg.id));
  const manifest = Bun.TOML.parse(await readFileText(resolve(root, "Cargo.toml")));
  assert.equal(manifest.workspace.lints.rust.unsafe_code, "forbid");
  for (const pkg of packages) {
    assert.ok(relative(root, pkg.manifest_path).replaceAll("\\", "/").startsWith("crates/"));
    const member = Bun.TOML.parse(await readFileText(pkg.manifest_path));
    assert.equal(member.lints?.workspace, true, `${pkg.name} must inherit workspace lints`);
    assert.ok(!pkg.dependencies.some(dep => dep.name.startsWith("zedone-prototype-")));
    if (pkg.name === "zedone-core") {
      assert.ok(pkg.dependencies.every(dep => ["serde", "serde_json", "utoipa", "icu_casemap", "icu_normalizer", "qrcodegen"].includes(dep.name)), "Review core dependency boundaries before extending them");
    }
  }

  async function defaultCheckUnsafe(targetArgs = [], extraEnv = {}, { checkComments = true } = {}) {
    const temporary = await mkdtemp(resolve(tmpdir(), "zedone-product-unsafe-"));
    try {
      for (const name of ["Cargo.toml", "Cargo.lock", "crates", "api", "LICENSE", "packaging/legal"]) await cp(resolve(root, name), resolve(temporary, name), { recursive: true });
      await cp(resolve(root, "scripts"), resolve(temporary, "scripts"), { recursive: true });
      await symlink(resolve(root, "node_modules"), resolve(temporary, "node_modules"), platform === "win32" ? "junction" : "dir");
      if (checkComments) {
        const commentCheck = cargo(["check", "-p", "zedone-core", "--lib", "--all-features", ...targetArgs, ...locked]);
        run(commentCheck, { cwd: temporary, extraEnv });
        const probe = resolve(temporary, "crates/core/src/comment-policy-probe.rs");
        try {
          await writeFile(probe, "/// Forbidden source documentation.\n");
          const rejected = run(commentCheck, { cwd: temporary, extraEnv, failure: true });
          assert.notEqual(rejected.exitCode, 0, "Cargo accepted a comment in a new source");
          assert.ok(rejected.stderr.toString().includes("crates/core/src/comment-policy-probe.rs:1: comments are forbidden"), "Expected the source comment policy diagnostic");
        } finally { await rm(probe, { force: true }); }
        run(commentCheck, { cwd: temporary, extraEnv });
        log(`New source comment rejected; Cargo recovered after removal ${targetArgs.join(" ")}`);
      }
      const libTargets = [];
      const buildTargets = [];
      const batchTargets = [];
      for (const pkg of packages) {
        for (const target of pkg.targets) {
          assert.ok(target.kind.some(kind => ["lib", "bin", "test", "custom-build"].includes(kind)), `Add unsafe coverage for ${target.kind}`);
          const entry = { pkg, target, file: resolve(temporary, relative(root, target.src_path)) };
          if (target.kind.includes("custom-build")) buildTargets.push(entry);
          else if (target.kind.includes("lib")) libTargets.push(entry);
          else batchTargets.push(entry);
        }
      }
      const workspaceNames = new Set(packages.map(pkg => pkg.name));
      const depsByName = new Map(
        packages.map(pkg => [
          pkg.name,
          new Set(pkg.dependencies.filter(dep => (!dep.kind || dep.kind === "normal") && workspaceNames.has(dep.name)).map(dep => dep.name)),
        ]),
      );
      const depth = new Map();
      function packageDepth(name, stack = new Set()) {
        if (depth.has(name)) return depth.get(name);
        assert.ok(!stack.has(name), `Cyclic workspace dependency: ${name}`);
        stack.add(name);
        let maxDep = 0;
        for (const dep of depsByName.get(name) || []) maxDep = Math.max(maxDep, packageDepth(dep, stack) + 1);
        stack.delete(name);
        depth.set(name, maxDep);
        return maxDep;
      }
      for (const name of workspaceNames) packageDepth(name);
      libTargets.sort((a, b) => depth.get(b.pkg.name) - depth.get(a.pkg.name) || a.pkg.name.localeCompare(b.pkg.name));

      async function checkBatch(entries, args, label) {
        if (!entries.length) return;
        const originals = new Map();
        try {
          for (const { file } of entries) {
            if (originals.has(file)) continue;
            const original = await readFileText(file);
            originals.set(file, original);
            await writeFile(file, `${original}\n#[allow(unsafe_code)]\nunsafe fn p03_01_forbidden() {}\n`);
          }
          const result = run(cargo([...args, "--all-features", "--keep-going", ...targetArgs, ...locked, "--message-format=json"]), { cwd: temporary, extraEnv, failure: true });
          const messages = result.stdout.toString().split("\n").filter(Boolean).map(line => JSON.parse(line));
          assert.notEqual(result.exitCode, 0, `Unsafe compiled in ${label}`);
          for (const { pkg, target, file } of entries) {
            assert.ok(messages.some(item => item.reason === "compiler-message" && item.target?.name === target.name && resolve(item.target.src_path).toLowerCase() === file.toLowerCase() && item.message.level === "error" && item.message.code?.code === "unsafe_code"), `Expected unsafe_code diagnostic in ${target.name}`);
            log(`unsafe rejected: ${pkg.name}/${target.name} ${targetArgs.join(" ")}`);
          }
        } finally {
          for (const [file, original] of originals) await writeFile(file, original);
        }
      }

      await checkBatch(batchTargets, ["check", "--workspace", "--bins", "--tests"], "workspace bin/test batch");
      for (const { pkg, target, file } of libTargets) {
        const original = await readFileText(file);
        try {
          await writeFile(file, `${original}\n#[allow(unsafe_code)]\nunsafe fn p03_01_forbidden() {}\n`);
          const result = run(cargo(["check", "-p", pkg.name, "--lib", "--all-features", ...targetArgs, ...locked, "--message-format=json"]), { cwd: temporary, extraEnv, failure: true });
          const messages = result.stdout.toString().split("\n").filter(Boolean).map(line => JSON.parse(line));
          assert.notEqual(result.exitCode, 0, `Unsafe compiled in ${target.name}`);
          assert.ok(messages.some(item => item.reason === "compiler-message" && item.target?.name === target.name && resolve(item.target.src_path).toLowerCase() === file.toLowerCase() && item.message.level === "error" && item.message.code?.code === "unsafe_code"), `Expected unsafe_code diagnostic in ${target.name}`);
          log(`unsafe rejected: ${pkg.name}/${target.name} ${targetArgs.join(" ")}`);
        } finally {
          await writeFile(file, original);
        }
      }
      await checkBatch(buildTargets, ["check", "--workspace", "--lib"], "workspace build script batch");
    } finally {
      assert.equal(dirname(temporary), resolve(tmpdir()));
      assert.ok(basename(temporary).startsWith("zedone-product-unsafe-"));
      await rm(temporary, { recursive: true });
    }
  }

  async function defaultCheckContracts() {
    const generated = run(cargo(["run", "--quiet", "--bin", "export-contract", ...locked]), { capture: true }).stdout;
    const artifactPath = resolve(root, "api/openapi.json");
    if (mode === "--write-openapi") {
      await writeFile(artifactPath, generated);
      log("Generated api/openapi.json from Rust.");
    } else {
      assert.ok(await fileExists(artifactPath), "Generate api/openapi.json first");
      assert.ok(generated.equals(await readFileBytes(artifactPath)), "api/openapi.json is stale; run bun scripts/check-product.mjs --write-openapi");
      log("Product OpenAPI matches Rust.");
    }

    if (mode !== "--write-openapi") {
      const { default: openapiTS, astToString } = await import("openapi-typescript");
      const types = withoutComments(astToString(await openapiTS(JSON.parse(generated.toString()), { arrayLength: true })), "schema.d.ts");
      const typesPath = resolve(root, "api/schema.d.ts");
      const { default: Ajv } = await import("ajv/dist/2020.js");
      const { default: standalone } = await import("ajv/dist/standalone/index.js");
      const openapi = JSON.parse(generated.toString());
      const schemas = JSON.parse(JSON.stringify(openapi.components.schemas)
        .replaceAll("#/components/schemas/", "#/$defs/"));
      const archiveByteLimit = openapi["x-archive-byte-limit"];
      assert.ok(Number.isSafeInteger(archiveByteLimit) && archiveByteLimit > 0, "Rust archive byte limit extension required");
      const archiveUploadChunkBytes = openapi["x-archive-upload-chunk-bytes"];
      assert.ok(Number.isSafeInteger(archiveUploadChunkBytes) && archiveUploadChunkBytes > 0, "Rust archive upload chunk limit extension required");
      const archivePattern = schemas.ImportSpace.properties.archive.pattern;
      assert.equal(archivePattern, `^([0-9a-f]{2}){1,${archiveByteLimit}}(?![\\s\\S])`);
      assert.equal(schemas.WriteArchiveUpload.properties.chunk.maxLength, archiveUploadChunkBytes * 2);
      function compileArchivePatterns(schema) {
        if (!schema || typeof schema !== "object") return;
        if (schema.type === "string" && schema.pattern === archivePattern) {
          delete schema.pattern;
          schema.archiveBytes = archiveByteLimit;
        }
        for (const value of Object.values(schema)) compileArchivePatterns(value);
      }
      compileArchivePatterns(schemas);
      const { _ } = await import("ajv/dist/compile/codegen/index.js");
      const ajv = new Ajv({ strict: false, validateFormats: false, code: { source: true, esm: true, lines: true } });
      ajv.addKeyword({
        keyword: "archiveBytes", type: "string", schemaType: "number",
        code(context) {
          const { data, schemaCode } = context;
          context.fail(_`${data}.length < 2 || ${data}.length > ${schemaCode} * 2 || ${data}.length % 2 !== 0 || /[^0-9a-f]/.test(${data})`);
        },
      });
      const routes = Object.entries(openapi.paths).map(([path, item]) => ({
        operation: path.slice("/v1/commands/".length),
        request: item.post.requestBody.content["application/json"].schema.$ref.split("/").at(-1),
        response: item.post.responses["200"].content["application/json"].schema.$ref.split("/").at(-1),
      })).sort((a, b) => a.operation.localeCompare(b.operation));
      const commandResponseTimeoutMs = openapi["x-command-response-timeout-ms"];
      assert.ok(Number.isSafeInteger(commandResponseTimeoutMs) && commandResponseTimeoutMs > 0, "Rust command response deadline required");
      const requestLimits = openapi["x-request-limits"];
      assert.ok(requestLimits && typeof requestLimits === "object", "Rust request body limits required");
      const defaultRequestByteLimit = requestLimits.default_bytes;
      assert.ok(Number.isSafeInteger(defaultRequestByteLimit) && defaultRequestByteLimit > 0, "Rust default request body limit required");
      const operationSet = new Set(routes.map(route => route.operation));
      const operationRequestLimits = Object.entries(requestLimits.operations || {}).sort(([a], [b]) => a.localeCompare(b));
      for (const [operation, limit] of operationRequestLimits) {
        assert.ok(operationSet.has(operation), `Unknown request limit operation: ${operation}`);
        assert.ok(Number.isSafeInteger(limit) && limit > 0, `Invalid request limit for ${operation}`);
      }
      const requestLimitMapping = operationRequestLimits.map(([operation, limit]) => `  ${JSON.stringify(operation)}: ${limit}`).join(",\n");
      const responses = [...new Set(routes.map(route => route.response))];
      ajv.addSchema({ $id: "zedone.responses", $defs: schemas });
      const checks = Object.fromEntries(responses.map(name => [name, `zedone.responses#/$defs/${name}`]));
      const mapping = routes.map(route => `${JSON.stringify(route.operation)}: ${route.response}`).join(",\n");
      const validator = standalone(ajv, checks) + `\nexport const archiveByteLimit = ${archiveByteLimit};\nexport const archiveUploadChunkBytes = ${archiveUploadChunkBytes};\nexport const commandResponseTimeoutMs = ${commandResponseTimeoutMs};\nexport const defaultRequestByteLimit = ${defaultRequestByteLimit};\nexport const operationRequestByteLimits = Object.freeze({\n${requestLimitMapping}\n});\nexport function requestByteLimit(operation) {\n  return Object.hasOwn(operationRequestByteLimits, operation) ? operationRequestByteLimits[operation] : defaultRequestByteLimit;\n}\nconst responseValidators = Object.freeze({\n${mapping}\n});\nexport const operations = Object.freeze(Object.keys(responseValidators));\nexport default function validate(value, operation) {\n  if (operation !== undefined) return Object.hasOwn(responseValidators, operation) && responseValidators[operation](value);\n  return Object.values(responseValidators).some(check => check(value));\n}\n`;
      assert.ok(!validator.includes("require(") && !validator.includes("import "), "Validator must remain browser standalone");
      const validatorTypes = 'import type { components } from "./schema";\n'
        + `export type Operation = ${routes.map(route => JSON.stringify(route.operation)).join(" | ")};\n`
        + `export type Parameters = {\n${routes.map(route => `  ${JSON.stringify(route.operation)}: components["schemas"][${JSON.stringify(route.request)}]["parameters"];`).join("\n")}\n};\n`
        + `export type Results = {\n${routes.map(route => `  ${JSON.stringify(route.operation)}: Extract<components["schemas"][${JSON.stringify(route.response)}], { status: "ok" }>["result"];`).join("\n")}\n};\n`
        + `export type Response = ${responses.map(name => `components["schemas"][${JSON.stringify(name)}]`).join(" | ")};\n`
        + 'export const archiveByteLimit: number;\nexport const archiveUploadChunkBytes: number;\nexport const commandResponseTimeoutMs: number;\nexport const defaultRequestByteLimit: number;\nexport const operationRequestByteLimits: Readonly<Partial<Record<Operation, number>>>;\nexport function requestByteLimit(operation: Operation): number;\nexport const operations: readonly Operation[];\nexport default function validate(value: unknown, operation?: Operation): value is Response;\n';
      if (mode === "--write-types") {
        await writeFile(typesPath, types);
        await writeFile(resolve(root, "api/validate-response.js"), validator);
        await writeFile(resolve(root, "api/validate-response.d.ts"), validatorTypes);
        log("Generated api/schema.d.ts from Rust/OpenAPI.");
      } else {
        assert.ok(await fileExists(typesPath) && await readFileText(typesPath) === types,
          "api/schema.d.ts is missing or stale; run bun scripts/check-product.mjs --write-types");
        log("Product TypeScript matches Rust/OpenAPI.");
        assert.equal(await readFileText(resolve(root, "api/validate-response.js")), validator,
          "Response validator is stale; run --write-types");
        assert.equal(await readFileText(resolve(root, "api/validate-response.d.ts")), validatorTypes,
          "Response validator types are stale; run --write-types");
      }
      run([execPath, resolve(root, "node_modules/typescript/bin/tsc"), "-p", "tsconfig.contract.json"]);
      run([execPath, "scripts/check-type-errors.mjs"]);
    }
    return generated;
  }

  const checkUnsafe = checkUnsafeOverride || defaultCheckUnsafe;
  const checkContracts = checkContractsOverride || defaultCheckContracts;

  if (!mode || mode === "--host-tests") {
    run([execPath, resolve(root, "scripts/source-comments.mjs")]);
    run([execPath, "test", resolve(root, "tests/source-comments.test.mjs")]);
    for (const guard of HOST_CI_GUARD_SCRIPTS) run([execPath, resolve(root, guard)]);
    await checkWithClients(async () => {
      for (const args of [
        ["fmt", "--all", "--", "--check"],
        ["clippy", "--workspace", "--all-targets", "--all-features", ...locked, "--", "-D", "warnings"],
        ["test", "--workspace", "--all-features", ...locked],
      ]) run(cargo(args));
    }, "Host product checks failed", { root, execPath, env, spawn, log });
    requireSearchProbe(run(cargo(["test", "--workspace", "--all-features", ...locked, SEARCH_PROBE, "--", ...ISOLATED_TEST_ARGS]), { capture: true }).stdout.toString(), log);
    run([
      execPath,
      "test",
      resolve(root, "tests/impact.test.mjs"),
      resolve(root, "tests/native-ui-runner.test.mjs"),
      resolve(root, "tests/native-automation.test.mjs"),
      resolve(root, "tests/android-package.test.mjs"),
    ]);
    run([execPath, resolve(root, "scripts/impact.mjs"), "--check", "--core"]);
  }
  if (!mode || mode === "--host-build") {
    run(cargo(["build", "--workspace", "--lib", "--bins", "--all-features", "--release", ...locked]));
    await checkUnsafe();
  }

  const generated = ["--host-build", "--android-runtime", "--android-x86_64", "--android-arm64", "--android-abi"].includes(mode) ? undefined : await checkContracts();

  if (mode?.startsWith("--android")) {
    const serial = env.ANDROID_SERIAL;
    const runtime = !["--android-prepare", "--android-x86_64", "--android-arm64", "--android-abi"].includes(mode);
    if (runtime) assert.match(serial || "", /^emulator-\d+$/, "Explicit test emulator required");
    assert.ok(env.ANDROID_HOME && env.NDK_HOME, "ANDROID_HOME and NDK_HOME required");
    assert.ok((await readFileText(resolve(env.NDK_HOME, "source.properties"))).includes(versions.android.ndk));
    const adb = resolve(env.ANDROID_HOME, `platform-tools/adb${suffix}`);
    const device = (...args) => run([adb, "-s", serial, ...args], { capture: true }).stdout.toString().replaceAll("\r\n", "\n");
    if (runtime) for (const [property, expected] of [["ro.kernel.qemu", "1"], ["ro.build.version.sdk", "33"], ["ro.product.cpu.abi", "x86_64"]]) {
      assert.equal(device("shell", "getprop", property).trim(), expected);
    }
    const host = platform === "win32" ? "windows-x86_64" : platform === "darwin" ? "darwin-x86_64" : "linux-x86_64";
    const tools = resolve(env.NDK_HOME, `toolchains/llvm/prebuilt/${host}/bin`);
    const linker = resolve(tools, `clang${suffix}`);
    const targetEnv = target => {
      const prefix = `CARGO_TARGET_${target.replaceAll("-", "_").toUpperCase()}`;
      const lower = target.replaceAll("-", "_");
      return {
        [`CC_${lower}`]: linker,
        [`AR_${lower}`]: resolve(tools, `llvm-ar${suffix}`),
        [`CFLAGS_${lower}`]: `--target=${target}33`,
        [`${prefix}_LINKER`]: linker,
        [`${prefix}_RUSTFLAGS`]: `-C link-arg=--target=${target}33`,
      };
    };
    if (mode === "--android-prepare") {
      const extraEnv = targetEnv("x86_64-linux-android");
      run(cargo(["build", "--workspace", "--lib", "--bins", "--all-features", "--release", "--target", "x86_64-linux-android", ...locked]), { extraEnv });
      run(cargo(["test", "--workspace", "--all-features", "--no-run", "--target", "x86_64-linux-android", ...locked]), { extraEnv });
      run(cargo(["test", "-p", "zedone-adapters", "--lib", "--no-run", ...locked]));
      log("Android product --android-prepare: host contracts, x86_64 release/tests and paired host probe built.");
      return;
    }
    if (mode === "--android-abi") {
      const arm64Env = targetEnv("aarch64-linux-android");
      run(cargo(["build", "--workspace", "--lib", "--bins", "--all-features", "--release", "--target", "aarch64-linux-android", ...locked]), { extraEnv: arm64Env });
      await checkUnsafe(["--target", "aarch64-linux-android"], arm64Env, { checkComments: false });
      log("Android product --android-abi: aarch64 release and Android unsafe check passed.");
      return;
    }
    const targets = ["--android-native", "--android-runtime", "--android-x86_64"].includes(mode) ? ["x86_64-linux-android"]
      : mode === "--android-arm64" ? ["aarch64-linux-android"]
      : ["x86_64-linux-android", "aarch64-linux-android"];
    for (const target of targets) {
      const extraEnv = targetEnv(target);
      run(cargo(["build", "--workspace", "--lib", "--bins", "--all-features", "--release", "--target", target, ...locked]), { extraEnv });
      if (mode !== "--android-runtime") await checkUnsafe(["--target", target], extraEnv);
      if (!runtime || target !== "x86_64-linux-android") continue;
      const result = run(cargo(["test", "--workspace", "--all-features", "--no-run", "--message-format=json", "--target", target, ...locked]), { extraEnv, capture: true });
      const tests = result.stdout.toString().split("\n").filter(Boolean).map(line => JSON.parse(line))
        .filter(item => item.reason === "compiler-artifact" && item.profile.test && item.executable);
      assert.ok(tests.length > 0, "Expected native test binaries");
      const remote = `/data/local/tmp/zedone-product-${randomUUID()}`;
      device("shell", "mkdir", remote);
      try {
        device("push", resolve(root, `target/${target}/release/zedone`), `${remote}/zedone`);
        device("shell", "chmod", "700", `${remote}/zedone`);
        for (const [index, test] of tests.entries()) {
          const executable = `${remote}/test-${index}`;
          device("push", test.executable, executable);
          device("shell", "chmod", "700", executable);
          const output = device("shell", `TMPDIR=${remote}`, `ZEDONE_TEST_CLI=${remote}/zedone`, executable);
          log(output);
          assert.ok(output.includes("test result: ok."));
        }
        const storageIndex = tests.findIndex(item => item.target.name === "zedone_storage");
        assert.ok(storageIndex >= 0, "Isolated search probe test binary required");
        requireSearchProbe(device("shell", `TMPDIR=${remote}`, `ZEDONE_TEST_CLI=${remote}/zedone`, `${remote}/test-${storageIndex}`, SEARCH_PROBE, ...ISOLATED_TEST_ARGS), log);
        const hostArtifacts = run(cargo(["test", "-p", "zedone-adapters", "--lib", "--no-run", "--message-format=json", ...locked]), { capture: true })
          .stdout.toString().split("\n").filter(Boolean).map(line => JSON.parse(line));
        const hostBinary = hostArtifacts.find(item => item.reason === "compiler-artifact" && item.profile.test && item.target.name === "zedone_adapters" && item.executable)?.executable;
        const androidIndex = tests.findIndex(item => item.target.name === "zedone_adapters");
        assert.ok(hostBinary && androidIndex >= 0, "Channel probe test binaries required");
        await checkChannelPair({ root, env, hostBinary, androidBinary: `${remote}/test-${androidIndex}`, adb, serial });
        await checkChannelPair({ root, env, hostBinary, androidBinary: `${remote}/test-${androidIndex}`, adb, serial, test: "pairing::tests::cross_platform_probe" });
        device("push", resolve(root, `target/${target}/release/export-contract`), `${remote}/export-contract`);
        device("shell", "chmod", "700", `${remote}/export-contract`);
        const expectedContract = generated ? generated.toString() : (await readFileBytes(resolve(root, "api/openapi.json"))).toString();
        assert.equal(device("shell", `${remote}/export-contract`), expectedContract, "Android and host contracts differ");
      } finally {
        assert.match(remote, /^\/data\/local\/tmp\/zedone-product-[a-f0-9-]+$/);
        device("shell", "rm", "-r", remote);
      }
    }
    log(`Android product ${mode}: selected build/runtime/contract/unsafe checks passed.`);
  }
}

if (import.meta.main) {
  assert.ok(Bun.argv.length <= 3, "Expected at most one mode argument");
  await runProductCheck({ mode: Bun.argv[2] });
}
