import { readFile, writeFile, mkdir } from "node:fs/promises";
import { fileURLToPath } from "node:url";
import { dirname, join } from "node:path";
import { compile, NodeHost, formatDiagnostic } from "@typespec/compiler";
import { toolsOf, toolsJson, talkOf, talkJson } from "./tools.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const generated = join(here, "generated");

const program = await compile(NodeHost, join(here, "main.tsp"), { noEmit: true });
if (program.diagnostics.length > 0) {
  for (const d of program.diagnostics) console.error(formatDiagnostic(d));
  process.exit(1);
}

const root = program.getGlobalNamespaceType().namespaces.get("Malakt");
if (!root) {
  console.error("main.tsp に namespace Malakt がありません");
  process.exit(1);
}
const { tools, failures: badTools } = toolsOf(program);
const { commands, failures: badTalk } = talkOf(program);
const failures = [...badTools, ...badTalk];

if (failures.length > 0) {
  for (const f of failures) console.error(f);
  process.exit(1);
}

const outputs = [
  ["tools.json", toolsJson(tools), `${tools.length} 個のツール`],
  ["talk.json", talkJson(commands), `${commands.length} 個の会話の命令`],
];
for (const [name, text, what] of outputs) {
  const out = join(generated, name);
  if (process.argv.includes("--check")) {
    const current = await readFile(out, "utf8").catch(() => "");
    if (current !== text) {
      console.error(`api/generated/${name} が api/*.tsp と合っていません。\`mise run api\` で作り直してください。`);
      process.exit(1);
    }
  } else {
    await mkdir(generated, { recursive: true });
    await writeFile(out, text);
    console.log(`${what}を ${out} に書きました`);
  }
}
