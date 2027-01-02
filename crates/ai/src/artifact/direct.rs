use super::Wrote;
use malakt_core::artifact as core;
use malakt_core::direct::Piece;
use malakt_core::Store;
use malakt_words::say;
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
#label{position:fixed;box-sizing:border-box;resize:none;max-width:100vw;max-height:100vh;\
background:var(--bg);color:var(--fg);border:1px solid var(--main);padding:3px 5px}\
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
#ask{box-sizing:border-box;width:min(360px,calc(100vw - 32px));padding:18px;border:1px solid var(--line);\
border-radius:12px;background:var(--bg);color:var(--fg);box-shadow:0 12px 40px rgba(0,0,0,.3);\
font:14px/1.6 system-ui,-apple-system,'Segoe UI','Hiragino Sans','Yu Gothic UI',sans-serif}\
#ask[open]{animation:ask .16s ease-out}\
#ask::backdrop{background:rgba(0,0,0,.35)}\
@keyframes ask{from{opacity:0;transform:translateY(8px)}}\
#ask p{margin:0 0 16px}\
#ask div{display:flex;justify-content:flex-end;gap:8px}\
#discard{background:var(--bad);border-color:var(--bad);color:var(--on)}\
#discard:hover{background:var(--bad);opacity:.88}\
#save:disabled{opacity:.4;cursor:default;transform:none}\
@media(prefers-reduced-motion:reduce){#bar,button{transition:none}#ask[open],#bar.nudge{animation:none}}";

const SCRIPT: &str = r#"(() => {
  const frame = document.getElementById("page");
  const bar = document.getElementById("bar");
  const note = document.getElementById("note");
  const again = document.getElementById("again");
  const cancel = document.getElementById("cancel");
  const save = document.getElementById("save");
  const label = document.getElementById("label");
  const ask = document.getElementById("ask");
  const discard = document.getElementById("discard");
  const stay = document.getElementById("stay");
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
  let settled = false;
  let writing = null;
  let areas = [];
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
  const initialOpen = new WeakMap();
  const copyForSave = (root) => {
    const copy = root.cloneNode(true);
    const originals = root.querySelectorAll("details");
    copy.querySelectorAll("details").forEach((item, i) => {
      const original = originals[i];
      if (!initialOpen.has(original)) initialOpen.set(original, original.getAttribute("open"));
      const value = initialOpen.get(original);
      item.removeAttribute("open");
      if (value !== null) item.setAttribute("open", value);
    });
    return copy;
  };
  const contents = (area) => area.el.querySelector("details") ? copyForSave(area.el).innerHTML : area.el.innerHTML;
  const whole = (doc, full, bodyEditing) => {
    const copy = copyForSave(doc.documentElement);
    copy.querySelectorAll("[data-malakt-own]").forEach((el) => el.remove());
    const body = copy.querySelector("body");
    if (body && bodyEditing === null) body.removeAttribute("contenteditable");
    else if (body) body.setAttribute("contenteditable", bodyEditing);
    if (full) return (doc.doctype ? "<!doctype html>\n" : "") + copy.outerHTML;
    const head = copy.querySelector("head");
    const mark = head && head.querySelector("meta[charset]");
    if (mark) mark.remove();
    return (head ? head.innerHTML : "") + (body ? body.innerHTML : "");
  };
  const written = () => areas.map((area) => {
    const { el, id, at, kind, full, bodyEditing } = area;
    const part = { id, at };
    if (kind === "markdown") part.blocks = blocks(el);
    else if (el === el.ownerDocument.body) part.html = whole(el.ownerDocument, full, bodyEditing);
    else part.html = contents(area);
    return part;
  });
  const changed = () => !!doc && JSON.stringify(written()) !== before;
  const rewritten = () => written().filter((part, i) => JSON.stringify(part) !== given[i]);
  const editableAreas = () => {
    const seen = new Map();
    const single = about.kind === "html";
    return (single ? [doc.body] : regions()).flatMap((region) => {
      const el = region.matches("iframe") ? region.contentDocument?.body : region;
      if (!el) return [];
      const id = single ? about.id : region.dataset.malaktEdit;
      const nth = seen.get(id) || 0;
      seen.set(id, nth + 1);
      const at = single ? about.at : Number(region.dataset.at);
      const kind = single ? about.kind : region.dataset.kind;
      const full = single ? about.whole : region.dataset.whole === "true";
      return [{ el, id, nth, at, kind, full, bodyEditing: el.getAttribute("contenteditable") }];
    });
  };
  const draft = (fresh) => {
    doc.querySelectorAll("input[type=checkbox]")
      .forEach((box) => box.toggleAttribute("checked", box.checked));
    const now = areas.flatMap((area, i) => {
      const html = contents(area);
      const { id, nth, at } = area;
      return html === base[i] ? [] : [{ id, nth, at, html }];
    });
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
    const shown = areas.map(({ id, nth, at }) => ({ id, nth, at }));
    let back = null;
    try { back = await window.malakt.call("direct_draft_read", { areas: shown }); } catch (_) { return; }
    if (!back || !doc) return;
    back.areas.forEach((was, i) => {
      if (!was) return;
      areas[i].el.innerHTML = was.html;
      areas[i].at = was.at;
    });
    rest = back.rest;
    unlock();
    const held = draft();
    kept = held && JSON.stringify(held);
    if (back.stale) {
      tell(about.says.rewritten);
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
  const editLabel = (event) => {
    if (event.button !== 0 || busy) return;
    const el = event.target;
    if (!areas.some((area) => area.kind === "html" && area.el.contains(el))) return;
    if (el.closest("script,style,template,noscript")) return;
    if (event.type === "pointerdown") {
      if (el.closest("summary")) return;
      if (!el.closest('svg text,button,a,select,textarea,input,[contenteditable="false"]')) return;
    }
    let box = el.getBoundingClientRect();
    let value, write;
    if (el.matches("input,textarea")) {
      if (el.matches("input") && !["text","search","tel","email","url","submit","button","reset"].includes(el.type)) return;
      const key = !el.defaultValue && el.placeholder ? "placeholder" : "defaultValue";
      value = el[key];
      write = (text) => { el[key] = text; };
    } else {
      const parent = el.matches("select") ? el.selectedOptions[0] : el;
      if (!parent) return;
      const nodes = Array.from(parent.childNodes).filter((node) => node.nodeType === 3 && node.data.trim());
      const range = el.ownerDocument.createRange();
      const hit = nodes.find((node) => {
        range.selectNodeContents(node);
        return Array.from(range.getClientRects()).some((r) =>
          event.clientX >= r.left && event.clientX <= r.right && event.clientY >= r.top && event.clientY <= r.bottom);
      });
      const node = hit || (nodes.length === 1 && nodes[0]);
      if (!node) return;
      if (hit) box = range.getBoundingClientRect();
      value = node.data;
      write = (text) => { node.data = text; };
    }
    event.preventDefault();
    label.hidden = false;
    label.value = value;
    const view = el.ownerDocument.defaultView;
    const offset = view.frameElement.getBoundingClientRect();
    const style = view.getComputedStyle(el);
    label.style.font = style.font;
    label.style.width = Math.max(140, box.width + 18) + "px";
    label.style.height = Math.max(32, box.height + 10) + "px";
    label.style.left = Math.max(0, Math.min(offset.left + box.left - 6, innerWidth - label.offsetWidth)) + "px";
    label.style.top = Math.max(0, Math.min(offset.top + box.top - 4, innerHeight - label.offsetHeight)) + "px";
    label.oninput = () => { write(label.value); mark(); };
    label.onkeydown = (e) => {
      if (e.isComposing || e.ctrlKey || e.metaKey || e.shiftKey) return;
      if (e.key === "Escape") { write(value); mark(); }
      else if (e.key !== "Enter") return;
      e.preventDefault();
      label.blur();
    };
    label.focus();
    label.select();
  };
  label.addEventListener("blur", () => {
    label.hidden = true;
    label.oninput = label.onkeydown = null;
  });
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
      await window.malakt.call("direct_save", { parts: rewritten(), rest });
      leave();
    } catch (e) {
      tell(e.message);
      again.hidden = false;
      busy = false;
      save.disabled = false;
    }
  };
  const back = () => {
    ask.close();
    if (!writing) return;
    writing.el.focus({ preventScroll: true });
    if (!writing.range) return;
    const picked = writing.el.ownerDocument.getSelection();
    picked.removeAllRanges();
    picked.addRange(writing.range);
  };
  const exit = (from) => {
    if (busy || gone || (doc && !settled)) return;
    if (!changed() && !rest.length) { leave(); return; }
    const el = from.document.activeElement;
    const picked = from.getSelection();
    writing = el && { el, range: el.isContentEditable && picked.rangeCount ? picked.getRangeAt(0).cloneRange() : null };
    ask.showModal();
    discard.focus();
  };
  const escape = (e) => {
    if (e.key !== "Escape" || e.defaultPrevented || e.isComposing || e.keyCode === 229) return;
    if (e.ctrlKey || e.metaKey || e.shiftKey || e.altKey) return;
    e.preventDefault();
    if (e.repeat) return;
    if (ask.open) back();
    else exit(e.view);
  };
  const keys = (e) => {
    escape(e);
    if (ask.open) {
      if (e.key !== "Enter") return;
      const held = e.repeat || e.isComposing || e.ctrlKey || e.metaKey || e.shiftKey || e.altKey;
      if (!held && e.target === stay) return;
      e.preventDefault();
      if (!held) leave();
      return;
    }
    if (!(e.ctrlKey || e.metaKey) || e.shiftKey || e.altKey || e.isComposing) return;
    if (about.saveKeys.includes(e.key.length === 1 ? e.key.toLowerCase() : e.key)) {
      e.preventDefault();
      send();
    }
  };
  const listen = (doc) => {
    const style = doc.createElement("style");
    style.setAttribute("data-malakt-own", "");
    style.textContent = "[data-malakt-edit]{outline:none;cursor:text}" +
      "body[contenteditable=true] *,[data-malakt-edit][data-kind=html] *{" +
      "user-select:text!important;-webkit-user-select:text!important;pointer-events:auto!important;cursor:text}";
    (doc.head || doc.documentElement).appendChild(style);
    doc.addEventListener("input", mark);
    doc.addEventListener("change", mark);
    doc.addEventListener("keydown", keys);
    doc.addEventListener("pointerdown", editLabel, true);
    doc.addEventListener("dblclick", editLabel, true);
    doc.addEventListener("click", (e) => {
      if (e.target.closest && e.target.closest("a[href],button,input[type=submit],input[type=reset]")) e.preventDefault();
    }, true);
    doc.defaultView.addEventListener("blur", flush);
  };
  const ready = () => {
    doc = frame.contentDocument;
    if (!doc || !doc.body) { doc = null; return; }
    areas = editableAreas();
    new Set([doc, ...areas.map(({ el }) => el.ownerDocument)]).forEach(listen);
    areas.forEach(({ el }) => { el.contentEditable = "true"; });
    first = new Map();
    unlock();
    regions().filter((region) => region.dataset.kind === "markdown").forEach((region) => {
      Array.from(region.children).forEach((el) => {
        const key = el.getAttribute("data-md");
        if (key) first.set(region.dataset.malaktEdit + " " + key, el.outerHTML);
      });
    });
    base = areas.map(contents);
    given = written().map((part) => JSON.stringify(part));
    before = JSON.stringify(written());
    if (!areas.length) {
      tell(about.says.nothing);
      cancel.textContent = about.says.close;
      save.hidden = true;
    }
    let y = 0;
    try { y = Number(sessionStorage.getItem(SCROLL)) || 0; } catch (_) {}
    if (y) frame.contentWindow.scrollTo(0, y);
    bar.classList.add("on");
    restore().then(() => {
      settled = true;
      if (areas.length && document.activeElement === document.body && doc.activeElement === doc.body) {
        areas[0].el.focus({ preventScroll: true });
      }
    });
  };
  frame.addEventListener("load", ready);
  document.addEventListener("keydown", keys);
  save.addEventListener("click", send);
  cancel.addEventListener("click", leave);
  discard.addEventListener("click", leave);
  stay.addEventListener("click", back);
  ask.addEventListener("cancel", (e) => { e.preventDefault(); back(); });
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

pub fn rewritten_elsewhere() -> &'static str {
    say!("書いている間にほかの場所で書き換えられました")
}

