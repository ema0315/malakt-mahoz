import { readFile, writeFile, mkdir } from "node:fs/promises";
import { fileURLToPath } from "node:url";
import { dirname, join } from "node:path";
import { compile, NodeHost, formatDiagnostic } from "@typespec/compiler";
import { toolsOf, toolsJson } from "./tools.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const out = join(here, "generated", "tools.json");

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
const { tools, failures } = toolsOf(program);

if (failures.length > 0) {
  for (const f of failures) console.error(f);
  process.exit(1);
}

const text = toolsJson(tools);
if (process.argv.includes("--check")) {
  const current = await readFile(out, "utf8").catch(() => "");
  if (current !== text) {
    console.error(
      "api/generated/tools.json が api/*.tsp と合っていません。`mise run api` で作り直してください。",
    );
    process.exit(1);
  }
} else {
  await mkdir(dirname(out), { recursive: true });
  await writeFile(out, text);
  console.log(`${tools.length} 個のツールを ${out} に書きました`);
}
