import assert from "node:assert/strict";

const SUPPORTED_SCHEMA_KEYS = new Set([
  "$ref",
  "type",
  "enum",
  "oneOf",
  "properties",
  "required",
  "additionalProperties",
  "items",
  "minItems",
  "maxItems",
  "description",
  "format",
  "minimum",
  "maximum",
  "maxLength",
  "pattern",
  "propertyNames",
]);

const MAX_TUPLE_LENGTH = 20;
const IDENTIFIER = /^[A-Za-z_$][A-Za-z0-9_$]*$/;

function formatPropertyKey(name) {
  return IDENTIFIER.test(name) ? name : JSON.stringify(name);
}

function wrapMember(typeText) {
  return typeText.includes(" | ") && !typeText.startsWith("{") ? `(${typeText})` : typeText;
}

function resolveSchemaRef(ref, schemaNames) {
  assert.equal(typeof ref, "string", "Expected string $ref");
  const prefix = "#/components/schemas/";
  assert.ok(ref.startsWith(prefix), `Unsupported $ref target: ${ref}`);
  const target = ref.slice(prefix.length);
  assert.ok(schemaNames.has(target), `Unknown schema $ref: ${ref}`);
  return `components["schemas"][${JSON.stringify(target)}]`;
}

function renderSingleType(schema, typeName, indent, schemaNames) {
  if (typeName === "string") return "string";
  if (typeName === "integer" || typeName === "number") return "number";
  if (typeName === "boolean") return "boolean";
  if (typeName === "null") return "null";
  if (typeName === "array") {
    assert.ok(schema.items && typeof schema.items === "object", "Array schema requires items");
    const itemType = renderSchema(schema.items, indent, schemaNames);
    const fixedLength = Number.isInteger(schema.minItems)
      && schema.minItems === schema.maxItems
      && schema.minItems > 0
      && schema.minItems <= MAX_TUPLE_LENGTH;
    if (fixedLength) {
      return `[${Array(schema.minItems).fill(itemType).join(", ")}]`;
    }
    return `${wrapMember(itemType)}[]`;
  }
  if (typeName === "object") {
    const childIndent = `${indent}    `;
    const lines = [];
    const required = new Set(Array.isArray(schema.required) ? schema.required : []);
    if (schema.properties && typeof schema.properties === "object") {
      for (const key of Object.keys(schema.properties).sort((a, b) => a.localeCompare(b, "en"))) {
        const optional = required.has(key) ? "" : "?";
        const rendered = renderSchema(schema.properties[key], childIndent, schemaNames);
        lines.push(`${childIndent}${formatPropertyKey(key)}${optional}: ${rendered};`);
      }
    }
    if (schema.additionalProperties && typeof schema.additionalProperties === "object") {
      const rendered = renderSchema(schema.additionalProperties, childIndent, schemaNames);
      lines.push(`${childIndent}[key: string]: ${rendered};`);
    } else if (schema.additionalProperties === true) {
      lines.push(`${childIndent}[key: string]: unknown;`);
    }
    if (lines.length === 0) return "Record<string, never>";
    return `{\n${lines.join("\n")}\n${indent}}`;
  }
  throw new Error(`Unsupported OpenAPI schema type: ${String(typeName)}`);
}

function renderSchema(schema, indent, schemaNames) {
  assert.ok(schema && typeof schema === "object" && !Array.isArray(schema), "Expected schema object");
  for (const key of Object.keys(schema)) {
    assert.ok(SUPPORTED_SCHEMA_KEYS.has(key), `Unsupported OpenAPI schema keyword: ${key}`);
  }
  if ("$ref" in schema) {
    return resolveSchemaRef(schema.$ref, schemaNames);
  }
  if ("enum" in schema) {
    assert.ok(Array.isArray(schema.enum) && schema.enum.length > 0, "Expected non-empty enum");
    return schema.enum.map(value => JSON.stringify(value)).join(" | ");
  }
  if ("oneOf" in schema) {
    assert.ok(Array.isArray(schema.oneOf) && schema.oneOf.length > 0, "Expected non-empty oneOf");
    return schema.oneOf.map(branch => wrapMember(renderSchema(branch, indent, schemaNames))).join(" | ");
  }
  if (Array.isArray(schema.type)) {
    assert.ok(schema.type.length > 0, "Expected non-empty type array");
    return schema.type.map(part => wrapMember(renderSingleType(schema, part, indent, schemaNames))).join(" | ");
  }
  if (typeof schema.type === "string") {
    return renderSingleType(schema, schema.type, indent, schemaNames);
  }
  if ("properties" in schema || "additionalProperties" in schema) {
    return renderSingleType(schema, "object", indent, schemaNames);
  }
  return "unknown";
}

