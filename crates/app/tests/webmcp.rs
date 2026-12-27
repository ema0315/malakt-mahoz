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

#[test]
fn a_page_registers_tools_in_every_shape_and_the_app_runs_them() {
    let out = Command::new("node")
        .args(["-e", PAGE, malakt_mahoz::browser::WEBMCP_SCRIPT])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let told: Value = serde_json::from_slice(&out.stdout).unwrap();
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
