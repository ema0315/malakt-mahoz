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
