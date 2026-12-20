"use strict";
const $ = (s) => document.querySelector(s);
const main = $("main"),
  dialog = $("dialog");
const names = { tasks: "タスク", bots: "bot", sync: "端末間同期" };
const iosNavigation = window.webkit?.messageHandlers?.navigation;
const labels = {
  needs_action: "未着手",
  in_process: "進行中",
  completed: "完了",
  cancelled: "中止",
};
const scopes = {
  tasks: "ワークスペースとタスク",
  bots: "bot のみ",
  profile: "両方（このプロファイル）",
};
const paths = {
  tasks: "M4 5l2 2 4-4M4 13l2 2 4-4M4 21l2 2 4-4M13 6h8M13 14h8M13 22h8",
  bots: "M12 3v4M9 3h3M5 7h14q2 0 2 2v9q0 2-2 2H5q-2 0-2-2V9q0-2 2-2M8 12v3M16 12v3M1 12v3M23 12v3",
  sync: "M3 11a9 9 0 0 1 15-6l3 3M21 3v5h-5M21 13a9 9 0 0 1-15 6l-3-3M3 21v-5h5",
  arrow: "M9 5l7 7-7 7",
  lock: "M5 10h14v11H5zM8 10V7a4 4 0 1 1 8 0v3M12 14v3",
};
let data,
  workspace = "",
  view = "tasks",
  scope = "tasks",
  switching = false,
  generation = 0,
  noticeTimer;
