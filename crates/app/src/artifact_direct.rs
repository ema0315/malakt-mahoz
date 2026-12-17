use crate::artifact::Wrote;
use malakt_core::artifact as core;
use malakt_core::direct::Piece;
use malakt_core::Store;
use serde_json::Value;

pub const EDIT_PATH: &str = "/.edit/";
pub const DIRECT_PATH: &str = "/.direct/";
pub const SAVE: &str = "direct_save";
pub const KEEP: &str = "direct_draft";
pub const KEPT: &str = "direct_draft_read";
pub const SAVE_KEY: &str = if cfg!(target_os = "macos") {
    "⌘Enter / ⌘S"
} else {
    "Ctrl+Enter / Ctrl+S"
};
pub const SAVE_KEYS: [&str; 2] = ["Enter", "s"];
pub const TOGGLE: &str =
    "(window.__malaktDirect ? window.__malaktDirect.close() : window.malakt && window.malakt.edit());";

const STYLE: &str = "\
:root{color-scheme:light dark;--bg:#fff;--fg:#1f2328;--line:#d1d9e0;--main:#0969da;--on:#fff;--bad:#d1242f}\
@media(prefers-color-scheme:dark){:root{--bg:#151b23;--fg:#f0f6fc;--line:#3d444d;--main:#4493f8;--on:#0d1117;--bad:#f85149}}\
html,body{height:100%;margin:0;overflow:hidden}\
[hidden]{display:none!important}\
#page{position:fixed;inset:0;width:100%;height:100%;border:0}\
#bar{position:fixed;right:16px;bottom:16px;display:flex;gap:8px;align-items:center;padding:6px;\
border:1px solid var(--line);border-radius:10px;background:var(--bg);color:var(--fg);\
font:13px/1.4 system-ui,-apple-system,'Segoe UI','Hiragino Sans','Yu Gothic UI',sans-serif;\
box-shadow:0 6px 20px rgba(0,0,0,.22);opacity:0;transform:translateY(8px);transition:opacity .18s,transform .18s}\
#bar.on{opacity:1;transform:none}\
#bar.nudge{animation:nudge .32s}\
@keyframes nudge{25%{transform:translateX(-6px)}50%{transform:translateX(6px)}75%{transform:translateX(-3px)}}\
#note{color:var(--bad);max-width:340px;padding:0 6px}\
button{font:inherit;color:inherit;border:1px solid var(--line);border-radius:6px;background:transparent;\
padding:5px 12px;cursor:pointer;transition:transform .08s,opacity .15s,background .15s}\
button:hover{background:color-mix(in srgb,var(--fg) 8%,transparent)}\
button:active{transform:scale(.95)}\
#save{background:var(--main);border-color:var(--main);color:var(--on)}\
#save:hover{background:var(--main);opacity:.88}\
#save:disabled{opacity:.4;cursor:default;transform:none}\
@media(prefers-reduced-motion:reduce){#bar,button{transition:none}#bar.nudge{animation:none}}";

