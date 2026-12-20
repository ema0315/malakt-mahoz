const { chromium } = require("playwright");
const assert = require("node:assert/strict");
const { spawn } = require("node:child_process");
const fs = require("node:fs");
const path = require("node:path");
const { createInterface } = require("node:readline");
const root = fs.mkdtempSync("target/mobile-ui-");
const assets = path.join(root, "ui");
fs.cpSync("crates/mobile/ui", assets, { recursive: true });
fs.copyFileSync(
  "crates/app/assets/icon/icon.png",
  path.join(assets, "icon.png"),
);
const url = "https://qwp8r2mz.example/index.html";
const children = [];
const errors = [];
function bridge(file) {
  const child = spawn("target/debug/examples/bridge", [file], {
    stdio: ["pipe", "pipe", "inherit"],
  });
  children.push(child);
  const pending = [];
  createInterface({ input: child.stdout }).on("line", (line) =>
    pending.shift()(line),
  );
  return {
    call: (input) =>
      new Promise((resolve) => {
        pending.push(resolve);
        child.stdin.write(input + "\n");
      }),
    close: () => child.stdin.end(),
  };
}
async function device(browser, id, ios = false) {
  const page = await browser.newPage({
    viewport: { width: 380, height: 740 },
    isMobile: true,
    hasTouch: true,
  });
  const db = path.join(root, id);
  let backend = bridge(db);
  page.setDefaultTimeout(5000);
  page.on("pageerror", (e) => errors.push(e.message));
  page.on("console", (msg) => {
    if (msg.type() === "error") errors.push(msg.text());
  });
  await page.exposeFunction("rpc", (input) => backend.call(input));
  await page.addInitScript((ios) => {
    if (ios) {
      window.webkit = {
        messageHandlers: {
          malakt: { postMessage: window.rpc },
          navigation: { postMessage: (state) => (window.iosState = state) },
        },
      };
    } else window.Malakt = { call: window.rpc };
  }, ios);
  await page.route("**/*", (route) => {
    const name = path.basename(new URL(route.request().url()).pathname);
    return ["app.css", "app.js", "index.html", "icon.png"].includes(name)
      ? route.fulfill({ path: path.join(assets, name) })
      : route.abort();
  });
  await page.goto(url);
  await page.locator(".summary").waitFor();
  page.restart = async () => {
    backend.close();
    backend = bridge(db);
    await page.reload();
    await page.locator(".summary").waitFor();
  };
  return page;
}
async function checkIOSNavigation(browser) {
  const page = await device(browser, "d29a6z", true);
  const tap = (action) => page.evaluate((id) => navigateFromIOS(id), action);
  const state = (value) => page.waitForFunction((v) => window.iosState === v, value);
  await state("tasks");
  assert(await page.locator("nav").isHidden());
  assert(await page.locator("#add").isHidden());
  await tap("add");
  await state("editing");
  await tap("bots");
  assert.equal(await page.locator("dialog h2").innerText(), "タスクを追加");
  await page.locator("#close").click();
  await state("tasks");
  await page.emulateMedia({ colorScheme: "dark", reducedMotion: "reduce" });
  await page.setViewportSize({ width: 320, height: 660 });
  await tap("bots");
  await state("bots");
  await tap("add");
  await state("editing");
  assert.equal(await page.locator("dialog h2").innerText(), "botを追加");
  await page.locator("dialog input").fill("qa8u3m");
  await page.locator("form .primary").click();
  await state("bots");
  await page.getByText("qa8u3m").waitFor();
  await tap("sync");
  await state("sync");
  await page.locator("main select").selectOption("bots");
  await tap("sync");
  await tap("add");
  assert(await page.locator("dialog").isHidden());
  assert.equal(await page.locator("main select").inputValue(), "bots");
  assert(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth));
  await tap("tasks");
  await state("tasks");
  await page.close();
}
async function run(browser) {
  const a = await device(browser, "cx93l5");
  const b = await device(browser, "s94rz6");
  assert(await a.locator("nav").isVisible());
  await checkIOSNavigation(browser);
  const snap = async (name, dual = false) => {
    for (const [suffix, page] of dual
      ? [
          ["a", a],
          ["b", b],
        ]
      : [["a", a]]) {
      assert(
        await page.evaluate(
          () => document.documentElement.scrollWidth <= innerWidth,
        ),
      );
      if (process.env.FRAMES)
        await page.screenshot({
          path: path.join(process.env.FRAMES, name + suffix + ".png"),
        });
    }
  };
  await a.context().setOffline(true);
  await snap("01");
  await a.locator(".chips button").last().click();
  await a.locator("dialog input").fill("q7vk4p");
  await snap("02");
  await a.locator("form .primary").click();
  await a.getByText("q7vk4p", { exact: true }).waitFor();
  await a.locator("#add").click();
  await a.locator("dialog input[type=text]").fill("吾輩は猫である。");
  await a.locator("dialog select").last().selectOption("in_process");
  await a.locator("textarea").fill("名前はまだ無い。");
  await snap("03");
  await a.locator("form .primary").click();
  await a.locator(".item").waitFor();
  await snap("04");
  await a.restart();
  await a.getByText("吾輩は猫である。").waitFor();
  await snap("05");
  await a.locator(".check").click();
  await a.locator(".check.done").waitFor();
  await snap("06");
  await a.context().setOffline(false);
  await snap("07", true);
  for (const page of [a, b]) {
    await page.locator("[data-view=sync]").click();
    await page.locator("main select").selectOption("bots");
    await page.getByText("bot の名前", { exact: false }).waitFor();
  }
  await snap("08", true);
  for (const page of [a, b])
    await page.locator("main select").selectOption("tasks");
  await snap("09", true);
  await a.locator(".primary:visible").click();
  const first = a.locator("main .secondary").first();
  await a.locator(".code, main .secondary:not(:last-child)").first().waitFor();
  if ((await a.locator(".code").count()) === 0) await first.click();
  const host = await a.locator(".code").innerText();
  await b.locator("main input").fill(host);
  await b.locator(".secondary").click();
  for (const page of [a, b]) await page.getByText("一致したので承認").waitFor();
  assert.equal(
    await a.locator(".code").innerText(),
    await b.locator(".code").innerText(),
  );
  await snap("10", true);
  await a.getByText("一致したので承認").click();
  await a.getByText("相手の承認・受信待ち").waitFor();
  await snap("11", true);
  await b.getByText("一致したので承認").click();
  for (const page of [a, b]) await page.getByText("受信内容の確認").waitFor();
  await snap("12", true);
  for (const page of [a, b])
    await page.getByText("この端末に反映", { exact: true }).click();
  for (const page of [a, b]) await page.locator(".check.done").waitFor();
  await snap("13", true);
  await b.restart();
  await b.locator(".check.done").waitFor();
  await a.restart();
  await snap("14", true);
  for (const w of [320, 390, 768]) {
    await b.setViewportSize({ width: w, height: 740 });
    assert(
      await b.evaluate(
        () => document.documentElement.scrollWidth <= innerWidth,
      ),
    );
  }
  assert.deepEqual(errors, []);
}
(async () => {
  const browser = await chromium.launch({
    executablePath: process.env.CHROMIUM,
    headless: true,
  });
  try {
    await run(browser);
  } finally {
    await browser.close();
    for (const child of children) child.stdin.end();
  }
})().catch((error) => {
  console.error(error, errors);
  process.exitCode = 1;
});
