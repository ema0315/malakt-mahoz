use std::process::Command;

use serde_json::{json, Value};

const PAGE: &str = r#"
global.window = { isSecureContext: true, navigator: {}, addEventListener() {} };
global.document = { querySelectorAll: () => [] };
(0, eval)(process.argv[1]);
const stop = new AbortController();
document.modelContext.registerTool({
  name: "q7xk2mvp",
  description: "w3nd8kfa",
  execute: async (input) => ({ got: input.v }),
});
window.toolManager.registerTool(
  { name: "h5tz9qrb", naturalLanguageProperties: { description: "x2pf7cjm" }, execute() { throw new Error("m4kv8wys"); } },
);
window.navigator.modelContext.registerTool(
  { name: "j6dn3hxg", description: "b9rs5tlc", execute() {} },
  { signal: stop.signal },
);
stop.abort();
const malakt = window.__malaktWebMcp;
const done = malakt.start("q7xk2mvp", { v: "z8gm4pnd" });
const failed = malakt.start("h5tz9qrb", {});
setTimeout(() => {
  console.log(JSON.stringify({ tools: malakt.list(), done: malakt.poll(done), failed: malakt.poll(failed) }));
}, 0);
"#;

const FORM: &str = r#"
const listeners = {};
const box = (name, value) => ({
  name, value, type: "checkbox", checked: false, required: false, tagName: "INPUT",
  labels: null, getAttribute: () => null, dispatchEvent() {},
});
const elements = [box("k3vd", "a9"), box("k3vd", "b4"), box("m7qx", "on")];
const event = {};
const form = {
  elements,
  getAttribute: (key) => ({ toolname: "q7xk2mvp", tooldescription: "w3nd8kfa" })[key],
  hasAttribute: () => false,
  querySelector: () => null,
};
event.target = form;
const load = () => {
  global.window = { navigator: {}, addEventListener: (type, run) => { listeners[type] = run; } };
  global.document = { querySelectorAll: () => [form] };
  (0, eval)(process.argv[1]);
  return window.__malaktWebMcp;
};
const first = load().start("q7xk2mvp", {});
const malakt = load();
let settle;
document.modelContext.waitForToolsUntil(new Promise((resolve) => { settle = resolve; }));
const before = malakt.ready();
settle();
const second = malakt.start("q7xk2mvp", { k3vd: ["b4"], m7qx: true });
setTimeout(() => {
  listeners.submit(event);
  const agent = event.agentInvoked;
  event.respondWith("z8gm4pnd");
  setTimeout(() => {
    console.log(JSON.stringify({
      before, after: malakt.ready(), agent, same: first === second,
      checked: elements.map((e) => e.checked), tool: malakt.list()[0],
    }));
  }, 0);
}, 0);
"#;

fn run(page: &str) -> Value {
    let out = Command::new("node")
        .args(["-e", page, malakt_mahoz::browser::WEBMCP_SCRIPT])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    serde_json::from_slice(&out.stdout).unwrap()
}

#[test]
fn a_form_keeps_each_checkbox_and_the_answer_to_the_users_submit() {
    let told = run(FORM);
    assert_eq!(told["before"], false);
    assert_eq!(told["after"], true);
    assert_eq!(told["same"], false);
    assert_eq!(told["checked"], json!([false, true, true]));
    let properties = &told["tool"]["inputSchema"]["properties"];
    assert_eq!(properties["k3vd"]["items"]["enum"], json!(["a9", "b4"]));
    assert_eq!(properties["m7qx"]["type"], "boolean");
    assert_eq!(told["agent"], true);
    assert_eq!(told["tool"]["response"], "z8gm4pnd");
}

#[test]
fn a_page_registers_tools_in_every_shape_and_the_app_runs_them() {
    let told = run(PAGE);
    let names: Vec<&str> = told["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["q7xk2mvp", "h5tz9qrb"]);
    assert_eq!(
        told["done"]["result"],
        json!({"got": "z8gm4pnd"}).to_string()
    );
    assert_eq!(told["failed"]["error"], "m4kv8wys");
}

const FRAMES: &str = r#"
const vm = require("node:vm");
const root = {};
const frame = (parent) => {
  const listeners = {};
  const win = {
    listeners,
    addEventListener(type, run) { (listeners[type] ||= []).push(run); },
  };
  win.top = parent ? root.win : win;
  if (!parent) root.win = win;
  win.parent = parent
    ? { postMessage: (data) => parent.win.listeners.message.forEach((run) => run({ data, source: win })) }
    : { postMessage() {} };
  const iframes = [];
  const media = [];
  const document = { querySelectorAll: (of) => (of === "iframe" ? iframes : media) };
  const watching = [];
  class MutationObserver {
    constructor(run) { watching.push(run); }
    observe() {}
  }
  if (parent) parent.iframes.push({ contentWindow: win });
  vm.runInNewContext(process.argv[1], { window: win, document, navigator: {}, MutationObserver });
  return { win, iframes, media, watching };
};
const fire = (at, type, target) =>
  (at.win.listeners[type] || []).forEach((run) => run({ isTrusted: true, composedPath: () => [target] }));
const top = frame();
const middle = frame(top);
const inner = frame(middle);
const state = () => top.win.__malaktBusy();
const field = (value) => ({ isConnected: true, isContentEditable: false, type: "text", value });
const write = (at, el, value) => {
  fire(at, "beforeinput", el);
  el.value = value;
  fire(at, "input", el);
  return state();
};
const told = {};
const nested = field("");
told.typed = write(inner, nested, "w3nd8kfa");
told.erased = write(inner, nested, "");
const video = { paused: false, ended: false };
fire(inner, "play", video);
told.playing = state();
video.paused = true;
fire(inner, "pause", video);
told.paused = state();
const filled = field("z8gm4pnd");
told.cleared = write(top, filled, "");
told.edited = write(top, filled, "h5tz9qrb");
told.restored = write(top, filled, "z8gm4pnd");
const styled = { isConnected: true, isContentEditable: true, innerHTML: "j6dn3hxg<br>" };
fire(top, "beforeinput", styled);
styled.innerHTML = "<b>j6dn3hxg</b>";
fire(top, "input", styled);
told.formatted = state();
styled.innerHTML = "j6dn3hxg";
fire(top, "input", styled);
told.unformatted = state();
write(inner, nested, "b9rs5tlc");
middle.iframes.length = 0;
middle.watching.forEach((run) => run());
told.removed = state();
console.log(JSON.stringify(told));
"#;

#[test]
fn a_page_is_busy_while_a_nested_frame_or_an_edited_field_is_in_use() {
    let out = Command::new("node")
        .args(["-e", FRAMES, malakt_mahoz::browser::BUSY_SCRIPT])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let told: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(
        told,
        json!({
            "typed": "typing",
            "erased": "",
            "playing": "playing",
            "paused": "",
            "cleared": "typing",
            "edited": "typing",
            "restored": "",
            "formatted": "typing",
            "unformatted": "",
            "removed": "",
        })
    );
}