const SCRIPT: &str = r#"(() => {
  const frame = document.getElementById("page");
  const bar = document.getElementById("bar");
  const note = document.getElementById("note");
  const again = document.getElementById("again");
  const cancel = document.getElementById("cancel");
  const save = document.getElementById("save");
  const SCROLL = "malakt-direct-scroll";
  const BLOCKS = new Set(["P", "DIV", "H1", "H2", "H3", "H4", "H5", "H6", "UL", "OL", "BLOCKQUOTE",
    "PRE", "HR", "TABLE", "SECTION", "DETAILS"]);
  let doc = null;
  let first = new Map();
  let before = "";
  let busy = false;
  let timer = 0;
  let later = 0;
  let given = [];
  let kept = null;
  let base = [];
  let rest = [];
  let gone = false;
  const regions = () => Array.from(doc.querySelectorAll("[data-malakt-edit]"));
  const bare = (node) => {
    const copy = node.cloneNode(true);
    [copy, ...copy.querySelectorAll("[data-md],[contenteditable]")].forEach((el) => {
      el.removeAttribute("data-md");
      el.removeAttribute("contenteditable");
    });
    return copy.outerHTML;
  };
  const escaped = (text) => text.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;");
  const blocks = (region) => {
    region.querySelectorAll("input[type=checkbox]")
      .forEach((box) => box.toggleAttribute("checked", box.checked));
    const out = [];
    let run = "";
    const flush = () => {
      if (run.trim()) out.push({ html: "<p>" + run + "</p>" });
      run = "";
    };
    region.childNodes.forEach((node) => {
      if (node.nodeType === 3) { run += escaped(node.data); return; }
      if (node.nodeType !== 1) return;
      if (!BLOCKS.has(node.tagName)) { run += bare(node); return; }
      flush();
      const key = node.getAttribute("data-md");
      if (key && first.get(region.dataset.malaktEdit + " " + key) === node.outerHTML) {
        out.push({ keep: key.split("-").map(Number) });
      } else {
        out.push({ html: bare(node) });
      }
    });
    flush();
    return out;
  };
  const whole = () => {
    const copy = doc.documentElement.cloneNode(true);
    copy.querySelectorAll("[data-malakt-own]").forEach((el) => el.remove());
    const body = copy.querySelector("body");
    if (body) body.removeAttribute("contenteditable");
    if (about.whole) return (doc.doctype ? "<!doctype html>\n" : "") + copy.outerHTML;
    const head = copy.querySelector("head");
    const mark = head && head.querySelector("meta[charset]");
    if (mark) mark.remove();
    return (head ? head.innerHTML : "") + (body ? body.innerHTML : "");
  };
  const written = () => {
    if (about.kind === "html") return [{ id: about.id, at: about.at, html: whole() }];
    return regions().map((region) => {
      const part = { id: region.dataset.malaktEdit, at: Number(region.dataset.at) };
      if (region.dataset.kind === "markdown") part.blocks = blocks(region);
      else part.html = region.innerHTML;
      return part;
    });
  };
  const changed = () => !!doc && JSON.stringify(written()) !== before;
  const rewritten = () => written().filter((part, i) => JSON.stringify(part) !== given[i]);
  const areas = () => {
    const seen = new Map();
    return (about.kind === "html" ? [doc.body] : regions()).map((el) => {
      const id = el.dataset.malaktEdit || about.id;
      const nth = seen.get(id) || 0;
      seen.set(id, nth + 1);
      return { el, id, nth };
    });
  };
  const stamp = (el) => (el.dataset.malaktEdit ? Number(el.dataset.at) : about.at);
  const restamp = (el, at) => {
    if (el.dataset.malaktEdit) el.dataset.at = String(at);
    else about.at = at;
  };
  const draft = (fresh) => {
    doc.querySelectorAll("input[type=checkbox]")
      .forEach((box) => box.toggleAttribute("checked", box.checked));
    const now = areas().filter((area, i) => area.el.innerHTML !== base[i])
      .map(({ el, id, nth }) => ({ id, nth, at: stamp(el), html: el.innerHTML }));
    const all = now.concat(rest);
    return all.length ? { areas: all, fresh: !!fresh } : null;
  };
  const keep = (now) => {
    const text = now && JSON.stringify(now);
    if (text === kept) return;
    kept = text;
    window.malakt.call("direct_draft", { draft: now }).catch(() => {});
  };
  const flush = () => {
    clearTimeout(later);
    later = 0;
    if (doc && !busy && !gone) keep(draft());
  };
  const unlock = () => {
    regions().filter((region) => region.dataset.kind === "markdown").forEach((region) => {
      region.querySelectorAll("input[type=checkbox]").forEach((box) => { box.disabled = false; });
    });
  };
  const restore = async () => {
    const now = areas();
    const shown = now.map(({ el, id, nth }) => ({ id, nth, at: stamp(el) }));
    let back = null;
    try { back = await window.malakt.call("direct_draft_read", { areas: shown }); } catch (_) { return; }
    if (!back || !doc) return;
    back.areas.forEach((was, i) => {
      if (!was) return;
      now[i].el.innerHTML = was.html;
      restamp(now[i].el, was.at);
    });
    rest = back.rest;
    unlock();
    const held = draft();
    kept = held && JSON.stringify(held);
    if (back.stale) {
      tell("書いている間にほかの場所で書き換えられました");
      again.hidden = false;
    }
    save.disabled = busy || !changed();
  };
  const tell = (text) => { note.textContent = text; note.hidden = !text; };
  const mark = () => {
    clearTimeout(timer);
    timer = setTimeout(() => { save.disabled = busy || !changed(); }, 120);
    if (!later) later = setTimeout(flush, 400);
  };
  const leave = () => {
    gone = true;
    try {
      sessionStorage.setItem(SCROLL, String((frame.contentWindow && frame.contentWindow.scrollY) || 0));
    } catch (_) {}
    location.replace("/");
  };
  const send = async () => {
    if (busy || !changed()) return;
    flush();
    busy = true;
    save.disabled = true;
    tell("");
    try {
      await window.malakt.call("direct_save", { parts: rewritten() });
      leave();
    } catch (e) {
      tell(e.message);
      again.hidden = false;
      busy = false;
      save.disabled = false;
    }
  };
  const keys = (e) => {
    if (!(e.ctrlKey || e.metaKey) || e.shiftKey || e.altKey || e.isComposing) return;
    if (about.saveKeys.includes(e.key.length === 1 ? e.key.toLowerCase() : e.key)) {
      e.preventDefault();
      send();
    }
  };
  const ready = () => {
    doc = frame.contentDocument;
    if (!doc || !doc.body) { doc = null; return; }
    const style = doc.createElement("style");
    style.setAttribute("data-malakt-own", "");
    style.textContent = "[data-malakt-edit]{outline:none;cursor:text}";
    (doc.head || doc.documentElement).appendChild(style);
    const shown = areas();
    shown.forEach((area) => { area.el.contentEditable = "true"; });
    first = new Map();
    unlock();
    regions().filter((region) => region.dataset.kind === "markdown").forEach((region) => {
      Array.from(region.children).forEach((el) => {
        const key = el.getAttribute("data-md");
        if (key) first.set(region.dataset.malaktEdit + " " + key, el.outerHTML);
      });
    });
    base = shown.map((area) => area.el.innerHTML);
    given = written().map((part) => JSON.stringify(part));
    before = JSON.stringify(written());
    doc.addEventListener("input", mark);
    doc.addEventListener("change", mark);
    doc.addEventListener("keydown", keys);
    doc.addEventListener("click", (e) => {
      if (e.target.closest && e.target.closest("a[href]")) e.preventDefault();
    }, true);
    frame.contentWindow.addEventListener("blur", flush);
    if (!shown.length) {
      tell("ここには、表示の上で書き換えられる文がありません");
      cancel.textContent = "閉じる";
      save.hidden = true;
    }
    let y = 0;
    try { y = Number(sessionStorage.getItem(SCROLL)) || 0; } catch (_) {}
    if (y) frame.contentWindow.scrollTo(0, y);
    bar.classList.add("on");
    restore();
  };
  frame.addEventListener("load", ready);
  document.addEventListener("keydown", keys);
  save.addEventListener("click", send);
  cancel.addEventListener("click", leave);
  again.addEventListener("click", () => {
    clearTimeout(later);
    keep(draft(true));
    gone = true;
    location.reload();
  });
  window.addEventListener("pagehide", flush);
  window.addEventListener("blur", flush);
  document.addEventListener("visibilitychange", flush);
  Object.defineProperty(window, "__malaktDirect", {
    value: Object.freeze({
      close: () => {
        if (!changed()) { leave(); return; }
        bar.classList.remove("nudge");
        void bar.offsetWidth;
        bar.classList.add("nudge");
      },
    }),
  });
})();"#;

