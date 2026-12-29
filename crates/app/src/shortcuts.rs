use gpui_kit::*;
use malakt_core::{
    act::{Act, PASTE_MAX},
    Id,
};
use malakt_words::say;

use crate::panes::PaneOverlay;
use malakt_core::view::ListRow;

use crate::state::{Editing, MainView, Modal, Nav};

actions!(
    malakt,
    [
        NewTask,
        Find,
        Rename,
        DeleteSelected,
        OpenSelected,
        CursorUp,
        CursorDown,
        CursorFirst,
        CursorLast,
        CursorPageUp,
        CursorPageDown,
        ExtendUp,
        ExtendDown,
        ToggleRow,
        SelectAll,
        CopyLink,
        Duplicate,
        Paste,
        Undo,
        Redo,
        AskUndo,
        AskRedo,
        OpenSettings,
        ShowKeys,
        ToggleFullscreen,
        Reload,
        TextLarger,
        TextSmaller,
        TextReset
    ]
);

pub const LARGER_KEYS: [&str; 5] = if MAC {
    ["cmd-=", "cmd-+", "cmd-shift-=", "cmd-;", "cmd-shift-;"]
} else {
    ["ctrl-=", "ctrl-+", "ctrl-shift-=", "ctrl-;", "ctrl-shift-;"]
};
pub const TEXT_KEYS: &str = if MAC {
    "⌘+ / ⌘- / ⌘0"
} else {
    "Ctrl++ / Ctrl+- / Ctrl+0"
};
pub const SMALLER_KEY: &str = if MAC { "cmd--" } else { "ctrl--" };
pub const RESET_KEY: &str = if MAC { "cmd-0" } else { "ctrl-0" };

const MAC: bool = cfg!(target_os = "macos");

const PAGE: isize = 10;

#[macro_export]
macro_rules! secondary {
    ($key:literal) => {
        if cfg!(target_os = "macos") {
            concat!("cmd-", $key)
        } else {
            concat!("ctrl-", $key)
        }
    };
}

pub fn bind(cx: &mut App) {
    let at = Some("MainView");
    let mut keys = vec![
        KeyBinding::new(secondary!("n"), NewTask, at),
        KeyBinding::new(secondary!("f"), Find, at),
        KeyBinding::new("f2", Rename, at),
        KeyBinding::new("delete", DeleteSelected, at),
        KeyBinding::new("enter", OpenSelected, at),
        KeyBinding::new("up", CursorUp, at),
        KeyBinding::new("down", CursorDown, at),
        KeyBinding::new("home", CursorFirst, at),
        KeyBinding::new("end", CursorLast, at),
        KeyBinding::new("pageup", CursorPageUp, at),
        KeyBinding::new("pagedown", CursorPageDown, at),
        KeyBinding::new("shift-up", ExtendUp, at),
        KeyBinding::new("shift-down", ExtendDown, at),
        KeyBinding::new("space", ToggleRow, at),
        KeyBinding::new(secondary!("a"), SelectAll, at),
        KeyBinding::new(secondary!("c"), CopyLink, at),
        KeyBinding::new(secondary!("d"), Duplicate, at),
        KeyBinding::new(secondary!("v"), Paste, at),
        KeyBinding::new(secondary!("z"), Undo, at),
        KeyBinding::new(secondary!("shift-z"), Redo, at),
        KeyBinding::new(secondary!(","), OpenSettings, at),
        KeyBinding::new(secondary!(","), OpenSettings, Some(crate::FRAME_CONTEXT)),
        KeyBinding::new("f1", ShowKeys, None),
        KeyBinding::new(secondary!("/"), ShowKeys, None),
        KeyBinding::new(secondary!("shift-/"), ShowKeys, None),
        KeyBinding::new(secondary!("?"), ShowKeys, None),
        KeyBinding::new("f5", Reload, at),
        KeyBinding::new(secondary!("r"), Reload, at),
    ];
    if MAC {
        keys.push(KeyBinding::new("cmd-backspace", DeleteSelected, at));
        keys.push(KeyBinding::new("ctrl-cmd-f", ToggleFullscreen, None));
    } else {
        keys.push(KeyBinding::new("f11", ToggleFullscreen, None));
        keys.push(KeyBinding::new("ctrl-y", Redo, at));
    }
    keys.extend(LARGER_KEYS.map(|key| KeyBinding::new(key, TextLarger, None)));
    keys.push(KeyBinding::new(SMALLER_KEY, TextSmaller, None));
    keys.push(KeyBinding::new(RESET_KEY, TextReset, None));
    cx.bind_keys(keys);
    cx.on_action(|_: &TextLarger, cx| step_text(crate::theme::TextZoom::larger, cx));
    cx.on_action(|_: &TextSmaller, cx| step_text(crate::theme::TextZoom::smaller, cx));
    cx.on_action(|_: &TextReset, cx| step_text(|_| Default::default(), cx));
    cx.on_action(|_: &ToggleFullscreen, cx| {
        if let Some(window) = cx.active_window() {
            let _ = window.update(cx, |_, window, _| window.toggle_fullscreen());
        }
    });
}

