import { execFileSync } from "node:child_process";

const SOURCE = ":(glob)crates/*/src/**/*.rs";
const TESTS = ":(glob)crates/*/tests/**/*.rs";
const UNIT_FILE = /\/src\/(.*\/)?tests(\.rs|\/)/;
const FN = /^\s*(?:pub(?:\([^)]*\))?\s+)?(?:const\s+)?(?:async\s+)?(?:unsafe\s+)?fn\s+(\w+)/;
const MANY = 20;
const LINES = 40;

function git(...args) {
  return execFileSync("git", args, { encoding: "utf8", maxBuffer: 1 << 28 });
}

function found(...args) {
  try {
    return git(...args);
  } catch (error) {
    if (error.status === 1) return "";
    throw error;
  }
}

function revisions(range) {
  if (!range) return { diff: ["--cached"], before: "HEAD", after: "" };
  const number = /^#?(\d{1,6})$/.exec(range)?.[1];
  if (number) {
    const commit = git("log", "-1", "--format=%H", "--extended-regexp", `--grep=\\(#${number}\\)$`, "HEAD").trim();
    if (!commit) throw new Error(`(#${number}) のコミットがありません。`);
    range = commit;
  }
  const parts = /^(.*?)(\.{2,3})(.*)$/.exec(range);
  let [before, after] = parts ? [parts[1] || "HEAD", parts[3]] : [`${range}^`, range];
  if (parts?.[2] === "...") before = git("merge-base", before, after || "HEAD").trim();
  return { diff: [before, after || "HEAD"], before, after: after || "HEAD" };
}

const read = new Map();
function load(revision, paths) {
  const names = [...new Set(paths)].map((path) => `${revision}:${path}`).filter((name) => !read.has(name));
  if (!names.length) return;
  const out = execFileSync("git", ["cat-file", "--batch"], { input: `${names.join("\n")}\n`, maxBuffer: 1 << 28 });
  let at = 0;
  for (const name of names) {
    const end = out.indexOf(10, at);
    const header = out.toString("utf8", at, end);
    at = end + 1;
    if (header.endsWith(" missing")) {
      read.set(name, []);
      continue;
    }
    const size = Number(header.split(" ")[2]);
    read.set(name, out.toString("utf8", at, at + size).split("\n"));
    at += size + 1;
  }
}

function lines(revision, path) {
  return read.get(`${revision}:${path}`);
}

function enclosing(text, at) {
  for (let line = Math.min(at, text.length) - 1; line >= 0; line--) {
    const name = FN.exec(text[line])?.[1];
    if (name) return name;
  }
}

function itemEnd(text, start) {
  const indent = text[start].slice(0, text[start].search(/\S/));
  let depth = 0;
  for (let at = start; at < text.length; at++) {
    const line = text[at].trim();
    if (line.startsWith("#[") && line.endsWith("]")) continue;
    depth += (line.match(/[([]/g)?.length ?? 0) - (line.match(/[)\]]/g)?.length ?? 0);
    if (line.endsWith("{")) {
      const end = text.findIndex((other, i) => i > at && other.startsWith(`${indent}}`));
      return end < 0 ? text.length - 1 : end;
    }
    if (depth <= 0 && /[;,}]$/.test(line)) return at;
  }
  return text.length - 1;
}

const testLines = new WeakMap();
function inTests(text, number) {
  let marked = testLines.get(text);
  if (!marked) {
    marked = new Set();
    text.forEach((line, start) => {
      if (!line.trimStart().startsWith("#[cfg(test)]")) return;
      const end = itemEnd(text, start);
      for (let at = start; at <= end; at++) marked.add(at + 1);
    });
    testLines.set(text, marked);
  }
  return marked.has(number);
}

function literals(line) {
  return [...line.matchAll(/"((?:[^"\\]|\\.)*)"/g)].map((match) => match[1].split(/\{[^}]*\}|\\./)).flat();
}

const TOOL = /^[a-z0-9]+([_-][a-z0-9]+)+$/;

function worthy(text) {
  return /[^\x00-\x7F]/.test(text) ? text.length >= 4 : TOOL.test(text);
}

