import { test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { readFileSync } from "node:fs";
import { join, dirname } from "node:path";
import { fileURLToPath } from "node:url";

const api = dirname(dirname(fileURLToPath(import.meta.url)));
const generated = join(api, "generated", "tools.json");
const run = (...args) => execFileSync(process.execPath, ["build.mjs", ...args], { cwd: api, encoding: "utf8" });

test("build --check passes quietly while tools.json matches the definitions", () => {
  assert.equal(run("--check"), "");
});

test("build writes the same tools.json and says how many tools it wrote", () => {
  const before = readFileSync(generated, "utf8");
  const count = JSON.parse(before).tools.length;
  assert.equal(run(), `${count} 個のツールを ${generated} に書きました\n`);
  assert.equal(readFileSync(generated, "utf8"), before);
});
