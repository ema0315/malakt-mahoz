use gpui_kit::*;
use serde::{Deserialize, Serialize};

use super::{mirror::Cmd, Terms};

pub use malakt_core::WORKSPACE_COLORS as COLORS;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TabGroup {
    pub id: u64,
    pub name: String,
    pub color: String,
    pub collapsed: bool,
    pub tabs: Vec<u64>,
}

pub fn color_name(color: &str) -> &'static str {
    match color {
        "red" => "赤",
        "orange" => "オレンジ",
        "yellow" => "黄",
        "green" => "緑",
        "teal" => "青緑",
        "blue" => "青",
        "purple" => "紫",
        "pink" => "ピンク",
        _ => "灰",
    }
}

impl Terms {
    pub fn group(&self, id: u64) -> Option<&TabGroup> {
        self.groups.iter().find(|group| group.id == id)
    }

    pub fn group_of(&self, tab: u64) -> Option<&TabGroup> {
        self.groups.iter().find(|group| group.tabs.contains(&tab))
    }

    pub fn group_named(&self, name: &str) -> Option<&TabGroup> {
        let name = name.trim();
        self.groups.iter().find(|group| group.name == name)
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
        if self.groups.is_empty() {
            return ids;
        }
        let mut out: Vec<u64> = Vec::with_capacity(ids.len());
        for id in &ids {
            if out.contains(id) {
                continue;
            }
            match self.group_of(*id) {
                Some(group) => out.extend(ids.iter().filter(|m| group.tabs.contains(m))),
                None => out.push(*id),
            }
        }
        out
    }

    fn holds(&self, tab: u64) -> bool {
        self.tab(tab).is_some() || self.page(tab).is_some_and(|page| !page.popup)
    }

    fn next_color(&self) -> String {
        let used = |color: &&str| self.groups.iter().any(|group| group.color == *color);
        COLORS
            .iter()
            .find(|color| !used(color))
            .copied()
            .unwrap_or(COLORS[self.groups.len() % COLORS.len()])
            .to_owned()
    }

    fn default_group_name(&self) -> String {
        (1..)
            .map(|n| format!("グループ {n}"))
            .find(|name| self.group_named(name).is_none())
            .unwrap_or_default()
    }

    fn take_from_groups(&mut self, tabs: &[u64]) {
        for group in &mut self.groups {
            group.tabs.retain(|tab| !tabs.contains(tab));
        }
        self.groups.retain(|group| !group.tabs.is_empty());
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
        let name = name
            .map(|name| name.trim().to_owned())
            .filter(|name| !name.is_empty());
        let id = match name.as_deref().and_then(|name| self.group_named(name)) {
            Some(group) => group.id,
            None => {
                let id = self.next;
                self.next += 1;
                let group = TabGroup {
                    id,
                    name: name.unwrap_or_else(|| self.default_group_name()),
                    color: self.next_color(),
                    collapsed: false,
                    tabs: Vec::new(),
                };
                self.groups.push(group);
                id
            }
        };
        self.put_in_group(&tabs, id);
        self.groups_changed(cx);
        Some(id)
    }

    fn put_in_group(&mut self, tabs: &[u64], id: u64) {
        for group in &mut self.groups {
            if group.id != id {
                group.tabs.retain(|tab| !tabs.contains(tab));
            }
        }
        let active = self.active;
        if let Some(group) = self.groups.iter_mut().find(|group| group.id == id) {
            for tab in tabs {
                if !group.tabs.contains(tab) {
                    group.tabs.push(*tab);
                }
            }
            if active.is_some_and(|active| tabs.contains(&active)) {
                group.collapsed = false;
            }
        }
        self.groups.retain(|group| !group.tabs.is_empty());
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
        self.put_in_group(&tabs, group);
        self.groups_changed(cx);
    }

    pub fn ungroup_tabs(&mut self, tabs: Vec<u64>, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || Cmd::UngroupTabs { tabs: tabs.clone() }) {
            return;
        }
        self.take_from_groups(&tabs);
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
        let name = name.trim().to_owned();
        if name.is_empty() {
            return;
        }
        if let Some(have) = self.groups.iter_mut().find(|have| have.id == group) {
            have.name = name;
        }
        self.groups_changed(cx);
    }

    pub fn set_group_color(&mut self, group: u64, color: String, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || Cmd::SetGroupColor {
            group,
            color: color.clone(),
        }) {
            return;
        }
        if !COLORS.contains(&color.as_str()) {
            return;
        }
        if let Some(have) = self.groups.iter_mut().find(|have| have.id == group) {
            have.color = color;
        }
        self.groups_changed(cx);
    }

    pub fn set_group_collapsed(&mut self, group: u64, collapsed: bool, cx: &mut Context<Self>) {
        if self.ask_owner(cx, || Cmd::SetGroupCollapsed { group, collapsed }) {
            return;
        }
        let Some(at) = self.groups.iter().position(|have| have.id == group) else {
            return;
        };
        self.groups[at].collapsed = collapsed;
        let inside = self.groups[at].tabs.clone();
        if collapsed && self.active.is_some_and(|active| inside.contains(&active)) {
            let order = self.order();
            let from = order.iter().position(|id| inside.contains(id)).unwrap_or(0);
            let outside = |id: &&u64| !inside.contains(id) && !self.in_collapsed_group(**id);
            let next = order[from..]
                .iter()
                .find(outside)
                .or_else(|| order[..from].iter().rev().find(outside))
                .copied();
            match next {
                Some(next) => self.activate(Some(next), cx),
                None if self.ai_shown => self.activate(None, cx),
                None => {}
            }
        }
        self.groups_changed(cx);
    }

    pub(crate) fn open_group(&mut self, tab: u64) {
        if let Some(group) = self
            .groups
            .iter_mut()
            .find(|group| group.tabs.contains(&tab))
        {
            group.collapsed = false;
        }
    }

    pub(crate) fn forget_in_groups(&mut self, tab: u64) {
        self.take_from_groups(&[tab]);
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
                        .ok_or("タブグループを作れませんでした")?
                }
            };
            if let Some(color) = text_arg(args, "color") {
                terms.update(cx, |terms, cx| {
                    terms.set_group_color(id, color.to_owned(), cx)
                });
            }
            found(id, cx).ok_or_else(|| "タブグループを作れませんでした".into())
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
        "list" => "タブグループの一覧を取得".into(),
        "group" if name.is_empty() => "タブをグループにまとめる".into(),
        "group" => format!("タブをグループにまとめる: {name}"),
        "ungroup" => "タブグループを解除".into(),
        "close" if name.is_empty() => "タブグループを閉じる".into(),
        "close" => format!("タブグループを閉じる: {name}"),
        "rename" => format!("タブグループの名前を変更: {name}"),
        "color" => "タブグループの色を変更".into(),
        "collapse" => "タブグループを畳む".into(),
        "expand" => "タブグループを開く".into(),
        _ => "タブグループを操作".into(),
    }
}
