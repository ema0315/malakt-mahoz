use gpui_kit::*;
use malakt_words::say;

use super::{mirror::Cmd, Terms};

pub use malakt_core::tab_groups::{self, color_name, TabGroup, COLORS};

impl Terms {
    pub fn group(&self, id: u64) -> Option<&TabGroup> {
        self.groups.iter().find(|group| group.id == id)
    }

    pub fn group_of(&self, tab: u64) -> Option<&TabGroup> {
        tab_groups::of(&self.groups, &tab)
    }

    pub fn group_named(&self, name: &str) -> Option<&TabGroup> {
        tab_groups::named(&self.groups, name)
    }

    pub fn group_shown(&self, id: u64) -> Vec<u64> {
        let Some(group) = self.group(id) else {
            return Vec::new();
        };
        self.order()
            .into_iter()
            .filter(|tab| group.tabs.contains(tab))
            .collect()
    }

    pub fn in_collapsed_group(&self, tab: u64) -> bool {
        self.group_of(tab).is_some_and(|group| group.collapsed)
    }

    pub(crate) fn grouped(&self, ids: Vec<u64>) -> Vec<u64> {
        tab_groups::gathered(&self.groups, ids)
    }

    pub(super) fn holds(&self, tab: u64) -> bool {
        self.tab(tab).is_some() || self.page(tab).is_some_and(|page| !page.popup)
    }

    fn groups_changed(&mut self, cx: &mut Context<Self>) {
        self.save_pages(cx);
        cx.notify();
    }

    pub fn group_tabs(
        &mut self,
        tabs: Vec<u64>,
        name: Option<String>,
        cx: &mut Context<Self>,
    ) -> Option<u64> {
        if self.ask_owner(cx, || Cmd::GroupTabs {
            tabs: tabs.clone(),
            name: name.clone(),
        }) {
            return None;
        }
        let tabs: Vec<u64> = tabs.into_iter().filter(|tab| self.holds(*tab)).collect();
        if tabs.is_empty() {
            return None;
        }
        let id = tab_groups::gather(
            &mut self.groups,
            self.next,
            &tabs,
            name.as_deref(),
            self.active.as_ref(),
        );
        if id == self.next {
            self.take_id(cx);
        }
        self.groups_changed(cx);
        Some(id)
    }

    pub fn move_to_group(&mut self, tabs: Vec<u64>, group: u64, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || Cmd::MoveToGroup {
            tabs: tabs.clone(),
            group,
        }) {
            return;
        }
        let tabs: Vec<u64> = tabs.into_iter().filter(|tab| self.holds(*tab)).collect();
        if tabs.is_empty() || self.group(group).is_none() {
            return;
        }
        tab_groups::join(&mut self.groups, &tabs, group, self.active.as_ref());
        self.groups_changed(cx);
    }

    pub fn ungroup_tabs(&mut self, tabs: Vec<u64>, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || Cmd::UngroupTabs { tabs: tabs.clone() }) {
            return;
        }
        tab_groups::leave(&mut self.groups, &tabs);
        self.groups_changed(cx);
    }

    pub fn ungroup(&mut self, group: u64, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || Cmd::Ungroup { group }) {
            return;
        }
        self.groups.retain(|have| have.id != group);
        self.groups_changed(cx);
    }

    pub fn close_group(&mut self, group: u64, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || Cmd::CloseGroup { group }) {
            return;
        }
        let Some(at) = self.groups.iter().position(|have| have.id == group) else {
            return;
        };
        let tabs = self.groups.remove(at).tabs;
        for tab in tabs {
            self.close(tab, cx);
        }
        self.groups_changed(cx);
    }

    pub fn rename_group(&mut self, group: u64, name: String, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || Cmd::RenameGroup {
            group,
            name: name.clone(),
        }) {
            return;
        }
        tab_groups::rename(&mut self.groups, group, &name);
        self.groups_changed(cx);
    }

    pub fn set_group_color(&mut self, group: u64, color: String, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || Cmd::SetGroupColor {
            group,
            color: color.clone(),
        }) {
            return;
        }
        tab_groups::paint(&mut self.groups, group, &color);
        self.groups_changed(cx);
    }

    pub fn set_group_collapsed(&mut self, group: u64, collapsed: bool, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || Cmd::SetGroupCollapsed { group, collapsed }) {
            return;
        }
        let Some(at) = self.groups.iter().position(|have| have.id == group) else {
            return;
        };
        tab_groups::fold(&mut self.groups, group, collapsed);
        let inside = &self.groups[at].tabs;
        if collapsed && self.active.is_some_and(|active| inside.contains(&active)) {
            let next = tab_groups::beside(&self.groups, &self.order(), group);
            match next {
                Some(next) => self.activate(Some(next), cx),
                None if self.ai_shown => self.activate(None, cx),
                None => {}
            }
        }
        self.groups_changed(cx);
    }

    pub(crate) fn open_group(&mut self, tab: u64) {
        tab_groups::unfold_around(&mut self.groups, &tab);
    }

    pub(crate) fn forget_in_groups(&mut self, tab: u64) {
        tab_groups::leave(&mut self.groups, &[tab]);
    }
}

