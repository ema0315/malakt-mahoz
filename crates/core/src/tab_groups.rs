use malakt_words::say;
use serde::{Deserialize, Serialize};

pub use crate::WORKSPACE_COLORS as COLORS;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TabGroup<T = u64> {
    pub id: u64,
    pub name: String,
    pub color: String,
    pub collapsed: bool,
    pub tabs: Vec<T>,
}

pub fn color_name(color: &str) -> &'static str {
    match color {
        "red" => say!("赤"),
        "orange" => say!("オレンジ"),
        "yellow" => say!("黄"),
        "green" => say!("緑"),
        "teal" => say!("青緑"),
        "blue" => say!("青"),
        "purple" => say!("紫"),
        "pink" => say!("ピンク"),
        _ => say!("灰"),
    }
}

pub fn of<'a, T: PartialEq>(groups: &'a [TabGroup<T>], tab: &T) -> Option<&'a TabGroup<T>> {
    groups.iter().find(|group| group.tabs.contains(tab))
}

pub fn named<'a, T>(groups: &'a [TabGroup<T>], name: &str) -> Option<&'a TabGroup<T>> {
    let name = name.trim();
    groups.iter().find(|group| group.name == name)
}

pub fn gathered<T: PartialEq + Clone>(groups: &[TabGroup<T>], ids: Vec<T>) -> Vec<T> {
    if groups.is_empty() {
        return ids;
    }
    let mut out: Vec<T> = Vec::with_capacity(ids.len());
    for id in &ids {
        if out.contains(id) {
            continue;
        }
        match of(groups, id) {
            Some(group) => out.extend(ids.iter().filter(|m| group.tabs.contains(m)).cloned()),
            None => out.push(id.clone()),
        }
    }
    out
}

fn next_color<T>(groups: &[TabGroup<T>]) -> String {
    let used = |color: &&str| groups.iter().any(|group| group.color == *color);
    COLORS
        .iter()
        .find(|color| !used(color))
        .copied()
        .unwrap_or(COLORS[groups.len() % COLORS.len()])
        .to_owned()
}

fn default_name<T>(groups: &[TabGroup<T>]) -> String {
    (1..)
        .map(|n| say!("グループ {n}", n))
        .find(|name| named(groups, name).is_none())
        .unwrap_or_default()
}

pub fn leave<T: PartialEq>(groups: &mut Vec<TabGroup<T>>, tabs: &[T]) {
    for group in groups.iter_mut() {
        group.tabs.retain(|tab| !tabs.contains(tab));
    }
    groups.retain(|group| !group.tabs.is_empty());
}

pub fn join<T: PartialEq + Clone>(
    groups: &mut Vec<TabGroup<T>>,
    tabs: &[T],
    id: u64,
    active: Option<&T>,
) {
    for group in groups.iter_mut().filter(|group| group.id != id) {
        group.tabs.retain(|tab| !tabs.contains(tab));
    }
    if let Some(group) = groups.iter_mut().find(|group| group.id == id) {
        for tab in tabs {
            if !group.tabs.contains(tab) {
                group.tabs.push(tab.clone());
            }
        }
        if active.is_some_and(|active| tabs.contains(active)) {
            group.collapsed = false;
        }
    }
    groups.retain(|group| !group.tabs.is_empty());
}

pub fn gather<T: PartialEq + Clone>(
    groups: &mut Vec<TabGroup<T>>,
    next: u64,
    tabs: &[T],
    name: Option<&str>,
    active: Option<&T>,
) -> u64 {
    let name = name.map(str::trim).filter(|name| !name.is_empty());
    let id = match name.and_then(|name| named(groups, name)) {
        Some(group) => group.id,
        None => {
            let group = TabGroup {
                id: next,
                name: name.map_or_else(|| default_name(groups), str::to_owned),
                color: next_color(groups),
                collapsed: false,
                tabs: Vec::new(),
            };
            groups.push(group);
            next
        }
    };
    join(groups, tabs, id, active);
    id
}

pub fn rename<T>(groups: &mut [TabGroup<T>], id: u64, name: &str) {
    let name = name.trim();
    if name.is_empty() {
        return;
    }
    if let Some(group) = groups.iter_mut().find(|group| group.id == id) {
        group.name = name.to_owned();
    }
}