pub fn policy(inert: bool) -> std::borrow::Cow<'static, str> {
    if !inert {
        return core::CSP.into();
    }
    let kept = core::CSP
        .split("; ")
        .filter(|rule| !rule.starts_with("script-src "));
    let mut rules: Vec<&str> = kept.collect();
    rules.push("script-src 'none'");
    rules.join("; ").into()
}

fn escaped(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;")
}

pub fn page(editing: &core::Editing) -> String {
    let about = serde_json::json!({
        "id": editing.id,
        "kind": editing.kind.as_str(),
        "at": editing.at,
        "whole": editing.whole,
        "saveKeys": SAVE_KEYS,
    });
    format!(
        "<!doctype html><html><head><meta charset=\"utf-8\">\
         <meta name=\"viewport\" content=\"width=device-width,initial-scale=1\">\
         <title>{}</title><style>{STYLE}</style></head><body>\
         <iframe id=\"page\" sandbox=\"allow-same-origin allow-scripts\" src=\"{DIRECT_PATH}\"></iframe>\
         <div id=\"bar\"><span id=\"note\" hidden></span>\
         <button id=\"again\" hidden>読み直す</button>\
         <button id=\"cancel\">キャンセル</button>\
         <button id=\"save\" title=\"{SAVE_KEY}\" disabled>保存</button></div>\
         <script>const about = {about};{SCRIPT}</script></body></html>",
        escaped(&editing.title)
    )
}

