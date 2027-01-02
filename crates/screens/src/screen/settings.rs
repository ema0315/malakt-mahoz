use anyhow::Result;
use malakt_core::{
    alert,
    appearance::STOCK_FONT,
    palette,
    prefs::{watch_label, Arrange, WATCH_MINUTES},
};
use malakt_words::{say, tell, Lang};
use serde_json::{json, Value};

use super::{list::tree, menus, space_look, Ctx};
use crate::native::{self, pcs, Values};

const LISTS: [&str; 7] = [
    "rule", "routine", "schedule", "catch", "people", "keys", "plugins",
];

pub fn settings(ctx: &Ctx<'_>, q: &str) -> Result<Value> {
    let (values, fields) = native::settings_fields(ctx.s)?;
    let q = q.to_lowercase();
    let words: Vec<&str> = q.split_whitespace().collect();
    let mut pages = Vec::new();
    for page in rows(&crate::settings_catalog()) {
        let mut sections = Vec::new();
        for section in rows(&page["sections"]) {
            let mut lines = Vec::new();
            for spec in rows(&section["rows"]) {
                let Some(line) = row(ctx, spec, &values, &fields)? else {
                    continue;
                };
                if matches(&words, &[&page["name"], &section["name"]], &line) {
                    lines.push(line);
                }
            }
            if !lines.is_empty() {
                sections.push(json!({
                    "id":section["id"],"name":section["name"],"icon":section["icon"],"rows":lines
                }));
            }
        }
        if !sections.is_empty() {
            pages.push(json!({
                "id":page["id"],"name":page["name"],"icon":page["icon"],"sections":sections
            }));
        }
    }
    Ok(json!({ "pages": pages }))
}

fn heading(ja: &str) -> String {
    let several = format!("{ja}@all");
    match tell(&several) {
        same if same == several => tell(ja).to_owned(),
        en => en.to_owned(),
    }
}

pub(crate) fn worded(mut catalog: Value) -> Value {
    if malakt_words::lang() == Lang::Ja {
        return catalog;
    }
    fn each(value: &mut Value) -> impl Iterator<Item = &mut Value> {
        value.as_array_mut().into_iter().flatten()
    }
    for page in each(&mut catalog) {
        page["name"] = json!(heading(text(&page["name"])));
        for section in each(&mut page["sections"]) {
            section["name"] = json!(heading(text(&section["name"])));
            for row in each(&mut section["rows"]) {
                let list = LISTS.contains(&text(&row["look"]));
                for former in each(&mut row["search"]) {
                    *former = json!(tell(text(former)));
                }
                for key in ["name", "note", "words", "phone", "phoneNote"] {
                    let Some(ja) = row[key].as_str().map(str::to_owned) else {
                        continue;
                    };
                    row[key] = match list && key == "name" {
                        true => json!(heading(&ja)),
                        false => json!(tell(&ja)),
                    };
                }
            }
        }
    }
    catalog
}

fn rows(value: &Value) -> &[Value] {
    value.as_array().map(Vec::as_slice).unwrap_or_default()
}

fn text(value: &Value) -> &str {
    value.as_str().unwrap_or_default()
}

pub fn matches(words: &[&str], places: &[&Value], line: &Value) -> bool {
    let mut all = String::new();
    let choices = rows(&line["choices"]).iter().map(|c| &c["name"]);
    let former = rows(&line["search"]).iter();
    for part in places
        .iter()
        .copied()
        .chain([&line["name"], &line["note"], &line["words"]])
        .chain(choices)
        .chain(former)
    {
        all.push_str(text(part));
        all.push(' ');
    }
    let all = all.to_lowercase();
    words.iter().all(|word| all.contains(word))
}

fn shown(id: &str, values: &Values) -> bool {
    let is = |key: &str, value: &str| values.get(key).is_some_and(|v| v == value);
    match id {
        "Clear" | "Blur" => !is("Scene", ""),
        "AppName" => is("AppNameShown", "true"),
        "DoneWhen" | "DoneRoles" | "DonePeople" | "DoneWorkspaces" => is("DoneOn", "true"),
        "AiWatchMinutes" | "AiWatchInstruction" => is("AiWatch", "true"),
        _ => true,
    }
}

