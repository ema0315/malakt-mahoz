import { spawnSync } from "node:child_process";
import { randomBytes } from "node:crypto";
import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const root = resolve(fileURLToPath(import.meta.url), "../..");
const data = mkdtempSync(join(tmpdir(), "malakt-first-run-"));
const profile = `first${randomBytes(6).toString("hex")}`;

const env = Object.fromEntries(
  Object.entries(process.env).filter(([name]) => !name.startsWith("MALAKT_MAHOZ_")),
);
env.MALAKT_MAHOZ_DATA = data;

const app = ["run", "--release", "-p", "malakt-mahoz", "--", "--profile", profile];
const { status, error } = spawnSync("cargo", app, { cwd: root, env, stdio: "inherit" });
if (error) console.error(`cargo を起動できませんでした: ${error.message}`);

rmSync(data, { recursive: true, force: true, maxRetries: 20, retryDelay: 250 });
process.exitCode = status ?? 1;