export function renderOpenApiTypes(spec) {
  assert.ok(spec && typeof spec === "object", "Expected OpenAPI document");
  assert.ok(spec.paths && typeof spec.paths === "object", "Expected OpenAPI paths");
  assert.ok(spec.components?.schemas && typeof spec.components.schemas === "object", "Expected OpenAPI components.schemas");

  const schemaKeys = Object.keys(spec.components.schemas).sort((a, b) => a.localeCompare(b, "en"));
  const schemaNames = new Set(schemaKeys);

  const pathKeys = Object.keys(spec.paths).sort((a, b) => a.localeCompare(b, "en"));
  const pathBlocks = [];
  const operations = [];

  for (const pathKey of pathKeys) {
    const item = spec.paths[pathKey];
    assert.ok(item && typeof item === "object", `Invalid path item: ${pathKey}`);
    const methods = Object.keys(item);
    assert.deepEqual(methods, ["post"], `Expected only POST operation on ${pathKey}, got ${methods.join(", ")}`);
    const op = item.post;
    assert.ok(op && typeof op.operationId === "string" && op.operationId.length > 0, `Missing operationId on ${pathKey}`);
    assert.equal(op.parameters, undefined, `Unsupported operation parameters on ${pathKey}`);
    const reqSchema = op.requestBody?.content?.["application/json"]?.schema;
    assert.ok(reqSchema, `Missing JSON request body schema on ${pathKey}`);
    const responseCodes = Object.keys(op.responses || {});
    assert.deepEqual(responseCodes, ["200"], `Expected only 200 response on ${pathKey}, got ${responseCodes.join(", ")}`);
    const resSchema = op.responses["200"]?.content?.["application/json"]?.schema;
    assert.ok(resSchema, `Missing JSON 200 response schema on ${pathKey}`);

    pathBlocks.push(
      `    ${JSON.stringify(pathKey)}: {\n`
      + `        parameters: {\n`
      + `            query?: never;\n`
      + `            header?: never;\n`
      + `            path?: never;\n`
      + `            cookie?: never;\n`
      + `        };\n`
      + `        get?: never;\n`
      + `        put?: never;\n`
      + `        post: operations[${JSON.stringify(op.operationId)}];\n`
      + `        delete?: never;\n`
      + `        options?: never;\n`
      + `        head?: never;\n`
      + `        patch?: never;\n`
      + `        trace?: never;\n`
      + `    };`,
    );
    operations.push({
      id: op.operationId,
      req: renderSchema(reqSchema, "                ", schemaNames),
      res: renderSchema(resSchema, "                    ", schemaNames),
    });
  }

  const schemaBlocks = schemaKeys.map(name => {
    const rendered = renderSchema(spec.components.schemas[name], "        ", schemaNames);
    return `        ${formatPropertyKey(name)}: ${rendered};`;
  });

  operations.sort((a, b) => a.id.localeCompare(b.id, "en"));
  const seenOps = new Set();
  const operationBlocks = operations.map(op => {
    assert.ok(!seenOps.has(op.id), `Duplicate operationId: ${op.id}`);
    seenOps.add(op.id);
    return (
      `    ${formatPropertyKey(op.id)}: {\n`
      + `        parameters: {\n`
      + `            query?: never;\n`
      + `            header?: never;\n`
      + `            path?: never;\n`
      + `            cookie?: never;\n`
      + `        };\n`
      + `        requestBody: {\n`
      + `            content: {\n`
      + `                "application/json": ${op.req};\n`
      + `            };\n`
      + `        };\n`
      + `        responses: {\n`
      + `            200: {\n`
      + `                headers: {\n`
      + `                    [name: string]: unknown;\n`
      + `                };\n`
      + `                content: {\n`
      + `                    "application/json": ${op.res};\n`
      + `                };\n`
      + `            };\n`
      + `        };\n`
      + `    };`
    );
  });

  return (
    `export interface paths {\n${pathBlocks.join("\n")}\n}\n`
    + `export interface components {\n    schemas: {\n${schemaBlocks.join("\n")}\n    };\n}\n`
    + `export interface operations {\n${operationBlocks.join("\n")}\n}\n`
  );
}