fn standard(id: &str) -> Option<&'static str> {
    Some(match id {
        "Accent" | "Light" | "Dark" | "TaskWorkspace" | "AppName" | "AppIcon" | "Font"
        | "MonoFont" => "",
        "TextZoom" => "100",
        "AlertTimed" | "AlertDate" => "0",
        "AlertHour" => "9",
        "Clear" => "40",
        "Blur" => "30",
        _ => return None,
    })
}

fn row(ctx: &Ctx<'_>, spec: &Value, values: &Values, fields: &[Value]) -> Result<Option<Value>> {
    let id = text(&spec["id"]);
    let desktop = native::on_desktop();
    let hidden = spec["phoneHidden"] == true
        && !(desktop
            && matches!(
                id,
                "AiUsageShell" | "AiAgentShell" | "AiAcpShell" | "AiClaudeQuota"
            ));
    let hidden = hidden || (cfg!(target_os = "android") && spec["androidHidden"] == true);
    if hidden || !shown(id, values) {
        return Ok(None);
    }
    let pick = |phone: &str, desktop: &str| match &spec[phone] {
        Value::Null => spec[desktop].clone(),
        value => value.clone(),
    };
    let mut line = json!({
        "id":id,"name":pick("phone", "name"),"note":pick("phoneNote", "note"),
        "look":spec["look"],"nested":spec["nested"] == true,"words":spec["words"],
        "search":spec["search"],
        "folds":spec["folds"] == true
    });
    if id == "Version" {
        native::release::shown(ctx.s, option_env!("MALAKT_COMMIT"), &mut line)?;
    }
    let key = native::settings_key(id);
    let Some(field) = fields.iter().find(|f| f["id"] == key) else {
        if id == "WorkspaceSettings" {
            line["text"] = json!(say!("ワークスペースを選択"));
        }
        return Ok(Some(line));
    };
    let value = values.get(key).cloned().unwrap_or_default();
    line["field"] = json!(key);
    line["put"] = json!({"kind":"settings","id":""});
    line["choices"] = field["choices"].clone();
    line["multi"] = json!(field["input"] == "multi");
    if let Some(standard) = standard(id) {
        line["standard"] = json!(standard);
        line["changed"] = json!(value != standard);
    }
    line["value"] = json!(value);
    let pair = |id: &str, name: &str| json!({"id":id,"name":name});
    match id {
        "SettingsArrange" => {
            if value == Arrange::Rows.code() {
                line["value"] = json!(Arrange::Stacked.code());
            }
            line["choices"] = json!([
                pair(Arrange::Columns.code(), say!("詰める")),
                pair(Arrange::Stacked.code(), say!("説明を表示")),
                pair(Arrange::Fold.code(), say!("詳細を畳む"))
            ]);
        }
        "AppNameShown" => {
            line["choices"] = json!([
                pair("true", say!("表示"; "show")),
                pair("false", say!("非表示"))
            ]);
        }
        "TaskAllDone" => {
            line["choices"] = json!([
                pair("true", say!("タスクを完了")),
                pair("false", say!("変更なし"))
            ]);
        }
        "WorkspaceFirst" => {
            line["choices"] = json!([pair("false", say!("末尾")), pair("true", say!("先頭"))]);
        }
        "AlertHour" => {
            let mut hours = alert::HOUR_CHOICES.to_vec();
            hours.extend(value.parse::<u32>().ok());
            hours.sort_unstable();
            hours.dedup();
            line["choices"] = hours
                .iter()
                .map(|h| pair(&h.to_string(), &alert::hour_label(*h)))
                .collect();
        }
        "AiShell" if !desktop => {
            let Some(chosen) = native::chosen_shell(ctx.s)? else {
                return Ok(None);
            };
            line["text"] = chosen["text"].clone();
            line["pc"] = chosen["pc"].clone();
            if line["pc"].is_null() {
                line["value"] = json!("");
            }
            line["shell"] = chosen["shell"].clone();
        }
        "AiAccount" if !desktop => {
            let pcs = pcs::saved(ctx.s)?;
            let known = value == pcs::PHONE || pcs.iter().any(|pc| pc.id == value);
            line["value"] = json!(if known { value.as_str() } else { "" });
            line["usual"] = json!(pcs::usual(&pcs).map(|pc| &pc.id));
            if !pcs.is_empty() {
                let mut places: Vec<Value> = pcs.iter().map(|pc| pair(&pc.id, &pc.name)).collect();
                places.push(pair(pcs::PHONE, say!("このスマホ")));
                line["choices"] = json!(places);
            }
        }
        "AiWatchMinutes" => {
            let chosen = native::watch(ctx.s)?.minutes;
            line["choices"] = WATCH_MINUTES
                .iter()
                .map(|m| pair(&m.to_string(), &watch_label(*m)))
                .collect();
            line["value"] = json!(chosen.to_string());
        }
        "DoneRoles" => {
            line["choices"] = rows(&field["choices"])
                .iter()
                .map(|c| json!({"id":c["id"],"name":c["id"],"tip":c["name"]}))
                .collect();
        }
        "Themes" => themes(&mut line, values, field),
        "Scene" => {
            let current = rows(&field["choices"]).iter().find(|c| c["id"] == value);
            line["text"] = match value.strip_prefix(super::look::OWN_SCENE) {
                Some(path) => json!(path.rsplit(['/', '\\']).next()),
                None => json!(current.map(|c| text(&c["name"]))),
            };
        }
        "Font" | "MonoFont" => {
            let (stock, mut fonts) = match id {
                "Font" => (STOCK_FONT, ctx.s.fonts()?),
                _ => (native::STOCK_MONO, ctx.s.mono_fonts()?),
            };
            if fonts.is_empty() {
                fonts.push(stock.to_owned());
            }
            line["stock"] = json!(stock);
            line["text"] = json!(fonts.join(", "));
            line["fonts"] = json!(fonts);
        }
        "Accent" | "Light" | "Dark" => line["shown"] = json!(colour(values, id)),
        "AppIcon" => {
            line["tint"] = json!(ctx
                .s
                .setting("app.icon_color")?
                .as_deref()
                .and_then(palette::tint));
            line["text"] = json!(match value.as_str() {
                "" => say!("標準"),
                name if malakt_core::icon::is_custom(name) => say!("画像"),
                _ => "",
            });
        }
        "TaskWorkspace" => {
            let id = (!value.is_empty()).then_some(value.as_str());
            line["text"] = json!(ctx.space_name(id));
        }
        "TimeBasis" => {
            line["look"] = json!("menu");
            line["icon"] = json!("timer");
            line["text"] = json!(ctx.standard.label());
            line["menu"] = json!(menus::menu(ctx, menus::Of::StandardBasis)?);
        }
        "DonePeople" | "DoneWorkspaces" => except(ctx, id, &mut line)?,
        _ => {}
    }
    Ok(Some(line))
}