fn step_text(step: fn(crate::theme::TextZoom) -> crate::theme::TextZoom, cx: &mut App) {
    let now = crate::theme::text_zoom(cx);
    let next = step(now);
    if next == now {
        return;
    }
    if let Err(error) = crate::theme::set_text_zoom(next, cx) {
        crate::ai::shared(cx).update(cx, |s, cx| {
            s.set_error(
                Some(say!("文字の大きさを保存できませんでした: {error}", error).into()),
                cx,
            )
        });
    }
}

pub const LOCK_KEY: &str = if MAC { "⇧⌘L" } else { "Ctrl+Shift+L" };
pub const NEW_WINDOW_KEY: &str = if MAC { "⇧⌘N" } else { "Ctrl+Shift+N" };

pub const KEYS_KEY: &str = if MAC { "⌘?" } else { "Ctrl+?" };

fn pick(windows: &'static str, mac: &'static str) -> &'static str {
    if MAC {
        mac
    } else {
        windows
    }
}

pub fn list_help() -> Vec<(&'static str, &'static str)> {
    vec![
        (pick("Ctrl+N", "⌘N"), say!("新しいタスク")),
        (pick("Ctrl+F", "⌘F"), say!("検索")),
        ("↑ ↓", say!("タスクを選ぶ")),
        ("Home / End", say!("最初 / 最後のタスク")),
        ("PageUp / PageDown", say!("10 行ずつ動く")),
        ("Enter", say!("タスクを開く")),
        ("F2", say!("名前を変更")),
        (pick("Delete", "⌘⌫ / Delete"), say!("削除")),
        ("Space", say!("チェックを付ける / 外す")),
        ("Shift+↑ ↓", say!("続けてチェックを付ける")),
        (pick("Ctrl+A", "⌘A"), say!("すべてにチェックを付ける")),
        (pick("Ctrl+C", "⌘C"), say!("リンクをコピー")),
        (pick("Ctrl+D", "⌘D"), say!("複製")),
        (pick("Ctrl+V", "⌘V"), say!("貼り付けてタスクを追加")),
        (pick("Ctrl+Z", "⌘Z"), say!("元に戻す")),
        (pick("Ctrl+Y / Ctrl+Shift+Z", "⇧⌘Z"), say!("やり直す")),
        ("Esc", say!("閉じる")),
        (pick("Ctrl+J", "⌘J"), "bots"),
        (pick("Ctrl+,", "⌘,"), say!("設定")),
        (pick("F5 / Ctrl+R", "⌘R"), say!("読み込み直す")),
        ("Ctrl+B", say!("ペインの操作")),
    ]
}

pub fn app_help() -> Vec<(&'static str, &'static str)> {
    vec![
        (
            pick("Ctrl+? / Ctrl+/ / F1", "⌘? / ⌘/ / F1"),
            say!("キー操作"),
        ),
        (NEW_WINDOW_KEY, say!("新しいウィンドウ")),
        (LOCK_KEY, say!("今すぐロック")),
        (
            pick("Ctrl++ / Ctrl+-", "⌘+ / ⌘-"),
            say!("文字を大きく / 小さく"),
        ),
        (pick("Ctrl+0", "⌘0"), say!("文字を標準の大きさに")),
        (pick("F11", "⌃⌘F"), say!("全画面")),
        (pick("Ctrl+Q", "⌘Q"), say!("終了")),
    ]
}