fn piece(asked: &Value) -> Result<Piece, String> {
    if let Some(html) = asked.get("html").and_then(Value::as_str) {
        return Ok(Piece::Html(html.to_owned()));
    }
    let ends: Option<Vec<usize>> = asked.get("keep").and_then(Value::as_array).map(|ends| {
        ends.iter()
            .filter_map(|end| end.as_u64().map(|end| end as usize))
            .collect()
    });
    match ends.as_deref() {
        Some([start, end]) => Ok(Piece::Keep(*start, *end)),
        _ => Err("blocks の中身は keep か html にしてください".into()),
    }
}

fn edit(asked: &Value) -> Result<core::DirectEdit, String> {
    let id = asked
        .get("id")
        .and_then(Value::as_str)
        .ok_or("id が必要です")?;
    let at = asked
        .get("at")
        .and_then(Value::as_i64)
        .ok_or("at が必要です")?;
    let wrote = match (
        asked.get("html").and_then(Value::as_str),
        asked.get("blocks"),
    ) {
        (Some(html), _) => core::Wrote::Html(html.to_owned()),
        (None, Some(Value::Array(blocks))) => {
            core::Wrote::Blocks(blocks.iter().map(piece).collect::<Result<_, _>>()?)
        }
        _ => return Err("html か blocks が必要です".into()),
    };
    Ok(core::DirectEdit {
        id: id.to_owned(),
        at,
        wrote,
    })
}

pub fn save(
    args: &Value,
    page: &str,
    editing: bool,
    store: &mut Store,
) -> Result<(Value, Wrote), String> {
    if !editing {
        return Err("表示の上の編集は、編集を開いたページからだけ保存できます".into());
    }
    let core = |e: malakt_core::Error| e.to_string();
    let parts = args
        .get("parts")
        .and_then(Value::as_array)
        .ok_or("parts が必要です")?;
    let edits = parts.iter().map(edit).collect::<Result<Vec<_>, _>>()?;
    store.undo_mark().map_err(core)?;
    let saved = store.save_direct(page, &edits).map_err(core)?;
    store.undo_mark().map_err(core)?;
    let changed = saved.len();
    let wrote = if changed == 0 {
        Wrote::Nothing
    } else {
        Wrote::Reloading
    };
    Ok((serde_json::json!({ "saved": changed }), wrote))
}

#[cfg(test)]
mod tests {
    use super::{page, SAVE_KEY, SAVE_KEYS};
    use malakt_core::artifact::{Editing, Kind};

    #[test]
    fn the_edit_page_saves_with_enter_or_s_held_with_ctrl_or_cmd_in_the_page_and_around_it() {
        let shown = page(&Editing {
            id: "q7xk2mvp".into(),
            title: "w3n8c5rd".into(),
            kind: Kind::Markdown,
            at: 7,
            whole: false,
        });
        assert_eq!(SAVE_KEYS, ["Enter", "s"]);
        assert!(shown.contains(r#""saveKeys":["Enter","s"]"#));
        assert!(shown.contains("about.saveKeys.includes("));
        assert!(shown.contains("(e.ctrlKey || e.metaKey)"));
        assert!(shown.contains(r#"doc.addEventListener("keydown", keys);"#));
        assert!(shown.contains(r#"document.addEventListener("keydown", keys);"#));
        assert!(shown.contains(&format!(
            r#"<button id="save" title="{SAVE_KEY}" disabled>保存</button>"#
        )));
    }
}