pub fn page(editing: &core::Editing) -> String {
    let about = serde_json::json!({
        "id": editing.id,
        "kind": editing.kind.as_str(),
        "at": editing.at,
        "whole": editing.whole,
        "saveKeys": SAVE_KEYS,
        "says": {
            "rewritten": rewritten_elsewhere(),
            "nothing": say!("ここには、表示の上で書き換えられる文がありません"),
            "close": say!("閉じる"),
        },
    });
    format!(
        "<!doctype html><html><head><meta charset=\"utf-8\">\
         <meta name=\"viewport\" content=\"width=device-width,initial-scale=1\">\
         <title>{}</title><style>{STYLE}</style></head><body>\
         <iframe id=\"page\" sandbox=\"allow-same-origin allow-scripts\" src=\"{DIRECT_PATH}\"></iframe>\
         <textarea id=\"label\" aria-label=\"{edit_text}\" hidden></textarea>\
         <div id=\"bar\"><span id=\"note\" hidden></span>\
         <button id=\"again\" hidden>{reload}</button>\
         <button id=\"cancel\">{cancel}</button>\
         <button id=\"save\" title=\"{SAVE_KEY}\" disabled>{keep}</button></div>\
         <dialog id=\"ask\" aria-labelledby=\"asked\">\
         <p id=\"asked\">{ask}</p>\
         <div><button id=\"stay\" title=\"Esc\">{cancel}</button>\
         <button id=\"discard\" title=\"Enter\">{discard}</button></div></dialog>\
         <script>const about = {about};{SCRIPT}</script></body></html>",
        escaped(&editing.title),
        edit_text = say!("文言を編集"),
        reload = say!("読み直す"),
        cancel = say!("キャンセル"),
        keep = say!("保存"),
        ask = say!("変更が破棄されますがよろしいでしょうか？"),
        discard = say!("破棄"),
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
        _ => Err(say!("blocks の中身は keep か html にしてください").into()),
    }
}

