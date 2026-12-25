import { spawnSync } from "node:child_process";
import { randomBytes } from "node:crypto";
import { mkdirSync, mkdtempSync } from "node:fs";
import { join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const root = resolve(fileURLToPath(import.meta.url), "../..");
const place = join(root, "target", "first-run");
mkdirSync(place, { recursive: true });
const data = mkdtempSync(join(place, "data-"));
const profile = `first${randomBytes(6).toString("hex")}`;

const env = Object.fromEntries(
  Object.entries(process.env).filter(([name]) => !name.startsWith("MALAKT_MAHOZ_")),
);
env.MALAKT_MAHOZ_DATA = data;

const app = ["run", "--release", "-p", "malakt-mahoz", "--", "--profile", profile];
console.log(`データの保存先: ${data}`);
const { status, error } = spawnSync("cargo", app, { cwd: root, env, stdio: "inherit" });
if (error) console.error(`cargo を起動できませんでした: ${error.message}`);

console.log(`データを残しました: ${data}`);
process.exitCode = status ?? 1;
