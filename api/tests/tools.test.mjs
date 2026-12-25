import { test } from "node:test";
import assert from "node:assert/strict";
import { mkdtemp, writeFile, readFile, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join, dirname } from "node:path";
import { fileURLToPath } from "node:url";
import { compile, NodeHost } from "@typespec/compiler";
import { toolsOf, toolsJson, talkOf, talkJson, GROUPS } from "../tools.mjs";
import { has, namespace } from "../lib.js";

const api = dirname(dirname(fileURLToPath(import.meta.url)));

async function compileSource(source) {
  const dir = await mkdtemp(join(tmpdir(), "q7xk2mvp-"));
  try {
    const main = join(dir, "main.tsp");
    await writeFile(main, `import ${JSON.stringify(join(api, "lib.tsp"))};\n${source}`);
    const program = await compile(NodeHost, main, { noEmit: true });
    assert.deepEqual(program.diagnostics, []);
    return program;
  } finally {
    await rm(dir, { recursive: true, force: true });
  }
}

const groups = (data, app = "", mcp = "") => `
using Malakt;
namespace Malakt.Data { ${data} }
namespace Malakt.App { ${app} }
namespace Malakt.Mcp { ${mcp} }
`;

test("the tools built from main.tsp are the ones in generated/tools.json", async () => {
  const program = await compile(NodeHost, join(api, "main.tsp"), { noEmit: true });
  const { tools, failures } = toolsOf(program);
  assert.deepEqual(failures, []);
  assert.equal(toolsJson(tools), await readFile(join(api, "generated", "tools.json"), "utf8"));
});

test("the groups are data, app and mcp in that order", () => {
  assert.deepEqual(GROUPS, [
    ["Data", "data"],
    ["App", "app"],
    ["Mcp", "mcp"],
  ]);
  assert.equal(namespace, "Malakt");
});

test("an operation becomes a tool with its group, description and parameters", async () => {
  const program = await compileSource(
    groups(
      `@doc("q7xk2mvp") op k3vb8wza(@doc("r9tn4hce") text: string, count?: int32, ok: boolean, rate: float64): void;`,
      `@doc("m2pd6fqs") op x8hc5ljn(): void;`,
      `@doc("t4wz9bgk") op v6qr3mxe(): void;`,
    ),
  );
  const { tools, failures } = toolsOf(program);
  assert.deepEqual(failures, []);
  assert.deepEqual(tools, [
    {
      name: "k3vb8wza",
      group: "data",
      description: "q7xk2mvp",
      input_schema: {
        type: "object",
        properties: {
          text: { type: "string", description: "r9tn4hce" },
          count: { type: "integer" },
          ok: { type: "boolean" },
          rate: { type: "number" },
        },
        required: ["text", "ok", "rate"],
        additionalProperties: false,
      },
    },
    {
      name: "x8hc5ljn",
      group: "app",
      description: "m2pd6fqs",
      input_schema: { type: "object", properties: {}, required: [], additionalProperties: false },
    },
    {
      name: "v6qr3mxe",
      group: "mcp",
      description: "t4wz9bgk",
      input_schema: { type: "object", properties: {}, required: [], additionalProperties: false },
    },
  ]);
});

test("the decorators of lib.tsp become snake case flags on the tool", async () => {
  const program = await compileSource(
    groups(`@doc("q7xk2mvp") @writes @confirm @inAppOnly @view @session @localFiles op k3vb8wza(): void;
            @doc("r9tn4hce") op x8hc5ljn(): void;`),
  );
  const { tools } = toolsOf(program);
  const [marked, plain] = tools;
  assert.equal(marked.writes, true);
  assert.equal(marked.confirm, true);
  assert.equal(marked.in_app_only, true);
  assert.equal(marked.view, true);
  assert.equal(marked.session, true);
  assert.equal(marked.local_files, true);
  for (const key of ["writes", "confirm", "in_app_only", "view", "session", "local_files"]) {
    assert.equal(key in plain, false);
  }
  const op = program.getGlobalNamespaceType().namespaces.get("Malakt").namespaces.get("Data").operations.get("k3vb8wza");
  assert.equal(has(program, "writes", op), true);
});