impl MainView {
    pub(crate) fn with_shortcuts(&self, d: Stateful<Div>, cx: &mut Context<Self>) -> Stateful<Div> {
        fn list<A: Action>(
            d: Stateful<Div>,
            cx: &mut Context<MainView>,
            run: fn(&mut MainView, &mut Window, &mut Context<MainView>) -> bool,
        ) -> Stateful<Div> {
            d.on_action(cx.listener(move |this, _: &A, window, cx| {
                if !this.list_keys(window, cx) || !this.in_pane(window, cx, run) {
                    cx.propagate();
                }
            }))
        }
        fn anywhere<A: Action>(
            d: Stateful<Div>,
            cx: &mut Context<MainView>,
            run: fn(&mut MainView, &mut Window, &mut Context<MainView>),
        ) -> Stateful<Div> {
            d.on_action(cx.listener(move |this, _: &A, window, cx| {
                if this.covered(cx) || this.beside_browser {
                    cx.propagate();
                    return;
                }
                this.in_pane(window, cx, |view, window, cx| {
                    run(view, window, cx);
                    true
                });
            }))
        }
        let d = anywhere::<NewTask>(d, cx, |v, window, cx| v.add_task(window, cx));
        let d = anywhere::<Find>(d, cx, |v, window, cx| v.find(window, cx));
        let d = anywhere::<Reload>(d, cx, |v, _, cx| v.reload(cx));
        let d = d.on_action(cx.listener(|this, _: &Rename, window, cx| {
            if !this.list_keys(window, cx) {
                cx.propagate();
                return;
            }
            if this.in_pane(window, cx, |v, window, cx| v.rename_task(window, cx)) {
                return;
            }
            match this.shown_nav(cx) {
                Nav::Workspace(id) => this.rename_workspace(id, window, cx),
                _ => cx.propagate(),
            }
        }));
        let d = list::<DeleteSelected>(d, cx, |v, _, cx| v.delete_targets(cx));
        let d = list::<OpenSelected>(d, cx, |v, window, cx| v.open_cursor(window, cx));
        let d = list::<CursorUp>(d, cx, |v, _, cx| v.move_cursor(-1, false, cx));
        let d = list::<CursorDown>(d, cx, |v, _, cx| v.move_cursor(1, false, cx));
        let d = list::<CursorPageUp>(d, cx, |v, _, cx| v.move_cursor(-PAGE, false, cx));
        let d = list::<CursorPageDown>(d, cx, |v, _, cx| v.move_cursor(PAGE, false, cx));
        let d = list::<CursorFirst>(d, cx, |v, _, cx| v.move_cursor(isize::MIN, false, cx));
        let d = list::<CursorLast>(d, cx, |v, _, cx| v.move_cursor(isize::MAX, false, cx));
        let d = list::<ExtendUp>(d, cx, |v, _, cx| v.move_cursor(-1, true, cx));
        let d = list::<ExtendDown>(d, cx, |v, _, cx| v.move_cursor(1, true, cx));
        let d = list::<ToggleRow>(d, cx, |v, _, cx| v.toggle_cursor(cx));
        let d = list::<SelectAll>(d, cx, |v, _, cx| v.select_all(cx));
        let d = list::<CopyLink>(d, cx, |v, window, cx| {
            crate::md_copy::copy_selection(window, cx) || v.copy_links(cx)
        });
        let d = list::<Duplicate>(d, cx, |v, _, cx| v.duplicate_targets(cx));
        let d = list::<Paste>(d, cx, |v, _, cx| v.paste(cx));
        let d = d
            .on_action(cx.listener(|this, _: &Undo, window, cx| {
                if !this.undo_keys(window, cx) || !this.undo(false, cx) {
                    cx.propagate();
                }
            }))
            .on_action(cx.listener(|this, _: &Redo, window, cx| {
                if !this.undo_keys(window, cx) || !this.undo(true, cx) {
                    cx.propagate();
                }
            }));
        let d = d
            .on_action(cx.listener(|this, _: &AskUndo, window, cx| {
                if !this.ask_undo_keys(window, cx) || !this.ask_undo(false, cx) {
                    cx.propagate();
                }
            }))
            .on_action(cx.listener(|this, _: &AskRedo, window, cx| {
                if !this.ask_undo_keys(window, cx) || !this.ask_undo(true, cx) {
                    cx.propagate();
                }
            }));
        d.on_action(cx.listener(|this, _: &OpenSettings, window, cx| {
            if this.covered(cx) || this.beside_browser {
                cx.propagate();
                return;
            }
            this.open_appearance(window, cx)
        }))
        .on_action(cx.listener(|this, _: &ShowKeys, window, cx| {
            if this.beside_browser {
                cx.propagate();
                return;
            }
            this.toggle_keys(window, cx)
        }))
        .on_action(|_: &ToggleFullscreen, window, _| window.toggle_fullscreen())
    }