function el(tag, text = "", cls = "") {
  const n = document.createElement(tag);
  n.textContent = text;
  n.className = cls;
  return n;
}
function icon(name) {
  const ns = "http://www.w3.org/2000/svg";
  const svg = document.createElementNS(ns, "svg"),
    path = document.createElementNS(ns, "path");
  svg.setAttribute("viewBox", "0 0 24 24");
  svg.setAttribute("aria-hidden", "true");
  for (const [key, value] of Object.entries({
    d: paths[name],
    fill: "none",
    stroke: "currentColor",
    "stroke-width": "1.8",
    "stroke-linecap": "round",
    "stroke-linejoin": "round",
  }))
    path.setAttribute(key, value);
  svg.append(path);
  return svg;
}
function notice(text) {
  clearTimeout(noticeTimer);
  $("#notice").textContent = text;
  $("#notice").hidden = false;
  noticeTimer = setTimeout(() => ($("#notice").hidden = true), 2600);
}
async function call(obj) {
  const input = JSON.stringify(obj);
  const raw = window.Malakt
    ? await window.Malakt.call(input)
    : await window.webkit.messageHandlers.malakt.postMessage(input);
  const result = JSON.parse(raw);
  if (result.error) throw Error(result.error);
  return result;
}
function button(title, fn, cls = "") {
  const b = el("button", title, cls);
  b.type = "button";
  b.onclick = async () => {
    b.disabled = true;
    try {
      await fn();
    } catch (e) {
      notice(e.message);
    } finally {
      b.disabled = false;
    }
  };
  return b;
}
function field(parent, title, type, value = "", options = {}) {
  const label = el("label", title);
  const input = el(["textarea", "select"].includes(type) ? type : "input");
  if (input.tagName === "INPUT") input.type = type;
  for (const [v, text] of Object.entries(options))
    input.add(new Option(text, v));
  input.value = value ?? "";
  label.append(input);
  parent.append(label);
  return input;
}
function edit(kind, current) {
  const fields = $("#fields");
  fields.replaceChildren();
  $("#message").textContent = "";
  $("dialog h2").textContent =
    { workspace: "ワークスペース", task: "タスク", bot: "bot" }[kind] +
    (current ? "を編集" : "を追加");
  const name = field(
    fields,
    kind === "task" ? "タイトル" : "名前",
    "text",
    current?.title ?? current?.name,
  );
  name.required = true;
  const build = { op: kind, id: current?.id, original: current };
  let submit;
  if (kind === "task") {
    const spaces = { "": "未分類" };
    for (const w of data.workspaces) spaces[w.id] = w.name;
    const w = field(
      fields,
      "ワークスペース",
      "select",
      current ? current.workspace : workspace,
      spaces,
    );
    w.disabled = !!current;
    const status = field(
      fields,
      "状態",
      "select",
      current?.status ?? "needs_action",
      labels,
    );
    const date = field(fields, "期限", "date", current?.due?.split(" ")[0]);
    const description = field(fields, "説明", "textarea", current?.description);
    submit = () => ({
      ...build,
      title: name.value,
      workspace: w.value || null,
      status: status.value,
      description: description.value,
      due: date.value ? date.value + (current?.due?.slice(10) ?? "") : null,
    });
  } else if (kind === "bot") {
    const instructions = field(
      fields,
      "指示",
      "textarea",
      current?.instructions,
    );
    submit = () => ({
      ...build,
      name: name.value,
      instructions: instructions.value,
    });
  } else submit = () => ({ ...build, name: name.value });
  $("form").onsubmit = async (event) => {
    event.preventDefault();
    const save = $("form .primary");
    if (save.disabled) return;
    save.disabled = true;
    try {
      const prev = data;
      data = await call(submit());
      if (kind === "workspace")
        workspace = data.workspaces.find(
          (w) => !prev.workspaces.some((o) => o.id === w.id),
        ).id;
      dialog.close();
      render();
      notice("この端末に保存しました");
    } catch (e) {
      $("#message").textContent = e.message;
    } finally {
      save.disabled = false;
    }
  };
  dialog.showModal();
  updateNavigation();
  name.focus();
}
function item(t, isBot = false) {
  const row = el("div", "", "item"),
    done = t.status === "completed";
  if (isBot) {
    const robot = el("div", "", "robot");
    robot.append(icon("bots"));
    row.append(robot);
  } else {
    const check = button(
      "",
      async () => {
        data = await call({
          ...t,
          op: "task",
          original: t,
          status: done ? "needs_action" : "completed",
        });
        render();
      },
      "check" + (done ? " done" : ""),
    );
    check.setAttribute("aria-label", done ? "未着手に戻す" : "完了にする");
    check.append(el("span", done ? "✓" : ""));
    row.append(check);
  }
  const details = button(
    isBot ? t.name : t.title,
    () => edit(isBot ? "bot" : "task", t),
    "details",
  );
  const meta = el("div", "", "meta");
  if (isBot) meta.append(el("span", t.instructions || "指示なし"));
  else {
    const ws = data.workspaces.find((w) => w.id === t.workspace);
    meta.append(
      el(
        "span",
        labels[t.status],
        "tag" + (done ? " done" : t.status === "in_process" ? " active" : ""),
      ),
      el("span", ws?.name ?? "未分類"),
    );
    if (t.due) meta.append(el("span", t.due));
  }
  details.append(meta);
  row.append(details, icon("arrow"));
  main.append(row);
}
function tasks() {
  const all = data.tasks.filter((t) => !workspace || t.workspace === workspace);
  const completed = all.filter((t) => t.status === "completed").length;
  const summary = el("div", "", "summary"),
    progress = el("progress");
  progress.max = all.length || 1;
  progress.value = completed;
  summary.append(
    el("strong", completed),
    el("span", "/ " + all.length + " 件完了"),
    progress,
  );
  const chips = el("div", "", "chips");
  for (const w of [{ id: "", name: "すべて" }, ...data.workspaces]) {
    chips.append(
      button(
        w.name,
        () => {
          workspace = w.id;
          render();
        },
        workspace === w.id ? "selected" : "",
      ),
    );
  }
  chips.append(button("＋ ワークスペース", () => edit("workspace")));
  main.append(summary, chips);
  chips
    .querySelector(".selected")
    .scrollIntoView({ block: "nearest", inline: "nearest" });
  if (!all.length) {
    const empty = el("div", "", "empty");
    empty.append(icon("tasks"), el("p", "タスクはまだありません"));
    main.append(empty);
  }
  for (const [title, closed] of [
    ["進行中・未着手", false],
    ["完了・中止", true],
  ]) {
    const list = all.filter(
      (t) => ["completed", "cancelled"].includes(t.status) === closed,
    );
    if (list.length) main.append(el("h3", title + "　" + list.length));
    for (const t of list) item(t);
  }
}
function panel(title) {
  const p = el("section", "", "panel");
  p.append(el("h2", title));
  main.append(p);
  return p;
}
function sync() {
  const setup = panel("同期の範囲");
  const select = field(
    setup,
    "両方の端末で同じ範囲を選択",
    "select",
    scope,
    scopes,
  );
  const info = el("p");
  select.onchange = () => {
    scope = select.value;
    info.textContent =
      (scope === "bots" ? "" : "ワークスペース、タイトル、説明、状態、期限。") +
      (scope === "tasks"
        ? ""
        : "bot の名前と指示。指示内の秘密情報に注意してください。");
  };
  select.onchange();
  setup.append(info);
  const network = panel("同じネットワークで接続");
  network.append(
    el("p", "片方で待ち受け、もう片方で表示されたアドレスを入力します。"),
  );
  const host = button(
    "この端末で待ち受ける",
    async () => {
      const n = generation;
      const { addresses } = await call({ op: "addresses" });
      if (n !== generation) return;
      if (!addresses.length)
        throw Error("Wi-Fi または有線 LAN に接続してください");
      if (addresses.length === 1) return start(addresses[0] + ":0", true);
      host.hidden = true;
      for (const address of addresses)
        network.insertBefore(
          button(address, () => start(address + ":0", true), "secondary"),
          host,
        );
    },
    "primary",
  );
  network.append(host);
  const address = field(network, "接続先", "text");
  address.placeholder = "IPv4 アドレス:ポート";
  address.autocapitalize = "none";
  address.autocomplete = "off";
  network.append(
    button(
      "相手の端末に接続",
      () => start(address.value.trim(), false),
      "secondary",
    ),
  );
  const note = el("div", " 接続ごとに暗号化し、照合後に送信します。", "line");
  note.prepend(icon("lock"));
  main.append(note);
}
function stage(title) {
  main.replaceChildren();
  const p = panel(title);
  window.scrollTo(0, 0);
  p.append(el("p", scopes[scope]));
  main.append(button("中止する", () => switchView("sync"), "cancel"));
  return p;
}
async function start(address, listen) {
  const n = ++generation;
  const p = stage(listen ? "接続を待っています" : "接続しています");
  try {
    const res = await call({ op: "start", selection: scope, address, listen });
    if (n !== generation) return;
    p.append(el("div", res.address, "code"), el("p", "待ち時間は 2 分です。"));
    while (n === generation) {
      await new Promise((resolve) => setTimeout(resolve, 300));
      if (n !== generation) return;
      const result = await call({ op: "poll" });
      if (n !== generation) return;
      if (result.code) {
        const confirm = stage("照合コードの確認");
        confirm.append(
          el("div", result.code.replace(/^(.{14}) /, "$1\n"), "code"),
          el(
            "p",
            "両端末のコードをすべて比較してください。両方で承認すると、選んだ範囲を互いに送信します。",
          ),
        );
        confirm.append(
          button(
            "一致したので承認",
            async () => {
              await call({ op: "approve", code: result.code });
              if (n === generation) stage("相手の承認・受信待ち");
            },
            "primary",
          ),
        );
      }
      if (result.changes) {
        review(result.changes);
        return;
      }
    }
  } catch (e) {
    if (n === generation) {
      render();
      notice(e.message);
    }
  }
}
function review(changes) {
  const p = stage("受信内容の確認");
  const choices = [];
  const fields = {
    name: "名前",
    instructions: "指示",
    title: "タイトル",
    status: "状態",
    description: "説明",
    due: "期限",
    workspace: "ワークスペース",
    parent: "親",
  };
  if (!changes.length) p.append(el("p", "受信した変更はありません"));
  for (const c of changes) {
    const row = el("div", "", "change");
    const value = (v) => (c.field === "status" ? labels[v] : v) || "（なし）";
    const kindName = {
      workspace: "ワークスペース",
      task: "タスク",
      bot: "bot",
    }[c.kind];
    row.append(el("b", kindName + "　" + c.name + " ・ " + fields[c.field]));
    if (c.before || c.conflict) row.append(el("p", "手元　" + value(c.before)));
    row.append(el("p", "相手　" + value(c.after)));
    if (c.conflict)
      choices.push(
        field(row, "競合した項目", "select", "", {
          "": "選んでください",
          local: "手元を残す",
          remote: "相手を採用",
        }),
      );
    p.append(row);
  }
  p.append(
    button(
      "この端末に反映",
      async () => {
        if (choices.some((c) => !c.value))
          throw Error("競合した項目を選んでください");
        try {
          data = await call({
            op: "apply",
            choices: choices.map((c) => c.value === "remote"),
          });
          await switchView(scope === "bots" ? "bots" : "tasks");
          notice("この端末に反映しました");
        } catch (e) {
          render();
          notice(e.message);
        }
      },
      "primary",
    ),
  );
}
function updateNavigation() {
  if (!iosNavigation) return;
  iosNavigation.postMessage(dialog.open ? "editing" : view);
  document.documentElement.classList.add("ios-navigation");
}
async function navigateFromIOS(action) {
  if (!iosNavigation || !data || dialog.open || switching) return;
  if (action === "add") {
    if (view !== "sync") $("#add").click();
  } else if (Object.hasOwn(names, action) && action !== view) {
    switching = true;
    try {
      await switchView(action);
    } finally {
      switching = false;
    }
  }
}
function render() {
  main.replaceChildren();
  $("h1").textContent = names[view];
  $("#add").hidden = view === "sync";
  $("#add").textContent = view === "bots" ? "＋ bot" : "＋ タスク";
  for (const b of document.querySelectorAll("nav button"))
    b.classList.toggle("selected", b.dataset.view === view);
  if (view === "tasks") tasks();
  else if (view === "bots") {
    main.append(el("div", "名前と指示をこの端末に保存します。", "panel small"));
    for (const b of data.bots) item(b, true);
  } else sync();
  updateNavigation();
}
async function switchView(next) {
  generation++;
  try {
    if (view === "sync") await call({ op: "cancel" });
    data = await call({ op: "list" });
    view = next;
    render();
    window.scrollTo(0, 0);
  } catch (e) {
    notice(e.message);
  }
}
for (const b of document.querySelectorAll("nav button")) {
  b.prepend(icon(b.dataset.view));
  b.onclick = () => switchView(b.dataset.view);
}
$("#add").onclick = () => edit(view === "bots" ? "bot" : "task");
$("#close").onclick = () => dialog.close();
dialog.addEventListener("close", updateNavigation);
document.addEventListener("visibilitychange", () => {
  if (document.hidden && view === "sync") switchView("sync");
});
switchView(view);