fn edit(asked: &Value) -> Result<core::DirectEdit, String> {
    let id = asked
        .get("id")
        .and_then(Value::as_str)
        .ok_or(say!("id が必要です"))?;
    let at = asked
        .get("at")
        .and_then(Value::as_i64)
        .ok_or(say!("at が必要です"))?;
    let wrote = match (
        asked.get("html").and_then(Value::as_str),
        asked.get("blocks"),
    ) {
        (Some(html), _) => core::Wrote::Html(html.to_owned()),
        (None, Some(Value::Array(blocks))) => {
            core::Wrote::Blocks(blocks.iter().map(piece).collect::<Result<_, _>>()?)
        }
        _ => return Err(say!("html か blocks が必要です").into()),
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
        return Err(say!("表示の上の編集は、編集を開いたページからだけ保存できます").into());
    }
    let core = |e: malakt_core::Error| e.to_string();
    let parts = args
        .get("parts")
        .and_then(Value::as_array)
        .ok_or(say!("parts が必要です"))?;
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
    fn html_labels_are_edited_outside_the_document_and_saved_as_text() {
        let shown = page(&Editing {
            id: "q7xk2mvp".into(),
            title: "w3n8c5rd".into(),
            kind: Kind::Html,
            at: 7,
            whole: true,
        });
        assert!(shown.contains(r#"<textarea id="label""#));
        assert!(shown.contains(r#"doc.addEventListener("pointerdown", editLabel, true)"#));
        assert!(shown.contains("svg text"));
        assert!(shown.contains("node.data = text"));
        assert!(shown.contains(r#"if (e.key === "Escape") { write(value);"#));
        assert!(shown.contains("area.el.innerHTML"));
    }

    #[test]
    fn direct_editing_leaves_summary_clicks_to_the_browser_and_keeps_the_original_open_state() {
        let shown = page(&Editing {
            id: "p5tj2xnc".into(),
            title: "r4ny8zqa".into(),
            kind: Kind::Html,
            at: 7,
            whole: true,
        });
        assert!(shown.contains(r#"if (el.closest("summary")) return;"#));
        assert!(shown.contains(r#"doc.addEventListener("dblclick", editLabel, true)"#));
        assert!(shown.contains(
            r#"e.target.closest("a[href],button,input[type=submit],input[type=reset]")"#
        ));
        assert!(shown.contains(r#"initialOpen.set(original, original.getAttribute("open"))"#));
        assert!(shown.contains("copyForSave(doc.documentElement)"));
        assert!(shown.contains("base = areas.map(contents)"));
    }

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

    #[test]
    fn escape_leaves_the_edit_page_and_asks_before_changes_are_thrown_away() {
        let shown = page(&Editing {
            id: "q7xk2mvp".into(),
            title: "w3n8c5rd".into(),
            kind: Kind::Markdown,
            at: 7,
            whole: false,
        });
        assert!(shown.contains("変更が破棄されますがよろしいでしょうか？"));
        assert!(shown.contains(r#"<button id="stay" title="Esc">キャンセル</button>"#));
        assert!(shown.contains(r#"<button id="discard" title="Enter">破棄</button>"#));
        assert!(shown.contains("if (!changed() && !rest.length) { leave(); return; }"));
        assert!(shown.contains("if (ask.open) back();"));
    }
}