pub const TOOL: &str = "tab_groups";

fn tab_list(args: &serde_json::Value) -> Result<Vec<u64>, String> {
    match args.get("tabs") {
        None | Some(serde_json::Value::Null) => Ok(Vec::new()),
        Some(serde_json::Value::Array(items)) => items
            .iter()
            .map(|v| {
                v.as_u64()
                    .ok_or_else(|| format!("tabs の値が正しくありません: {v}"))
            })
            .collect(),
        Some(v) => Err(format!("tabs はタブの番号の配列です: {v}")),
    }
}

fn text_arg<'a>(args: &'a serde_json::Value, key: &str) -> Option<&'a str> {
    args.get(key)
        .and_then(serde_json::Value::as_str)
        .map(str::trim)
        .filter(|text| !text.is_empty())
}

impl Terms {
    fn group_json(&self, group: &TabGroup) -> serde_json::Value {
        let tabs: Vec<serde_json::Value> = group
            .tabs
            .iter()
            .filter_map(|id| {
                let (kind, title) = match (self.tab(*id), self.page(*id)) {
                    (Some(tab), _) => ("terminal", tab.label().to_string()),
                    (None, Some(page)) => ("browser", page.label().to_string()),
                    (None, None) => return None,
                };
                Some(serde_json::json!({
                    "tab": id,
                    "kind": kind,
                    "title": title,
                    "background": self.hidden.contains(id),
                }))
            })
            .collect();
        serde_json::json!({
            "group": group.id,
            "name": group.name,
            "color": group.color,
            "collapsed": group.collapsed,
            "tabs": tabs,
        })
    }

    fn tool_group(&self, args: &serde_json::Value) -> Result<u64, String> {
        if let Some(id) = args.get("group").and_then(serde_json::Value::as_u64) {
            return self
                .group(id)
                .map(|group| group.id)
                .ok_or_else(|| format!("タブグループ {id} はありません"));
        }
        let name = text_arg(args, "name").ok_or("group か name でタブグループを選んでください")?;
        self.group_named(name)
            .map(|group| group.id)
            .ok_or_else(|| format!("タブグループ「{name}」はありません"))
    }
}

