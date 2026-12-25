import { test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { readFileSync } from "node:fs";
import { join, dirname } from "node:path";
import { fileURLToPath } from "node:url";

const api = dirname(dirname(fileURLToPath(import.meta.url)));
const tools = join(api, "generated", "tools.json");
const talk = join(api, "generated", "talk.json");
const run = (...args) => execFileSync(process.execPath, ["build.mjs", ...args], { cwd: api, encoding: "utf8" });

test("build --check passes quietly while the generated files match the definitions", () => {
  assert.equal(run("--check"), "");
});

test("build writes the same files and says how much it wrote", () => {
  const before = [tools, talk].map((file) => readFileSync(file, "utf8"));
  const count = JSON.parse(before[0]).tools.length;
  const commands = JSON.parse(before[1]).commands.length;
  assert.equal(
    run(),
    `${count} 個のツールを ${tools} に書きました\n${commands} 個の会話の命令を ${talk} に書きました\n`,
  );
  assert.deepEqual([tools, talk].map((file) => readFileSync(file, "utf8")), before);
});
