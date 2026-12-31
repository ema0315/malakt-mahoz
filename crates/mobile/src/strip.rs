use malakt_core::{
    palette,
    tab_groups::{self as groups, color_name, TabGroup, COLORS},
};
use malakt_words::say;
use serde::Deserialize;
use serde_json::{json, Value};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Do {
    TabMenu,
    GroupMenu,
    Tidy,
    New,
    Join,
    Leave,
    Rename,
    Paint,
    Fold,
    Ungroup,
    Close,
}

#[derive(Debug, Deserialize)]
pub(crate) struct Strip {
    strip: Do,
    groups: Vec<TabGroup<String>>,
    order: Vec<String>,
    active: String,
    #[serde(default)]
    tab: String,
    #[serde(default)]
    group: u64,
    #[serde(default)]
    name: String,
    #[serde(default)]
    color: String,
}

#[derive(Debug, Deserialize)]
struct Held {
    id: String,
    #[serde(default)]
    tab: u64,
    #[serde(default)]
    led: bool,
    #[serde(default)]
    spare: bool,
}

#[derive(Debug, Default, Deserialize)]
struct OfPc {
    #[serde(default)]
    tabs: Vec<Value>,
    #[serde(default)]
    behind: Vec<Value>,
    #[serde(default)]
    groups: Vec<TabGroup<u64>>,
    active: Option<u64>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Follow {
    follow: OfPc,
    panes: Vec<Held>,
    active: String,
    told: Option<u64>,
    busy: bool,
}

impl Follow {
    pub fn run(self) -> Value {
        let Self {
            follow: pc,
            panes,
            active,
            told,
            busy,
        } = self;
        let name = |tab: u64| {
            let held = panes.iter().find(|pane| pane.tab == tab);
            held.map_or_else(|| format!("tab:{tab}"), |pane| pane.id.clone())
        };
        let tabs: Vec<u64> = pc
            .tabs
            .iter()
            .filter_map(|row| row["tab"].as_u64())
            .collect();
        let mut shown: Vec<Value> = pc
            .tabs
            .iter()
            .zip(&tabs)
            .map(|(row, tab)| json!({"id": name(*tab), "row": row}))
            .collect();
        let own = panes.iter().filter(|pane| {
            !tabs.contains(&pane.tab) && !pane.led && (!pane.spare || tabs.is_empty())
        });
        shown.extend(own.map(|pane| json!({ "id": pane.id })));
        let has = |id: &str| shown.iter().any(|pane| pane["id"] == id);
        let moved = pc.active != told && !busy;
        let theirs = pc.active.filter(|tab| tabs.contains(tab)).map(name);
        let beside = || {
            let at = panes.iter().position(|pane| pane.id == active)?;
            let (before, after) = panes.split_at(at);
            let near = after.iter().chain(before.iter().rev());
            near.map(|pane| &pane.id).find(|id| has(id)).cloned()
        };
        let active = match theirs {
            Some(theirs) if moved || !has(&active) => theirs,
            _ if has(&active) => active.clone(),
            _ => beside()
                .or_else(|| shown.first()?["id"].as_str().map(str::to_owned))
                .unwrap_or_default(),
        };
        let groups: Vec<TabGroup<String>> = pc
            .groups
            .into_iter()
            .map(|group| TabGroup {
                id: group.id,
                name: group.name,
                color: group.color,
                collapsed: group.collapsed,
                tabs: group.tabs.into_iter().map(name).collect(),
            })
            .collect();
        json!({
            "panes": shown, "active": active, "told": pc.active,
            "groups": self::shown(&groups), "behind": pc.behind,
        })
    }
}

fn line() -> Value {
    json!({"kind":"line"})
}

impl Strip {
    fn tab_menu(&self) -> Value {
        let tab = &self.tab;
        let mine = groups::of(&self.groups, tab).map(|group| group.id);
        let mut items = vec![json!({
            "name":say!("新しいグループに追加"),"icon":"folder-plus","set":{"strip":"new","tab":tab}
        })];
        let others: Vec<Value> = self
            .groups
            .iter()
            .filter(|group| Some(group.id) != mine)
            .map(|group| {
                json!({
                    "name":group.name,"icon":"circle","tint":palette::tint(&group.color),
                    "set":{"strip":"join","tab":tab,"group":group.id}
                })
            })
            .collect();
        if !others.is_empty() {
            items.push(json!({"name":say!("グループに追加"),"icon":"group","menu":others}));
        }
        if mine.is_some() {
            items.push(json!({
                "name":say!("グループから外す"),"icon":"folder-minus","set":{"strip":"leave","tab":tab}
            }));
        }
        json!({"items":items})
    }