test("string and number unions become enums and a null variant makes the type nullable", async () => {
  const program = await compileSource(
    groups(`union Kind { "q7xk", "r9tn" }
            enum Level { k3vb, x8hc: "m2pd" }
            @doc("q7xk2mvp") op k3vb8wza(kind: Kind, level: Level, step: 1 | 2, ratio: 0.5 | 1.5, maybe: Kind | null, name: string | null): void;`),
  );
  const { properties } = toolsOf(program).tools[0].input_schema;
  assert.deepEqual(properties.kind, { type: "string", enum: ["q7xk", "r9tn"] });
  assert.deepEqual(properties.level, { type: "string", enum: ["k3vb", "m2pd"] });
  assert.deepEqual(properties.step, { type: "integer", enum: [1, 2] });
  assert.deepEqual(properties.ratio, { type: "number", enum: [0.5, 1.5] });
  assert.deepEqual(properties.maybe, { type: ["string", "null"], enum: ["q7xk", "r9tn", null] });
  assert.deepEqual(properties.name, { type: ["string", "null"] });
});

test("arrays, records and models become array, map and object schemas", async () => {
  const program = await compileSource(
    groups(`model Inner { @doc("q7xk2mvp") id: string; note?: string; }
            @closed model Shut { id: string; }
            @doc("r9tn4hce") op k3vb8wza(list: string[], map: Record<int32>, inner: Inner, shut: Shut): void;`),
  );
  const { properties } = toolsOf(program).tools[0].input_schema;
  assert.deepEqual(properties.list, { type: "array", items: { type: "string" } });
  assert.deepEqual(properties.map, { type: "object", additionalProperties: { type: "integer" } });
  assert.deepEqual(properties.inner, {
    type: "object",
    properties: { id: { type: "string", description: "q7xk2mvp" }, note: { type: "string" } },
    required: ["id"],
  });
  assert.deepEqual(properties.shut, {
    type: "object",
    properties: { id: { type: "string" } },
    required: ["id"],
    additionalProperties: false,
  });
});

test("minimum and maximum come from the scalar and from the property", async () => {
  const program = await compileSource(
    groups(`@minValue(1) @maxValue(9) scalar Small extends int32;
            @doc("q7xk2mvp") op k3vb8wza(small: Small, @minValue(0) @maxValue(100) percent: int32): void;`),
  );
  const { properties } = toolsOf(program).tools[0].input_schema;
  assert.deepEqual(properties.small, { type: "integer", minimum: 1, maximum: 9 });
  assert.deepEqual(properties.percent, { type: "integer", minimum: 0, maximum: 100 });
});

test("a doc written over several lines is joined into one line", async () => {
  const program = await compileSource(groups(`@doc("q7xk\\nr9tn") op k3vb8wza(): void;`));
  assert.equal(toolsOf(program).tools[0].description, "q7xkr9tn");
});

test("tools.json is the tools list as indented json with a trailing newline", () => {
  const tools = [{ name: "q7xk2mvp", group: "data" }];
  assert.equal(toolsJson(tools), `${JSON.stringify({ tools }, null, 2)}\n`);
});

test("the talk commands built from main.tsp are the ones in generated/talk.json and are not tools", async () => {
  const program = await compile(NodeHost, join(api, "main.tsp"), { noEmit: true });
  const { commands, failures } = talkOf(program);
  assert.deepEqual(failures, []);
  assert.equal(talkJson(commands), await readFile(join(api, "generated", "talk.json"), "utf8"));
  const names = new Set(toolsOf(program).tools.map((tool) => tool.name));
  assert.deepEqual(commands.filter((command) => names.has(command.name)), []);
});

test("a talk command has a schema for what it returns", async () => {
  const program = await compileSource(`
using Malakt;
namespace Malakt.Talk {
  model Seen { version: int64; }
  @doc("q7xk2mvp") op k3vb8wza(chat: string): Seen;
  @doc("r9tn4hce") op x8hc5ljn(): void;
}
`);
  const { commands, failures } = talkOf(program);
  assert.deepEqual(failures, []);
  assert.deepEqual(commands, [
    {
      name: "k3vb8wza",
      description: "q7xk2mvp",
      input_schema: {
        type: "object",
        properties: { chat: { type: "string" } },
        required: ["chat"],
        additionalProperties: false,
      },
      output_schema: { type: "object", properties: { version: { type: "integer" } }, required: ["version"] },
    },
    {
      name: "x8hc5ljn",
      description: "r9tn4hce",
      input_schema: { type: "object", properties: {}, required: [], additionalProperties: false },
    },
  ]);
});