    pub fn toggle_keys(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.pane_overlay == Some(PaneOverlay::Help) {
            self.pane_overlay = None;
            cx.notify();
        } else {
            self.open_keys(window, cx);
        }
    }

    pub fn open_keys(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.pane_overlay == Some(PaneOverlay::Help) {
            return;
        }
        let panes = self.pane_keys;
        let help = cx.new(|cx| crate::keys_help::KeysHelp::new(Some(panes), window, cx));
        cx.subscribe_in(&help, window, |this, _, _: &DismissEvent, _, cx| {
            if this.pane_overlay == Some(PaneOverlay::Help) {
                this.pane_overlay = None;
                cx.notify();
            }
        })
        .detach();
        self.keys_help = Some(help);
        self.pane_overlay = Some(PaneOverlay::Help);
        cx.notify();
    }

    pub(crate) fn return_from_keys(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.pane_overlay == Some(PaneOverlay::Help) {
            return;
        }
        let Some(help) = &self.keys_help else {
            return;
        };
        if let Some(back) = help.update(cx, |help, _| help.take_back()) {
            match back {
                Some(back) => window.focus(&back, cx),
                None => self.focus.focus(window, cx),
            }
        }
    }

    pub(crate) fn covered(&self, cx: &App) -> bool {
        self.covered_here()
            || self
                .focused_child()
                .is_some_and(|child| child.read(cx).covered_here())
    }

    fn covered_here(&self) -> bool {
        self.modal != Modal::None
            || self.sub_modal.is_some()
            || self.pane_overlay.is_some()
            || self.pane_prefix
            || self.pane_resize
    }

    fn undo_keys(&self, window: &Window, cx: &App) -> bool {
        let artifacts = |view: &MainView| view.modal == Modal::Artifacts;
        self.list_keys(window, cx)
            || ((artifacts(self)
                || self
                    .focused_child()
                    .is_some_and(|child| artifacts(child.read(cx))))
                && window
                    .context_stack()
                    .last()
                    .is_some_and(|context| context.contains("MainView")))
    }

    fn ask_undo_keys(&self, window: &Window, cx: &App) -> bool {
        let empty_search = |view: &MainView| {
            let search = &view.inputs.artifact_search;
            view.modal == Modal::Artifacts
                && search.focus_handle(cx).is_focused(window)
                && search.read(cx).value().is_empty()
        };
        self.undo_keys(window, cx)
            || empty_search(self)
            || self
                .focused_child()
                .is_some_and(|child| empty_search(child.read(cx)))
    }

    fn list_keys(&self, window: &Window, cx: &App) -> bool {
        !self.covered(cx)
            && window
                .context_stack()
                .last()
                .is_some_and(|context| context.contains("MainView"))
    }

    fn in_pane(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        run: impl FnOnce(&mut MainView, &mut Window, &mut Context<MainView>) -> bool,
    ) -> bool {
        match self.focused_child() {
            Some(child) => child.update(cx, |child, cx| run(child, window, cx)),
            None => run(self, window, cx),
        }
    }

    pub fn cursor_index(&self) -> Option<usize> {
        let cursor = self.cursor.as_ref()?;
        self.visible
            .iter()
            .position(|&i| &self.tasks[i].id == cursor)
    }

    fn cursor_row(&self) -> Option<usize> {
        match self.cursor_index() {
            Some(ix) => self
                .rows
                .iter()
                .position(|row| matches!(row, ListRow::Task { index, .. } if *index == ix)),
            None => self.cursor_folder().map(|(row, _)| row),
        }
    }

    fn row_id(&self, row: usize) -> Id {
        match self.rows[row] {
            ListRow::Task { index, .. } => self.tasks[self.visible[index]].id.clone(),
            ListRow::Folder { workspace, .. } => self.workspaces[workspace].id.clone(),
        }
    }

    fn reveal_cursor(&mut self, cx: &mut Context<Self>) {
        self.reload(cx);
        if let Some(row) = self.cursor_row() {
            self.list_scroll.scroll_to_item(row, ScrollStrategy::Top);
        }
    }

    fn targets(&self) -> Vec<Id> {
        let selected = self.selected_ids();
        if !selected.is_empty() {
            return selected;
        }
        if self.cursor_folder().is_some() {
            return Vec::new();
        }
        self.cursor_index()
            .map(|ix| self.tasks[self.visible[ix]].id.clone())
            .or_else(|| self.panel.clone())
            .into_iter()
            .collect()
    }