function changed({ diff, before, after }) {
  const names = new Set();
  const removed = new Set();
  const added = new Set();
  const patch = git("diff", "-U0", "--no-renames", "--no-color", "--no-ext-diff", ...diff, "--", SOURCE);
  for (const [revision, side] of [[before, "---"], [after, "+++"]]) {
    const prefix = `${side} ${side === "---" ? "a" : "b"}/`;
    load(revision, patch.split("\n").filter((line) => line.startsWith(prefix)).map((line) => line.slice(6)));
  }
  let old;
  let path;
  let left = 0;
  let right = 0;
  for (const line of patch.split("\n")) {
    if (line.startsWith("diff --git ")) {
      path = undefined;
    } else if (!path && line.startsWith("--- ")) {
      old = line.slice(6);
    } else if (!path && line.startsWith("+++ ")) {
      path = line === "+++ /dev/null" ? old : line.slice(6);
    } else if (line.startsWith("@@")) {
      [, left, right] = /-(\d+)\S* \+(\d+)/.exec(line).map(Number);
    } else if (path && !UNIT_FILE.test(path) && /^[+-]/.test(line)) {
      const plus = line[0] === "+";
      const revision = plus ? after : before;
      const at = plus ? right++ : left++;
      const text = lines(revision, path);
      if (inTests(text, at)) continue;
      const name = enclosing(text, at);
      if (name && name.length >= 4) names.add(name);
      for (const literal of literals(line.slice(1))) if (worthy(literal)) (plus ? added : removed).add(literal);
    }
  }
  const gone = [...removed].filter((text) => !added.has(text));
  const tools = [...added].filter((text) => TOOL.test(text) && !removed.has(text));
  const wanted = new Map([...gone, ...tools].map((term) => [term, false]));
  for (const name of names) wanted.set(name, true);
  return wanted;
}

function uses({ after }, wanted) {
  const tests = new Map([...wanted.keys()].map((term) => [term, new Set()]));
  if (!wanted.size) return tests;
  const revision = after ? [after] : ["--cached"];
  const patterns = [...wanted.keys()].flatMap((term) => ["-e", term]);
  const where = after ? [...patterns, after] : [...revision, ...patterns];
  const out = found("grep", "-n", "-F", ...where, "--", TESTS, SOURCE);
  const words = new Map(
    [...wanted].map(([term, word]) => [term, word ? new RegExp(`(?<![A-Za-z0-9_])${term}(?![A-Za-z0-9_])`) : null]),
  );
  const rows = out.split("\n").filter(Boolean).map((row) => /(crates\/[^:]+):(\d+):(.*)$/.exec(row));
  load(after, rows.map(([, path]) => path));
  for (const [, path, line, code] of rows) {
    const unit = path.includes("/src/");
    const text = lines(after, path);
    if (unit && !UNIT_FILE.test(path) && !inTests(text, Number(line))) continue;
    let name;
    for (const [term, word] of words) {
      if (word ? !word.test(code) : !code.includes(term)) continue;
      name ??= enclosing(text, Number(line));
      if (name && name !== term) tests.get(term).add(`${path}\t${name}`);
    }
  }
  return tests;
}

function main(range) {
  const at = revisions(range);
  const hits = [...uses(at, changed(at))].sort((a, b) => a[1].size - b[1].size);
  const tests = new Map();
  const many = [];
  for (const [term, used] of hits) {
    if (used.size > MANY) {
      many.push(`${term} ${used.size} 件`);
      continue;
    }
    for (const test of used) if (!tests.has(test)) tests.set(test, term);
  }
  if (!tests.size && !many.length) return;
  console.log("変えた所を使っているテスト");
  const e2e = ([test]) => (test.includes("/src/") ? 1 : 0);
  const rows = [...tests].sort((a, b) => e2e(a) - e2e(b));
  for (const [test, term] of rows.slice(0, LINES)) console.log(`  ${test.replace("\t", " ")} ← ${term}`);
  if (rows.length > LINES) console.log(`  ほか ${rows.length - LINES} 件`);
  if (many.length) console.log(`  使う所が多い名前: ${many.join("、")}`);
}

main(process.argv[2]);