    fn group_menu(&self) -> Value {
        let id = self.group;
        let Some(group) = self.groups.iter().find(|group| group.id == id) else {
            return json!({"items":[]});
        };
        let colors: Vec<Value> = COLORS
            .iter()
            .map(|color| {
                json!({
                    "name":color_name(color),"icon":"circle","tint":palette::tint(color),
                    "checked":group.color == *color,
                    "set":{"strip":"paint","group":id,"color":color}
                })
            })
            .collect();
        let (fold, icon) = match group.collapsed {
            true => (say!("開く"; "group"), "chevrons-up-down"),
            false => (say!("畳む"), "chevrons-down-up"),
        };
        json!({"items":[
            {"name":say!("名前を変更"),"icon":"pencil","set":{"name":id}},
            {"name":say!("色"),"icon":"palette","menu":colors},
            line(),
            {"name":fold,"icon":icon,"set":{"strip":"fold","group":id}},
            {"name":say!("グループを解除"),"icon":"ungroup","set":{"strip":"ungroup","group":id}},
            {"name":say!("グループを閉じる"),"icon":"x","set":{"strip":"close","group":id}},
        ]})
    }

    pub fn run(self) -> Value {
        match self.strip {
            Do::TabMenu => return self.tab_menu(),
            Do::GroupMenu => return self.group_menu(),
            _ => {}
        }
        let Strip {
            strip,
            mut groups,
            order,
            mut active,
            tab,
            group,
            name,
            color,
        } = self;
        for group in &mut groups {
            group.tabs.retain(|tab| order.contains(tab));
        }
        groups.retain(|group| !group.tabs.is_empty());
        let mut made = None;
        let mut closed = Vec::new();
        match strip {
            Do::New => {
                let next = groups.iter().map(|group| group.id).max().unwrap_or(0) + 1;
                made = Some(groups::gather(
                    &mut groups,
                    next,
                    &[tab],
                    None,
                    Some(&active),
                ));
            }
            Do::Join if groups.iter().any(|have| have.id == group) => {
                groups::join(&mut groups, &[tab], group, Some(&active));
            }
            Do::Leave => groups::leave(&mut groups, &[tab]),
            Do::Rename => groups::rename(&mut groups, group, &name),
            Do::Paint => groups::paint(&mut groups, group, &color),
            Do::Ungroup => groups.retain(|have| have.id != group),
            Do::Close => {
                if let Some(at) = groups.iter().position(|have| have.id == group) {
                    let next = groups::beside(&groups, &order, group);
                    closed = groups.remove(at).tabs;
                    if closed.contains(&active) {
                        let left = order.iter().find(|tab| !closed.contains(tab));
                        if let Some(next) = next.or_else(|| left.cloned()) {
                            active = next;
                            groups::unfold_around(&mut groups, &active);
                        }
                    }
                }
            }
            Do::Fold => {
                let on = groups.iter().any(|g| g.id == group && !g.collapsed);
                let inside = groups::of(&groups, &active).is_some_and(|g| g.id == group);
                if on && inside {
                    match groups::beside(&groups, &order, group) {
                        Some(next) => {
                            active = next;
                            groups::fold(&mut groups, group, true);
                        }
                        None => {
                            return json!({"groups":shown(&groups),"order":order,"active":active,"closed":[]})
                        }
                    }
                } else {
                    groups::fold(&mut groups, group, on);
                }
            }
            _ => groups::unfold_around(&mut groups, &active),
        }
        let order = groups::gathered(&groups, order);
        json!({
            "groups":shown(&groups),"order":order,"active":active,"closed":closed,"made":made
        })
    }
}

fn shown(groups: &[TabGroup<String>]) -> Vec<Value> {
    groups
        .iter()
        .map(|group| {
            let mut row = json!(group);
            row["tint"] = json!(palette::tint(&group.color));
            row
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ask(what: Value, groups: &Value, active: &str) -> Value {
        let mut ask = json!({"groups":groups,"order":["q7","w3","k9"],"active":active});
        ask.as_object_mut()
            .unwrap()
            .extend(what.as_object().unwrap().clone());
        serde_json::from_str(&crate::request("", &ask.to_string())).unwrap()
    }

    fn names(menu: &Value) -> Vec<&str> {
        let items = menu["items"].as_array().unwrap();
        items.iter().filter_map(|i| i["name"].as_str()).collect()
    }

    fn follow(panes: Value, active: &str, told: Value, busy: bool) -> Value {
        let input = json!({
            "follow": {
                "tabs": [
                    {"tab": 11, "kind": "terminal", "name": "q7"},
                    {"tab": 12, "kind": "browser", "name": "w3", "url": "https://k9.example/"},
                ],
                "behind": [],
                "groups": [{"id": 4, "name": "m4x", "color": "red", "collapsed": false, "tabs": [12]}],
                "active": 12,
            },
            "panes": panes, "active": active, "told": told, "busy": busy,
        });
        serde_json::from_str(&crate::request("", &input.to_string())).unwrap()
    }

    fn ids(said: &Value) -> Vec<&str> {
        let panes = said["panes"].as_array().unwrap().iter();
        panes.filter_map(|pane| pane["id"].as_str()).collect()
    }

    #[test]
    fn the_tabs_of_the_pc_take_the_place_of_the_unused_console() {
        let said = follow(json!([{"id": "a", "spare": true}]), "a", Value::Null, false);
        assert_eq!(ids(&said), ["tab:11", "tab:12"]);
        assert_eq!(said["active"], "tab:12");
        assert_eq!(said["told"], 12);
        assert_eq!(said["groups"][0]["tabs"], json!(["tab:12"]));
        assert_eq!(said["groups"][0]["tint"], json!(palette::tint("red")));
    }

    #[test]
    fn a_tab_opened_on_the_phone_keeps_its_pane_and_tabs_of_the_phone_come_last() {
        let panes =
            json!([{"id": "a"}, {"id": "b", "tab": 11}, {"id": "c", "tab": 13, "led": true}]);
        let said = follow(panes, "a", json!(12), false);
        assert_eq!(ids(&said), ["b", "tab:12", "a"]);
        assert_eq!(said["active"], "a");
    }

    #[test]
    fn the_tab_shown_on_the_pc_is_followed_only_when_it_changes() {
        let panes = json!([
            {"id": "a", "tab": 11, "led": true}, {"id": "b", "tab": 12, "led": true}
        ]);
        let stays = follow(panes.clone(), "a", json!(12), false);
        assert_eq!(stays["active"], "a");
        let moves = follow(panes.clone(), "a", json!(11), false);
        assert_eq!(moves["active"], "b");
        let choosing = follow(panes, "a", json!(11), true);
        assert_eq!(choosing["active"], "a");
    }

    #[test]
    fn a_tab_closed_on_the_pc_gives_way_to_the_one_shown_there() {
        let panes =
            json!([{"id": "a", "tab": 13, "led": true}, {"id": "b", "tab": 11, "led": true}]);
        let said = follow(panes, "a", json!(12), true);
        assert_eq!(ids(&said), ["b", "tab:12"]);
        assert_eq!(said["active"], "tab:12");
    }

    #[test]
    fn tabs_are_gathered_and_let_go() {
        let one = ask(json!({"strip":"new","tab":"q7"}), &json!([]), "q7");
        assert_eq!(
            (&one["made"], &one["groups"][0]["name"]),
            (&json!(1), &json!("グループ 1"))
        );
        assert_eq!(one["groups"][0]["tint"], json!(palette::tint("red")));
        let two = ask(
            json!({"strip":"join","tab":"k9","group":1}),
            &one["groups"],
            "q7",
        );
        assert_eq!(two["order"], json!(["q7", "k9", "w3"]));
        let less = ask(json!({"strip":"leave","tab":"q7"}), &two["groups"], "q7");
        assert_eq!(less["groups"][0]["tabs"], json!(["k9"]));
        let none = ask(json!({"strip":"ungroup","group":1}), &two["groups"], "q7");
        assert_eq!((&none["groups"], &none["closed"]), (&json!([]), &json!([])));
        let shut = ask(json!({"strip":"close","group":1}), &two["groups"], "q7");
        assert_eq!(
            (&shut["groups"], &shut["closed"]),
            (&json!([]), &json!(["q7", "k9"]))
        );
    }

    #[test]
    fn closing_the_group_in_view_shows_a_tab_that_can_be_seen() {
        let one = ask(json!({"strip":"new","tab":"q7"}), &json!([]), "q7");
        let two = ask(json!({"strip":"new","tab":"w3"}), &one["groups"], "q7");
        let folded = ask(json!({"strip":"fold","group":2}), &two["groups"], "q7");
        assert_eq!(folded["groups"][1]["collapsed"], true);
        let shut = ask(json!({"strip":"close","group":1}), &folded["groups"], "q7");
        assert_eq!(shut["active"], "k9");
        assert_eq!(shut["groups"][0]["collapsed"], true);

        let three = ask(
            json!({"strip":"join","tab":"k9","group":2}),
            &folded["groups"],
            "q7",
        );
        assert_eq!(three["groups"][1]["collapsed"], true);
        let shut = ask(json!({"strip":"close","group":1}), &three["groups"], "q7");
        assert_eq!(shut["active"], "w3");
        assert_eq!(shut["groups"][0]["collapsed"], false);
    }

    #[test]
    fn a_group_is_named_painted_and_folded() {
        let made = ask(json!({"strip":"new","tab":"q7"}), &json!([]), "q7");
        let named = ask(
            json!({"strip":"rename","group":1,"name":"m4x"}),
            &made["groups"],
            "q7",
        );
        let green = ask(
            json!({"strip":"paint","group":1,"color":"green"}),
            &named["groups"],
            "q7",
        );
        let group = &green["groups"][0];
        assert_eq!(
            (&group["name"], &group["color"]),
            (&json!("m4x"), &json!("green"))
        );
        let folded = ask(json!({"strip":"fold","group":1}), &green["groups"], "q7");
        assert_eq!(
            (&folded["groups"][0]["collapsed"], &folded["active"]),
            (&json!(true), &json!("w3"))
        );
        let open = ask(json!({"strip":"tidy"}), &folded["groups"], "q7");
        assert_eq!(open["groups"][0]["collapsed"], false);
    }

    #[test]
    fn the_menus_offer_what_can_be_done() {
        let made = ask(json!({"strip":"new","tab":"q7"}), &json!([]), "q7");
        let groups = &made["groups"];
        let mine = ask(json!({"strip":"tab_menu","tab":"q7"}), groups, "q7");
        assert_eq!(names(&mine), ["新しいグループに追加", "グループから外す"]);
        let other = ask(json!({"strip":"tab_menu","tab":"w3"}), groups, "q7");
        assert_eq!(names(&other), ["新しいグループに追加", "グループに追加"]);
        let group = ask(json!({"strip":"group_menu","group":1}), groups, "q7");
        assert_eq!(
            names(&group),
            [
                "名前を変更",
                "色",
                "畳む",
                "グループを解除",
                "グループを閉じる"
            ]
        );
    }

    #[test]
    fn a_closed_tab_gives_way_to_the_pane_beside_it_while_the_pc_shows_none() {
        let input = json!({
            "follow": {
                "tabs": [{"tab": 11, "kind": "terminal", "name": "q7"}],
                "behind": [], "groups": [], "active": null,
            },
            "panes": [
                {"id": "a", "tab": 11, "led": true}, {"id": "b", "tab": 13, "led": true},
                {"id": "c"}
            ],
            "active": "b", "told": null, "busy": false,
        });
        let said: Value = serde_json::from_str(&crate::request("", &input.to_string())).unwrap();
        assert_eq!(ids(&said), ["a", "c"]);
        assert_eq!(said["active"], "c");
    }
}