fn colour(values: &Values, id: &str) -> String {
    let read = |key: &str| values.get(key).and_then(|v| palette::Color::parse(v));
    let colors = palette::Colors {
        accent: read("Accent"),
        light: read("Light"),
        dark: read("Dark"),
    }
    .with_scene(values.get("Scene").map(String::as_str));
    let (own, dark, key) = match id {
        "Accent" => (colors.accent, false, "primary.background"),
        "Light" => (colors.light, false, "background"),
        _ => (colors.dark, true, "background"),
    };
    own.unwrap_or_else(|| palette::stock_color(dark, key)).hex()
}

fn themes(line: &mut Value, values: &Values, field: &Value) {
    let tiles: Vec<Value> = rows(&field["choices"])
        .iter()
        .filter(|c| c["id"] != "custom")
        .map(|c| {
            let look = &c["palette"];
            let side = |dark: bool, page: &str| {
                let color = |key: &str, stock: &str| {
                    let own = look[key].as_str().and_then(palette::Color::parse);
                    own.unwrap_or_else(|| palette::stock_color(dark, stock)).hex()
                };
                json!({"accent":color("accent", "primary.background"),"page":color(page, "background")})
            };
            let own = text(&c["id"]).starts_with("saved-");
            let same = own
                && c["values"].as_object().is_some_and(|all| {
                    all.iter()
                        .all(|(key, value)| values.get(key).is_some_and(|v| value == v))
                });
            json!({
                "id":c["id"],"name":c["name"],"own":own,"on":same || line["value"] == c["id"],
                "mode":c["values"]["theme"],"scene":look["scene"],"clear":look["clear"],
                "floating":c["values"]["Float"] == "true",
                "light":side(false, "light"),"dark":side(true, "dark")
            })
        })
        .collect();
    line["choices"] = json!(tiles);
}

