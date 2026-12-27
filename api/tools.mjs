import { getDoc, getMinValue, getMaxValue } from "@typespec/compiler";
import { has } from "./lib.js";

export const GROUPS = [
  ["Data", "data"],
  ["App", "app"],
  ["Mcp", "mcp"],
];

const MARKS = ["writes", "confirm", "inAppOnly", "view", "session", "localFiles"];

export function toolsOf(program) {
  const { schemas, failures } = reader(program);
  const { fail, described } = schemas;
  const tools = [];
  const root = program.getGlobalNamespaceType().namespaces.get("Malakt");
  for (const [namespace, group] of GROUPS) {
    const ns = root.namespaces.get(namespace);
    if (!ns) {
      fail("Malakt", `namespace ${namespace} がありません`);
      continue;
    }
    for (const [name, op] of ns.operations) {
      const { description, input_schema } = described(name, op, `${namespace}.${name}`);
      const tool = { name, group, description, input_schema };
      for (const mark of MARKS) {
        if (has(program, mark, op)) tool[mark.replace(/[A-Z]/g, (c) => `_${c.toLowerCase()}`)] = true;
      }
      tools.push(tool);
    }
  }

  for (const together of [
    ["data", "app"],
    ["data", "mcp"],
  ]) {
    const names = new Set();
    for (const tool of tools.filter((t) => together.includes(t.group))) {
      if (names.has(tool.name)) fail(tool.name, `${together.join(" と ")} に同じ名前のツールがあります`);
      names.add(tool.name);
    }
  }
  return { tools, failures };
}

export function talkOf(program) {
  const { schemas, failures } = reader(program);
  const { fail, described, schemaOf } = schemas;
  const commands = [];
  const ns = program.getGlobalNamespaceType().namespaces.get("Malakt").namespaces.get("Talk");
  if (!ns) fail("Malakt", "namespace Talk がありません");
  for (const [name, op] of ns?.operations ?? []) {
    const where = `Talk.${name}`;
    const command = described(name, op, where);
    const answers = op.returnType.kind !== "Intrinsic";
    if (answers) command.output_schema = schemaOf(op.returnType, `${where} の返り値`);
    for (const mark of MARKS) {
      if (has(program, mark, op)) fail(where, `会話の命令に @${mark} は付けられません`);
    }
    commands.push(command);
  }
  return { commands, failures };
}

function reader(program) {
  const failures = [];
  const fail = (where, text) => failures.push(`${where}: ${text}`);

  function scalarType(scalar, where) {
    for (let s = scalar; s; s = s.baseScalar) {
      switch (s.name) {
        case "string":
          return "string";
        case "boolean":
          return "boolean";
        case "integer":
        case "int8":
        case "int16":
        case "int32":
        case "int64":
        case "uint8":
        case "uint16":
        case "uint32":
        case "uint64":
        case "safeint":
          return "integer";
        case "numeric":
        case "float":
        case "float32":
        case "float64":
        case "decimal":
          return "number";
      }
    }
    fail(where, `型 ${scalar.name} は JSON Schema にできません`);
    return "string";
  }

  function scalarLimits(scalar) {
    const limits = {};
    for (let s = scalar; s; s = s.baseScalar) {
      const min = getMinValue(program, s);
      const max = getMaxValue(program, s);
      if (limits.minimum === undefined && min !== undefined) limits.minimum = min;
      if (limits.maximum === undefined && max !== undefined) limits.maximum = max;
    }
    return limits;
  }

  const docOf = (type) => getDoc(program, type)?.replace(/\n/g, "");

  const isNull = (t) => t.kind === "Intrinsic" && t.name === "null";

  function withNull(schema) {
    const type = Array.isArray(schema.type) ? schema.type : [schema.type];
    const result = { ...schema, type: [...type, "null"] };
    if (schema.enum) result.enum = [...schema.enum, null];
    return result;
  }

  function schemaOf(type, where) {
    switch (type.kind) {
      case "Intrinsic":
        if (type.name === "unknown") return {};
        fail(where, `${type.name} は JSON Schema にできません`);
        return {};
      case "Scalar":
        return { type: scalarType(type, where), ...scalarLimits(type) };
      case "Boolean":
        return { type: "boolean" };
      case "Union":
      case "Enum":
        return unionSchema(type, where);
      case "Model":
        if (type.indexer && type.name === "Array") {
          return { type: "array", items: schemaOf(type.indexer.value, `${where}[]`) };
        }
        if (type.indexer && type.name === "Record") {
          return {
            type: "object",
            additionalProperties: schemaOf(type.indexer.value, `${where}{}`),
          };
        }
        return objectSchema(type, where);
      default:
        fail(where, `${type.kind} は JSON Schema にできません`);
        return {};
    }
  }

  function unionSchema(type, where) {
    const variants =
      type.kind === "Enum"
        ? [...type.members.values()].map((m) => ({ kind: "String", value: m.value ?? m.name }))
        : [...type.variants.values()].map((v) => v.type);
    const nullable = variants.some(isNull);
    const rest = variants.filter((v) => !isNull(v));
    let schema;
    if (rest.length > 0 && rest.every((v) => v.kind === "String")) {
      schema = { type: "string", enum: rest.map((v) => v.value) };
    } else if (rest.length > 0 && rest.every((v) => v.kind === "Number")) {
      const values = rest.map((v) => v.value);
      schema = { type: values.every(Number.isInteger) ? "integer" : "number", enum: values };
    } else if (rest.length === 1) {
      schema = schemaOf(rest[0], where);
    } else {
      fail(where, "文字列か数の候補か、1 つの型と null の組み合わせだけを使えます");
      return {};
    }
    return nullable ? withNull(schema) : schema;
  }

  function propertiesOf(props, where) {
    const properties = {};
    const required = [];
    for (const [name, prop] of props) {
      const at = `${where}.${name}`;
      const schema = schemaOf(prop.type, at);
      const min = getMinValue(program, prop);
      const max = getMaxValue(program, prop);
      if (min !== undefined) schema.minimum = min;
      if (max !== undefined) schema.maximum = max;
      const doc = docOf(prop);
      if (doc) schema.description = doc;
      properties[name] = schema;
      if (!prop.optional) required.push(name);
    }
    return { properties, required };
  }

  function objectSchema(model, where) {
    const { properties, required } = propertiesOf(model.properties, where);
    const schema = { type: "object", properties };
    if (required.length > 0) schema.required = required;
    if (has(program, "closed", model)) schema.additionalProperties = false;
    return schema;
  }

  function described(name, op, where) {
    const description = docOf(op);
    if (!description) fail(where, "説明（/** */）がありません");
    const { properties, required } = propertiesOf(op.parameters.properties, where);
    return {
      name,
      description: description ?? "",
      input_schema: { type: "object", properties, required, additionalProperties: false },
    };
  }

  return { schemas: { fail, described, schemaOf }, failures };
}

export function toolsJson(tools) {
  return `${JSON.stringify({ tools }, null, 2)}\n`;
}

export function talkJson(commands) {
  return `${JSON.stringify({ commands }, null, 2)}\n`;
}
