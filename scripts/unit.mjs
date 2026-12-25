import { execFileSync, spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import { existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { basename, join, relative, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const LIMIT = "3000,3000";
const TOO_SLOW = /^test (.+) \.\.\. FAILED \(time limit exceeded\)/;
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

function test(program, ...args) {
  const env = { ...process.env, RUSTC_BOOTSTRAP: "1", RUST_TEST_TIME_UNIT: LIMIT };
  const { status, stdout, stderr, error } = spawnSync(
    program,
    ["-Zunstable-options", "--ensure-time", ...args],
    { env, encoding: "utf8", maxBuffer: 1 << 28 },
  );
  if (error) throw error;
  return { passed: status === 0, text: stdout + stderr };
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

function run(marks, program) {
  for (const key of HOOK_GIT_ENV) delete process.env[key];
  const mark = join(marks, basename(program));
  const now = contents(program);
  if (existsSync(mark) && readFileSync(mark, "utf8") === now) return 0;
  const { passed, text } = test(program);
  if (!passed) {
    const failed = text.split("\n").filter((line) => /^test .+ \.\.\. FAILED/.test(line));
    const slow = failed.map((line) => TOO_SLOW.exec(line)?.[1]);
    const alone = failed.length > 0 && slow.every(Boolean) && slow.map((name) => test(program, "--exact", name));
    const still = alone && alone.filter((one) => !one.passed);
    if (!alone || still.length > 0) {
      console.error(still ? still.map((one) => one.text).join("\n") : text);
      return 1;
    }
  }
  console.log(`${basename(program)}: ${/^test result: .*$/m.exec(text)?.[0] ?? ""}`);
  mkdirSync(marks, { recursive: true });
  writeFileSync(mark, now);
  return 0;
}

const [mode, marks, program] = process.argv.slice(2);
if (mode === "--run") process.exit(run(marks, resolve(program)));
const dir = resolve(root, git("rev-parse", "--git-dir").trim(), "malakt-units");
const runner = JSON.stringify([process.execPath, file, "--run", dir]);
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
    "-q",
  ],
  { cwd: root, stdio: "inherit" },
);
if (error) throw error;
process.exit(status ?? 1);