    fn move_cursor(&mut self, by: isize, extend: bool, cx: &mut Context<Self>) -> bool {
        if self.nav == Nav::Home || self.editing.is_some() {
            return false;
        }
        if extend {
            return self.extend_cursor(by, cx);
        }
        if self.rows.is_empty() {
            return false;
        }
        let last = self.rows.len() - 1;
        let to = match self.cursor_row() {
            _ if by == isize::MIN => 0,
            _ if by == isize::MAX => last,
            Some(at) => at.saturating_add_signed(by).min(last),
            None if by < 0 => last,
            None => 0,
        };
        let id = self.row_id(to);
        if matches!(self.rows[to], ListRow::Task { .. }) {
            self.select_anchor = Some(id.clone());
        }
        self.cursor = Some(id);
        self.list_scroll.scroll_to_item(to, ScrollStrategy::Top);
        cx.notify();
        true
    }

    fn extend_cursor(&mut self, by: isize, cx: &mut Context<Self>) -> bool {
        if self.visible.is_empty() {
            return false;
        }
        let last = self.visible.len() - 1;
        let beside = self.cursor_folder().map(|(row, _)| {
            let task = |row: &ListRow| match *row {
                ListRow::Task { index, .. } => Some(index),
                ListRow::Folder { .. } => None,
            };
            if by < 0 {
                self.rows[..row].iter().rev().find_map(task)
            } else {
                self.rows[row..].iter().find_map(task)
            }
        });
        let to = match (self.cursor_index(), beside) {
            (Some(at), _) => at.saturating_add_signed(by).min(last),
            (None, Some(Some(at))) => at,
            (None, Some(None)) => return true,
            (None, None) if by < 0 => last,
            (None, None) => 0,
        };
        let id = self.tasks[self.visible[to]].id.clone();
        let from = self
            .select_anchor
            .as_ref()
            .and_then(|anchor| {
                self.visible
                    .iter()
                    .position(|&i| &self.tasks[i].id == anchor)
            })
            .unwrap_or(to);
        self.selected = (from.min(to)..=from.max(to))
            .map(|ix| self.tasks[self.visible[ix]].id.clone())
            .collect();
        if self.select_anchor.is_none() {
            self.select_anchor = Some(id.clone());
        }
        self.cursor = Some(id);
        if let Some(row) = self.cursor_row() {
            self.list_scroll.scroll_to_item(row, ScrollStrategy::Top);
        }
        cx.notify();
        true
    }

    fn toggle_cursor(&mut self, cx: &mut Context<Self>) -> bool {
        if let Some(id) = self.cursor_folder().map(|(_, w)| w.id.clone()) {
            self.toggle_list_folder(&id, cx);
            return true;
        }
        let Some(ix) = self.cursor_index() else {
            return false;
        };
        let id = self.tasks[self.visible[ix]].id.clone();
        self.click_select(&id, false, cx);
        true
    }

    fn select_all(&mut self, cx: &mut Context<Self>) -> bool {
        if self.nav == Nav::Home || self.visible.is_empty() {
            return false;
        }
        self.selected = self
            .visible
            .iter()
            .map(|&i| self.tasks[i].id.clone())
            .collect();
        cx.notify();
        true
    }

    fn open_cursor(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if let Some(id) = self.cursor_folder().map(|(_, w)| w.id.clone()) {
            self.go_here(Nav::Workspace(id), cx);
            return true;
        }
        let Some(ix) = self.cursor_index() else {
            return false;
        };
        let id = self.tasks[self.visible[ix]].id.clone();
        self.open_panel(&id, window, cx);
        true
    }

    fn rename_task(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.editing.is_some() {
            return true;
        }
        let task = self
            .cursor_index()
            .map(|ix| self.tasks[self.visible[ix]].id.clone())
            .or_else(|| self.panel.clone());
        let Some(id) = task else {
            return false;
        };
        if self.panel.as_deref() != Some(id.as_str()) {
            self.open_panel(&id, window, cx);
        }
        self.start_editing(Editing::Title, window, cx);
        self.inputs
            .title
            .update(cx, |title, cx| title.select_all(window, cx));
        true
    }

    fn delete_targets(&mut self, cx: &mut Context<Self>) -> bool {
        let ids = self.targets();
        if ids.is_empty() {
            return false;
        }
        self.modal = Modal::DeleteTasks(ids);
        cx.notify();
        true
    }