pub fn run_tool(args: &serde_json::Value, cx: &mut App) -> Result<serde_json::Value, String> {
    use serde_json::json;
    let action = text_arg(args, "action").ok_or("action が必要です")?;
    let terms = super::shared(cx);
    let tabs = tab_list(args)?;
    let found = |id: u64, cx: &App| {
        let terms = terms.read(cx);
        terms.group(id).map(|group| terms.group_json(group))
    };
    match action {
        "list" => {
            let terms = terms.read(cx);
            let groups: Vec<serde_json::Value> = terms
                .groups
                .iter()
                .map(|group| terms.group_json(group))
                .collect();
            Ok(json!({"groups": groups}))
        }
        "group" => {
            if tabs.is_empty() {
                return Err("tabs にまとめるタブの番号を渡してください".into());
            }
            if let Some(missing) = tabs.iter().find(|id| !terms.read(cx).holds(**id)) {
                return Err(format!("タブ {missing} はありません"));
            }
            let id = match args.get("group").and_then(serde_json::Value::as_u64) {
                Some(group) => {
                    if terms.read(cx).group(group).is_none() {
                        return Err(format!("タブグループ {group} はありません"));
                    }
                    terms.update(cx, |terms, cx| terms.move_to_group(tabs, group, cx));
                    group
                }
                None => {
                    let name = text_arg(args, "name").map(str::to_owned);
                    terms
                        .update(cx, |terms, cx| terms.group_tabs(tabs, name, cx))
                        .ok_or(say!("タブグループを作れませんでした"))?
                }
            };
            if let Some(color) = text_arg(args, "color") {
                terms.update(cx, |terms, cx| {
                    terms.set_group_color(id, color.to_owned(), cx)
                });
            }
            found(id, cx).ok_or_else(|| say!("タブグループを作れませんでした").into())
        }
        "ungroup" => {
            if !tabs.is_empty() {
                terms.update(cx, |terms, cx| terms.ungroup_tabs(tabs.clone(), cx));
                return Ok(json!({"ungrouped_tabs": tabs}));
            }
            let id = terms.read(cx).tool_group(args)?;
            terms.update(cx, |terms, cx| terms.ungroup(id, cx));
            Ok(json!({"ungrouped": id}))
        }
        "close" => {
            let id = terms.read(cx).tool_group(args)?;
            let closed = terms.read(cx).group(id).map(|g| g.tabs.clone());
            terms.update(cx, |terms, cx| terms.close_group(id, cx));
            Ok(json!({"closed": id, "tabs": closed.unwrap_or_default()}))
        }
        "rename" => {
            let id = match args.get("group").and_then(serde_json::Value::as_u64) {
                Some(id) => terms
                    .read(cx)
                    .group(id)
                    .map(|group| group.id)
                    .ok_or_else(|| format!("タブグループ {id} はありません"))?,
                None => return Err("group で名前を変えるタブグループを選んでください".into()),
            };
            let name = text_arg(args, "name").ok_or("name に新しい名前を渡してください")?;
            terms.update(cx, |terms, cx| terms.rename_group(id, name.to_owned(), cx));
            found(id, cx).ok_or_else(|| format!("タブグループ {id} はありません"))
        }
        "color" => {
            let id = terms.read(cx).tool_group(args)?;
            let color = text_arg(args, "color").ok_or("color が必要です")?;
            if !COLORS.contains(&color) {
                return Err(format!(
                    "color は {} のどれかです: {color}",
                    COLORS.join(" / ")
                ));
            }
            terms.update(cx, |terms, cx| {
                terms.set_group_color(id, color.to_owned(), cx)
            });
            found(id, cx).ok_or_else(|| format!("タブグループ {id} はありません"))
        }
        "collapse" | "expand" => {
            let id = terms.read(cx).tool_group(args)?;
            let collapsed = action == "collapse";
            terms.update(cx, |terms, cx| terms.set_group_collapsed(id, collapsed, cx));
            found(id, cx).ok_or_else(|| format!("タブグループ {id} はありません"))
        }
        other => Err(format!("action が正しくありません: {other}")),
    }
}

pub fn summary(args: &serde_json::Value) -> String {
    let name = text_arg(args, "name").unwrap_or_default();
    match text_arg(args, "action").unwrap_or_default() {
        "list" => say!("タブグループの一覧を取得").into(),
        "group" if name.is_empty() => say!("タブをグループにまとめる").into(),
        "group" => say!("タブをグループにまとめる: {name}", name),
        "ungroup" => say!("タブグループを解除").into(),
        "close" if name.is_empty() => say!("タブグループを閉じる").into(),
        "close" => say!("タブグループを閉じる: {name}", name),
        "rename" => say!("タブグループの名前を変更: {name}", name),
        "color" => say!("タブグループの色を変更").into(),
        "collapse" => say!("タブグループを畳む").into(),
        "expand" => say!("タブグループを開く").into(),
        _ => say!("タブグループを操作").into(),
    }
}
