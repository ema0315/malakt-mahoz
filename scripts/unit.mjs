import { execFileSync, spawn, spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import { existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { basename, join, relative, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const LIMIT = "3000,3000";
const STUCK = Number(process.env.MALAKT_TEST_STUCK_MS ?? 10_000);
const TOO_SLOW = /^test (.+) \.\.\. FAILED \(time limit exceeded\)/;
const FIRST_PART = ["ai", "bot_state"];
const HOOK_GIT_ENV = [
  "GIT_DIR",
  "GIT_WORK_TREE",
  "GIT_INDEX_FILE",
  "GIT_COMMON_DIR",
  "GIT_OBJECT_DIRECTORY",
  "GIT_ALTERNATE_OBJECT_DIRECTORIES",
  "GIT_PREFIX",
];

const file = fileURLToPath(import.meta.url);
const root = resolve(file, "../..");

function git(...args) {
  return execFileSync("git", args, { cwd: root, encoding: "utf8", maxBuffer: 1 << 28 });
}

function test(program, shown, longest, ...args) {
  const env = {
    ...process.env,
    RUSTC_BOOTSTRAP: "1",
    RUST_TEST_TIME_UNIT: LIMIT,
    RUST_TEST_TIME_INTEGRATION: LIMIT,
  };
  const child = spawn(program, ["-Zunstable-options", "--ensure-time", ...args], {
    env,
    stdio: ["inherit", "pipe", "pipe"],
  });
  return new Promise((done, failed) => {
    let text = "";
    for (const stream of [child.stdout, child.stderr]) {
      stream.setEncoding("utf8");
      stream.on("data", (part) => {
        text += part;
        if (shown) process.stdout.write(part);
      });
    }
    child.on("error", failed);
    const stop =
      longest &&
      setTimeout(() => {
        child.kill("SIGKILL");
        child.stdout.destroy();
        child.stderr.destroy();
        done({ passed: false, text: `${text}\n${args.at(-1)}: ${longest / 1000} 秒で終わらないので止めました` });
      }, longest);
    child.on("close", (status) => {
      clearTimeout(stop);
      done({ passed: status === 0, text });
    });
  });
}

function contents(program) {
  const hash = createHash("sha256").update(readFileSync(program));
  const own = `${relative(root, process.cwd()).replaceAll("\\", "/")}/`;
  const files = git("ls-files", "-z", "--cached", "--others", "--exclude-standard", "crates", "examples");
  for (const name of [...new Set(files.split("\0"))].sort()) {
    if (!name || (name.endsWith(".rs") && !name.startsWith(own))) continue;
    const path = join(root, name);
    if (existsSync(path)) hash.update(`${name}\0`).update(readFileSync(path));
  }
  return hash.digest("hex");
}

function binaryName(program) {
  return basename(program).replace(/-[0-9a-f]+(\.exe)?$/, "");
}

function inOtherPart(program) {
  const part = process.env.MALAKT_TEST_PART;
  delete process.env.MALAKT_TEST_PART;
  return Boolean(part) && FIRST_PART.includes(binaryName(program)) !== (part === "1");
}

function annotate(program, names) {
  if (!process.env.GITHUB_ACTIONS) return;
  const binary = binaryName(program);
  for (const name of names.length > 0 ? names : ["テストの途中で終了"]) {
    console.log(`::error title=落ちたテスト::${binary} ${name}`);
  }
}

async function passes(program, shown) {
  const { passed, text } = await test(program, shown, 0);
  if (!passed) {
    const failed = text.split("\n").filter((line) => /^test .+ \.\.\. FAILED/.test(line));
    const names = failed.map((line) => /^test (.+?) \.\.\. FAILED/.exec(line)[1]);
    const slow = failed.map((line) => TOO_SLOW.exec(line)?.[1]).filter(Boolean);
    const broken = names.filter((name) => !slow.includes(name));
    const still = [];
    for (const name of slow) {
      const alone = await test(program, false, STUCK, "--exact", name);
      const took = alone.text.split("\n").find((line) => line.startsWith(`test ${name} ... `));
      if (took) console.log(`単独で実行: ${took}`);
      if (!alone.passed) still.push({ name, text: alone.text });
    }
    if (failed.length === 0 || broken.length > 0 || still.length > 0) {
      const whole = !shown && (failed.length === 0 || broken.length > 0) ? [text] : [];
      const said = [...whole, ...still.map((one) => one.text)].join("\n");
      if (said) console.error(said);
      annotate(program, [...broken, ...still.map((one) => one.name)]);
      return false;
    }
  }
  if (!shown) console.log(`${basename(program)}: ${/^test result: .*$/m.exec(text)?.[0] ?? ""}`);
  return true;
}

async function runUnlessPassed(marks, program) {
  for (const key of HOOK_GIT_ENV) delete process.env[key];
  const mark = join(marks, basename(program));
  const now = contents(program);
  if (existsSync(mark) && readFileSync(mark, "utf8") === now) return 0;
  if (!(await passes(program, false))) return 1;
  mkdirSync(marks, { recursive: true });
  writeFileSync(mark, now);
  return 0;
}

const [mode, ...given] = process.argv.slice(2);
if (mode === "--run") process.exit(await runUnlessPassed(given[0], resolve(given[1])));
if (mode === "--run-always") {
  process.exit(inOtherPart(given[0]) || (await passes(resolve(given[0]), true)) ? 0 : 1);
}
const all = mode === "--all";
const marks = resolve(root, git("rev-parse", "--git-dir").trim(), "malakt-units");
const runner = JSON.stringify([process.execPath, file, ...(all ? ["--run-always"] : ["--run", marks])]);
const { status, error } = spawnSync(
  "cargo",
  [
    "test",
    "--config",
    `target."cfg(all())".runner=${runner}`,
    "--workspace",
    "--locked",
    "--no-fail-fast",
    "--lib",
    "--bins",
    ...(all ? ["--tests"] : []),
    "-q",
  ],
  { cwd: root, stdio: "inherit" },
);
if (error) throw error;
process.exit(status ?? 1);