    fn copy_links(&mut self, cx: &mut Context<Self>) -> bool {
        let ids = self.targets();
        if ids.is_empty() {
            let workspace = match (self.cursor_folder(), &self.nav) {
                (Some((_, ws)), _) => Some(ws.id.clone()),
                (None, Nav::Workspace(id)) => Some(id.clone()),
                (None, _) => None,
            };
            let Some(id) = workspace else {
                return false;
            };
            self.copy_workspace_link(&id, cx);
            return true;
        }
        let links: Vec<String> = ids
            .iter()
            .map(|id| malakt_core::tasklink::url(id))
            .collect();
        cx.write_to_clipboard(ClipboardItem::new_string(links.join("\n")));
        cx.notify();
        true
    }

    pub fn copy_task(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.selected.contains(id) {
            self.copy_links(cx);
            return;
        }
        cx.write_to_clipboard(ClipboardItem::new_string(malakt_core::tasklink::url(id)));
        cx.notify();
    }

    pub fn paste_here(&mut self, cx: &mut Context<Self>) {
        self.paste(cx);
    }

    fn duplicate_targets(&mut self, cx: &mut Context<Self>) -> bool {
        let ids = self.targets();
        if ids.is_empty() {
            return false;
        }
        if let Some(done) = self.act(Act::Duplicate { ids }, cx) {
            self.cursor = done.id;
            self.reveal_cursor(cx);
        }
        true
    }

    pub fn undo(&mut self, redo: bool, cx: &mut Context<Self>) -> bool {
        let result = self.db.update(cx, |db, cx| {
            let result = if redo {
                db.store.redo()
            } else {
                db.store.undo()
            };
            cx.notify();
            result
        });
        match result {
            Ok(false) => return false,
            Ok(true) => self.error = None,
            Err(error) => {
                let what = if redo {
                    say!("やり直せませんでした")
                } else {
                    say!("元に戻せませんでした")
                };
                self.error = Some(format!("{what}: {error}").into());
            }
        }
        cx.notify();
        true
    }

    pub fn ask_undo(&mut self, redo: bool, cx: &mut Context<Self>) -> bool {
        let asked = self.db.update(cx, |db, _| db.store.ask_undo(redo));
        match asked {
            Ok(None) => return false,
            Ok(Some(ask)) => {
                if !matches!(self.modal, Modal::ConfirmUndo(..)) {
                    self.undo_over_artifacts = self.modal == Modal::Artifacts;
                }
                self.modal = Modal::ConfirmUndo(redo, ask);
            }
            Err(error) => {
                let what = if redo {
                    say!("やり直せませんでした")
                } else {
                    say!("元に戻せませんでした")
                };
                self.error = Some(format!("{what}: {error}").into());
            }
        }
        cx.notify();
        true
    }

    pub fn confirm_undo(&mut self, cx: &mut Context<Self>) {
        let Modal::ConfirmUndo(redo, shown) = self.modal.clone() else {
            return;
        };
        let now = self.db.update(cx, |db, _| db.store.ask_undo(redo));
        match now {
            Ok(Some(ask)) if ask.step != shown.step => {
                self.modal = Modal::ConfirmUndo(redo, ask);
                cx.notify();
            }
            _ => {
                self.close_modal(cx);
                self.undo(redo, cx);
                cx.notify();
            }
        }
    }

    fn paste(&mut self, cx: &mut Context<Self>) -> bool {
        if self.nav == Nav::Home {
            return false;
        }
        let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) else {
            return false;
        };
        let lines: Vec<&str> = text
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .collect();
        if lines.is_empty() {
            return false;
        }
        if lines.len() > PASTE_MAX {
            self.error = Some(
                say!(
                    "貼り付けられるのは {max} 行までです（クリップボードは {n} 行）。",
                    max = PASTE_MAX,
                    n = lines.len()
                )
                .into(),
            );
            cx.notify();
            return true;
        }
        let act = Act::Paste {
            scope: self.add_scope(),
            lines: lines.into_iter().map(str::to_owned).collect(),
        };
        if let Some(done) = self.act(act, cx) {
            self.query.tab = done.tab.unwrap_or(malakt_core::view::Tab::Open);
            self.cursor = done.id;
            self.reveal_cursor(cx);
        }
        true
    }

    fn find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.nav == Nav::Home {
            self.go_here(Nav::All, cx);
        }
        self.inputs
            .search
            .update(cx, |search, cx| search.focus(window, cx));
        cx.notify();
    }
}
