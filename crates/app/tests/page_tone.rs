use std::process::Command;

use serde_json::{json, Value};

const PAGE: &str = r#"
globalThis.window = globalThis;
window.parent = window;
window.location = { protocol: "artifact:" };
window.frames = [];
window.addEventListener = () => {};
let dark = false;
const sources = [];
window.matchMedia = () => {
  const source = new EventTarget();
  Object.defineProperty(source, "matches", { get: () => dark });
  sources.push(source);
  return source;
};
const device = (next) => {
  dark = next;
  for (const source of sources) source.dispatchEvent(new Event("change"));
};
window.MediaQueryListEvent = class extends Event {
  constructor(type, init) {
    super(type);
    this.matches = init.matches;
  }
};
window.MutationObserver = class {
  observe() {}
};
window.CSSStyleSheet = class {};
window.document = {
  styleSheets: [],
  adoptedStyleSheets: [],
  querySelectorAll: () => [],
  addEventListener: () => {},
};
new Function(process.argv[1])();
const list = window.matchMedia("(prefers-color-scheme: dark)");
const heard = [];
const one = (event) => heard.push(event.matches);
list.addEventListener("change", one);
list.addEventListener("change", one, true);
const told = {};
list.removeEventListener("change", one);
device(true);
told.other_kept = [...heard];
list.removeEventListener("change", one);
device(false);
told.unmatched_removal = [...heard];
list.removeEventListener("change", one, { capture: true });
device(true);
told.all_removed = [...heard];
console.log(JSON.stringify(told));
"#;

#[test]
fn a_page_keeps_hearing_the_theme_until_each_capture_registration_is_removed() {
    let script = include_str!("../src/page_tone.js").replace("__TONE__", "null");
    let out = Command::new("node")
        .args(["-e", PAGE, &script])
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
            "other_kept": [true],
            "unmatched_removal": [true, false],
            "all_removed": [true, false],
        })
    );
}