pub fn paint<T>(groups: &mut [TabGroup<T>], id: u64, color: &str) {
    if !COLORS.contains(&color) {
        return;
    }
    if let Some(group) = groups.iter_mut().find(|group| group.id == id) {
        group.color = color.to_owned();
    }
}

pub fn fold<T>(groups: &mut [TabGroup<T>], id: u64, collapsed: bool) {
    if let Some(group) = groups.iter_mut().find(|group| group.id == id) {
        group.collapsed = collapsed;
    }
}

pub fn unfold_around<T: PartialEq>(groups: &mut [TabGroup<T>], tab: &T) {
    if let Some(group) = groups.iter_mut().find(|group| group.tabs.contains(tab)) {
        group.collapsed = false;
    }
}

pub fn beside<T: PartialEq + Clone>(groups: &[TabGroup<T>], order: &[T], id: u64) -> Option<T> {
    let inside = &groups.iter().find(|group| group.id == id)?.tabs;
    let from = order
        .iter()
        .position(|tab| inside.contains(tab))
        .unwrap_or(0);
    let outside =
        |tab: &&T| !inside.contains(tab) && !of(groups, tab).is_some_and(|group| group.collapsed);
    order[from..]
        .iter()
        .find(outside)
        .or_else(|| order[..from].iter().rev().find(outside))
        .cloned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn made() -> Vec<TabGroup<&'static str>> {
        let mut groups = Vec::new();
        gather(&mut groups, 1, &["q7", "k9"], None, None);
        gather(&mut groups, 2, &["w3"], Some(" m4x "), None);
        groups
    }

    #[test]
    fn a_new_group_gets_a_free_name_and_color_and_keeps_its_tabs_together() {
        let mut groups = made();
        assert_eq!(gather(&mut groups, 3, &["z8"], None, None), 3);
        let shown: Vec<_> = groups
            .iter()
            .map(|g| (g.name.as_str(), g.color.as_str()))
            .collect();
        assert_eq!(
            shown,
            [
                ("グループ 1", "red"),
                ("m4x", "orange"),
                ("グループ 2", "yellow")
            ]
        );
        let order = gathered(&groups, vec!["q7", "w3", "k9", "b2"]);
        assert_eq!(order, ["q7", "k9", "w3", "b2"]);
        assert_eq!(gathered(&[], vec!["w3", "q7"]), ["w3", "q7"]);
    }

    #[test]
    fn a_known_name_adds_to_that_group() {
        let mut groups = made();
        assert_eq!(gather(&mut groups, 9, &["q7"], Some("m4x"), None), 2);
        assert_eq!(named(&groups, "m4x").unwrap().tabs, ["w3", "q7"]);
        assert_eq!(of(&groups, &"k9").unwrap().tabs, ["k9"]);
    }

    #[test]
    fn a_tab_moves_between_groups_and_an_empty_group_goes_away() {
        let mut groups = made();
        fold(&mut groups, 1, true);
        join(&mut groups, &["w3"], 1, Some(&"w3"));
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].tabs, ["q7", "k9", "w3"]);
        assert!(!groups[0].collapsed);
        leave(&mut groups, &["q7", "k9", "w3"]);
        assert!(groups.is_empty());
    }

    #[test]
    fn a_group_is_renamed_painted_and_folded() {
        let mut groups = made();
        rename(&mut groups, 1, " p5 ");
        paint(&mut groups, 1, "teal");
        fold(&mut groups, 1, true);
        assert_eq!(
            (groups[0].name.as_str(), groups[0].color.as_str()),
            ("p5", "teal")
        );
        assert!(groups[0].collapsed);
        unfold_around(&mut groups, &"k9");
        assert!(!groups[0].collapsed);
        assert_eq!(color_name("teal"), "青緑");
    }

    #[test]
    fn folding_moves_to_the_nearest_tab_outside() {
        let groups = made();
        assert_eq!(beside(&groups, &["b2", "q7", "k9", "w3"], 1), Some("w3"));
        assert_eq!(beside(&groups, &["b2", "q7", "k9"], 1), Some("b2"));
        assert_eq!(beside(&groups, &["q7", "k9"], 1), None);
    }

    #[test]
    fn a_yellow_group_is_called_yellow() {
        assert_eq!(color_name("yellow"), "黄");
    }
}
