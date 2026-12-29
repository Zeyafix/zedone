import { expect, test } from "bun:test";
import { renderOpenApiTypes } from "../scripts/openapi-types.mjs";

function baseSpec(schemas, paths = {}) {
  return {
    openapi: "3.1.0",
    paths,
    components: { schemas },
  };
}

test("renders tuples up to 20 items, arrays above 20, maps, enums, unions, nullables and unknown", () => {
  const output = renderOpenApiTypes(baseSpec(
    {
      ShortId: { type: "array", items: { type: "integer" }, minItems: 4, maxItems: 4 },
      LongHash: { type: "array", items: { type: "integer" }, minItems: 32, maxItems: 32 },
      Mode: { type: "string", enum: ["read", "read_write"] },
      ScopeMap: { type: "object", additionalProperties: { $ref: "#/components/schemas/Mode" } },
      EmptyObj: { type: "object", additionalProperties: false },
      Payload: {
        type: "object",
        required: ["id", "raw"],
        properties: {
          id: { $ref: "#/components/schemas/ShortId" },
          note: { type: ["string", "null"] },
          raw: {},
        },
      },
      Choice: { oneOf: [{ $ref: "#/components/schemas/ScopeMap" }, { $ref: "#/components/schemas/EmptyObj" }] },
    },
    {
      "/v1/commands/test.run": {
        post: {
          operationId: "test_run",
          requestBody: { content: { "application/json": { schema: { $ref: "#/components/schemas/Payload" } } } },
          responses: {
            200: { content: { "application/json": { schema: { $ref: "#/components/schemas/Choice" } } } },
          },
        },
      },
    },
  ));

  expect(output).toContain("ShortId: [number, number, number, number];");
  expect(output).toContain("LongHash: number[];");
  expect(output).toContain('Mode: "read" | "read_write";');
  expect(output).toContain('[key: string]: components["schemas"]["Mode"];');
  expect(output).toContain("EmptyObj: Record<string, never>;");
  expect(output).toContain("note?: string | null;");
  expect(output).toContain("raw: unknown;");
  expect(output).toContain('Choice: components["schemas"]["ScopeMap"] | components["schemas"]["EmptyObj"];');
  expect(output).toContain('post: operations["test_run"];');
});

test("fails closed on unsupported OpenAPI schema keywords, unknown refs, and non-POST methods", () => {
  expect(() => renderOpenApiTypes(baseSpec({ Bad: { allOf: [{ type: "string" }] } }))).toThrow("Unsupported OpenAPI schema keyword: allOf");
  expect(() => renderOpenApiTypes(baseSpec({ Bad: { $ref: "#/components/schemas/Missing" } }))).toThrow("Unknown schema $ref");
  expect(() => renderOpenApiTypes(baseSpec(
    { Ok: { type: "string" } },
    { "/v1/commands/bad": { get: { operationId: "bad" } } },
  ))).toThrow("Expected only POST operation");
});
