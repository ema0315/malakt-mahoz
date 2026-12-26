import { execFileSync } from "node:child_process";
import { appendFileSync, existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";

const NAVIGATION = "crates/mobile/tests/NavigationTest.swift";
const FINGERS = "crates/mobile/tests/FingerTest.swift";
const SOURCES = ["crates/mobile", "crates/screens", "crates/core"];
const REMEMBERED_RUNS = 10;
const MOST_RELATED = 40;
const COMMON = 20;
const NEAR = 12;
const COUNTS_OTHERS = ["pressed settings"];

const [, , command, ...args] = process.argv;
const kept = process.env.MALAKT_FAILED_TESTS;

function git(...rest) {
  return execFileSync("git", rest, { encoding: "utf8", maxBuffer: 1 << 28 });
}

function failedIn(kind, log) {
  const failed = new Set();
  if (kind === "navigation") {
    let name;
    for (const line of log.split(/\r?\n/)) {
      if (line.startsWith("Test ")) name = line.slice(5);
      if (name && line.startsWith("Navigation test flaw: ")) failed.add(name);
    }
    return failed;
  }
  for (const [, name, end] of log.matchAll(/^Test Case '-\[Fingers\.FingerTest (\w+)\]' (started|passed|failed)/gm)) {
    if (end === "started") failed.add(`${name} `);
    else {
      failed.delete(`${name} `);
      if (end === "failed") failed.add(name);
    }
  }
  return new Set([...failed].map((name) => name.trim()));
}

function record(run, kind, file) {
  const failed = existsSync(file) ? failedIn(kind, readFileSync(file, "utf8")) : new Set();
  for (const name of failed) console.log(`::error::落ちたテスト: ${name}`);
  if (!kept) return;
  mkdirSync(dirname(kept), { recursive: true });
  appendFileSync(kept, [`${run}\n`, ...[...failed].map((name) => `${run}\t${kind}\t${name}\n`)].join(""));
}

function failedBefore(kind) {
  if (!kept || !existsSync(kept)) return [];
  const lines = readFileSync(kept, "utf8").split("\n").filter(Boolean).reverse().map((line) => line.split("\t"));
  const runs = [...new Set(lines.map(([run]) => run))].slice(0, REMEMBERED_RUNS);
  const names = lines.filter(([run, of]) => of === kind && runs.includes(run)).map(([, , name]) => name);
  return [...new Set(names)];
}

function changedLines(base) {
  const files = new Map();
  let lines;
  for (const line of git("diff", "-U0", "--no-ext-diff", base, "HEAD", "--", ...SOURCES).split("\n")) {
    if (line.startsWith("+++ ")) {
      lines = [];
      if (line.startsWith("+++ b/")) files.set(line.slice(6), lines);
    }
    const hunk = line.match(/^@@ -\S+ \+(\d+)(?:,(\d+))? @@/);
    if (hunk) lines.push([Number(hunk[1]), Number(hunk[1]) + Math.max(Number(hunk[2] ?? 1), 1) - 1]);
  }
  return files;
}

function functions(text) {
  const found = new Map();
  let open;
  text.split("\n").forEach((line, index) => {
    const start = line.match(/^ {4}(?:private |override |static )*func (\w+)/);
    if (start) {
      open = { from: index + 1, to: index + 1, body: "" };
      found.set(start[1], open);
    }
    if (!open) return;
    open.to = index + 1;
    open.body += `${line}\n`;
    if (line === "    }" || (start && line.endsWith("}"))) open = undefined;
  });
  return found;
}

function touched(found, ranges = []) {
  return [...found].filter(([, { from, to }]) => ranges.some(([a, b]) => a <= to && b >= from)).map(([name]) => name);
}

function labels(files) {
  const all = new Set();
  for (const [file, ranges] of files) {
    if (file === NAVIGATION || file === FINGERS || !/\.(swift|rs)$/.test(file)) continue;
    const lines = readFileSync(file, "utf8").split("\n");
    for (const [from, to] of ranges) {
      const near = lines.slice(Math.max(from - 1 - NEAR, 0), to + NEAR).join("\n");
      for (const [, label] of near.matchAll(/"([^"\\\s]{3,}?)(?=["\\])/g)) all.add(label);
    }
  }
  return all;
}

function related(base) {
  const files = changedLines(base);
  const text = readFileSync(NAVIGATION, "utf8");
  const found = functions(text);
  const tests = [...text.matchAll(/\("([^"\\]+)", (?:(\w+)\)|\{ \[self\] in try await (\w+)([^}]*))/g)]
    .map(([, name, plain, called, rest]) => ({ name, func: plain ?? called, body: (found.get(plain ?? called)?.body ?? "") + (rest ?? "") }))
    .filter(({ func }) => found.has(func));
  const changed = new Set(touched(found, files.get(NAVIGATION)));
  const score = new Map(tests.filter(({ func }) => changed.has(func)).map(({ name }) => [name, 1000]));
  const add = (matches) => {
    const hit = tests.filter(({ body }) => matches(body));
    if (hit.length > COMMON) return;
    for (const { name } of hit) score.set(name, (score.get(name) ?? 0) + 1 / hit.length);
  };
  for (const func of changed) add((body) => new RegExp(`\\b${func}\\(`).test(body.slice(body.indexOf("\n"))));
  for (const label of labels(files)) add((body) => body.includes(`"${label}`));
  const names = [...score].sort(([, a], [, b]) => b - a).map(([name]) => name).filter((name) => !COUNTS_OTHERS.includes(name)).slice(0, MOST_RELATED);
  const fingers = touched(functions(readFileSync(FINGERS, "utf8")), files.get(FINGERS)).filter((name) => name.startsWith("test"));
  return { navigation: names, fingers };
}

async function lastTested() {
  const { GITHUB_API_URL, GITHUB_REPOSITORY, GITHUB_RUN_ID, GH_TOKEN } = process.env;
  const url = `${GITHUB_API_URL}/repos/${GITHUB_REPOSITORY}/actions/workflows/ios.yml/runs?branch=main&status=completed&per_page=5`;
  const answer = await fetch(url, { headers: { authorization: `Bearer ${GH_TOKEN}` }, signal: AbortSignal.timeout(20_000) });
  if (!answer.ok) throw new Error(`GitHub ${answer.status}`);
  const run = (await answer.json()).workflow_runs.find(({ id }) => String(id) !== GITHUB_RUN_ID);
  if (!run) throw new Error("前の実行がありません");
  git("fetch", "-q", "--no-tags", "--depth=1", "origin", run.head_sha);
  return run.head_sha;
}

async function first(place, base) {
  let near = { navigation: [], fingers: [] };
  try {
    near = related(base ?? (await lastTested()));
  } catch (error) {
    console.log(`::warning::変更に関係するテストを選べませんでした: ${error.message}`);
  }
  mkdirSync(place, { recursive: true });
  for (const kind of ["navigation", "fingers"]) {
    const failed = failedBefore(kind).filter((name) => !COUNTS_OTHERS.includes(name));
    const once = [...new Set([...failed, ...near[kind]])];
    const again = kind === "navigation" ? [...failed, ...failed] : [];
    writeFileSync(join(place, kind), [...once, ...again].join(";"));
    console.log(`${kind}: 前に落ちた ${failed.length} 件、変更に関係する ${near[kind].length} 件\n  ${once.join("\n  ")}`);
  }
}

if (command === "record") record(...args);
else if (command === "first") await first(...args);
else process.exit(2);