fn except(ctx: &Ctx<'_>, id: &str, line: &mut Value) -> Result<()> {
    let notices = ctx.s.done_notices()?;
    let (choices, text): (Vec<Value>, String) = if id == "DonePeople" {
        let people = ctx.people.iter().filter(|p| !p.is_self);
        (
            people
                .map(|p| {
                    let on = !notices.muted_people.contains(&p.id);
                    json!({"id":p.id,"name":p.name,"depth":0,"on":on})
                })
                .collect(),
            match notices.muted_people.len() {
                0 => say!("全員").to_owned(),
                n => say!("{n} 人を除く", n),
            },
        )
    } else {
        (
            tree(ctx)
                .into_iter()
                .map(|(space, depth)| {
                    let mut row = space_look(space);
                    row["depth"] = json!(depth);
                    let mut at = Some(space);
                    let mut on = true;
                    while let Some(here) = at {
                        on &= !notices.muted_workspaces.contains(&here.id);
                        at = here.parent_id.as_deref().and_then(|id| ctx.space(id));
                    }
                    row["on"] = json!(on);
                    row
                })
                .collect(),
            match notices.muted_workspaces.len() {
                0 => say!("すべて").to_owned(),
                n => say!("{n} 個を除く", n),
            },
        )
    };
    line["choices"] = json!(choices);
    line["text"] = json!(text);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_phone_offers_the_three_arrangements_of_the_settings() {
        let s = malakt_core::Store::open_in_memory().unwrap();
        let ctx = Ctx::new(&s).unwrap();
        let whole = settings(&ctx, "設定の並べ方").unwrap();
        let row = &whole["pages"][0]["sections"][0]["rows"][0];
        assert_eq!(row["value"], "columns");
        let names: Vec<&str> = rows(&row["choices"])
            .iter()
            .map(|c| text(&c["name"]))
            .collect();
        assert_eq!(names, ["詰める", "説明を表示", "詳細を畳む"]);
    }

    #[test]
    fn the_settings_are_listed_in_english_and_found_by_english_words() {
        malakt_words::within(Lang::En, || {
            let s = malakt_core::Store::open_in_memory().unwrap();
            let ctx = Ctx::new(&s).unwrap();
            let whole = settings(&ctx, "").unwrap();
            assert_eq!(whole["pages"][0]["name"], "Language");
            let found = settings(&ctx, "wallpaper").unwrap();
            let row = &found["pages"][0]["sections"][0]["rows"][0];
            assert_eq!(
                (&row["name"], &row["text"]),
                (&json!("Background image"), &json!("None"))
            );
        });
    }

    #[test]
    fn a_setting_is_found_by_the_words_of_its_former_note() {
        for (lang, words, name) in [
            (Lang::Ja, "一覧の行の間隔", "密度"),
            (Lang::En, "Spacing between list rows", "Density"),
        ] {
            malakt_words::within(lang, || {
                let s = malakt_core::Store::open_in_memory().unwrap();
                let ctx = Ctx::new(&s).unwrap();
                let found = settings(&ctx, words).unwrap();
                let row = &found["pages"][0]["sections"][0]["rows"][0];
                assert_eq!((&row["name"], &row["note"]), (&json!(name), &json!(null)));
            });
        }
    }

    #[test]
    fn the_version_row_offers_the_newer_release_that_was_found() {
        let mut s = malakt_core::Store::open_in_memory().unwrap();
        let running = malakt_update::Running {
            version: "1.2.20261209".into(),
            commit: option_env!("MALAKT_COMMIT")
                .filter(|commit| !commit.is_empty())
                .map(str::to_owned),
            early: false,
        };
        let found = malakt_update::Release {
            version: "1.2.20270101".into(),
            archive: "q7xk2mvp.ipa".into(),
            archive_url: "https://q7xk2mvp.example/q7xk2mvp.ipa".into(),
            sums_url: "https://q7xk2mvp.example/q7xk2mvp.sha256".into(),
        };
        native::release::keep(&mut s, &running, Some(&found)).unwrap();
        s.set_setting(native::release::CHECKING, Some("1")).unwrap();
        let ctx = Ctx::new(&s).unwrap();
        let whole = settings(&ctx, "").unwrap();
        let version = rows(&whole["pages"])
            .iter()
            .flat_map(|page| rows(&page["sections"]))
            .flat_map(|section| rows(&section["rows"]))
            .find(|row| row["id"] == "Version")
            .unwrap();
        assert_eq!(version["newer"]["url"], json!(found.archive_url));
    }
}
