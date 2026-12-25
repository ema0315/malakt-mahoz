import { spawnSync } from "node:child_process";
import { fileURLToPath } from "node:url";

const LIMIT = "3000,3000";
const [first, ...rest] = process.argv.slice(2);
const env = { ...process.env };
let command = "cargo";
let args = process.argv.slice(2);
if (first === "--run") {
  command = rest[0];
  args = [...rest.slice(1), "-Zunstable-options", "--ensure-time"];
  env.RUSTC_BOOTSTRAP = "1";
  for (const kind of ["UNIT", "INTEGRATION", "DOCTEST"]) env[`RUST_TEST_TIME_${kind}`] = LIMIT;
} else {
  const file = fileURLToPath(import.meta.url);
  const runner = JSON.stringify([process.execPath, file, "--run"]);
  args = ["test", "--config", `target."cfg(all())".runner=${runner}`, "--workspace", "--locked", "--no-fail-fast", ...args];
}
const { status, error } = spawnSync(command, args, { env, stdio: "inherit" });
if (error) throw error;
process.exit(status ?? 1);
