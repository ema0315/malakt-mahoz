import { createInterface } from "node:readline";
import { join } from "node:path";
import { Agent, Cursor, JsonlLocalAgentStore } from "@cursor/sdk";

const say = (line) => process.stdout.write(`${JSON.stringify(line)}\n`);

const asked = () =>
  new Promise((resolve) => {
    const lines = createInterface({ input: process.stdin });
    lines.once("line", (line) => {
      lines.close();
      resolve(JSON.parse(line));
    });
  });

const login = async () => {
  const done = await Cursor.auth.login({
    store: null,
    openBrowser: false,
    apiKeyName: "Malakt Mahoz",
    onLoginUrl: (url) => say({ url }),
  });
  return { apiKey: done.apiKey, email: done.email, expiresAt: done.apiKeyExpiresAtMs };
};

const models = async ({ apiKey }) => ({ items: await Cursor.models.list({ apiKey }) });

const send = async ({ apiKey, model, prompt, images, agentId, dir }) => {
  const options = {
    apiKey,
    model,
    tools: [],
    local: {
      cwd: dir,
      settingSources: [],
      store: new JsonlLocalAgentStore(join(dir, "agents")),
    },
  };
  const agent = agentId ? await Agent.resume(agentId, options) : await Agent.create(options);
  try {
    const run = await agent.send(images.length ? { text: prompt, images } : { text: prompt });
    let text = "";
    for await (const event of run.stream()) {
      if (event.type !== "assistant") continue;
      for (const block of event.message.content) {
        if (block.type !== "text") continue;
        text += block.text;
        say({ text: block.text });
      }
    }
    const done = await run.wait();
    if (done.status !== "finished") {
      throw Object.assign(new Error(done.error?.message ?? done.status), { name: "RunFailed" });
    }
    return { result: done.result || text, agentId: agent.agentId };
  } finally {
    agent.close();
  }
};

const ask = await asked();
try {
  const done = await { login, models, send }[ask.do](ask);
  say({ done });
} catch (error) {
  say({ error: { name: error?.name ?? "Error", message: String(error?.message ?? error) } });
}
process.stdout.write("", () => process.exit(0));
