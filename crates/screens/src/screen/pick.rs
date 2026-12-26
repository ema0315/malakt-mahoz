use anyhow::Result;
use malakt_core::{
    calendar::{self, Hint, TIME_CHIPS, WEEKDAYS},
    date_of, download,
    estimate::{self, Estimate, Reading, Unit},
    glyph::{self, Category, WORKSPACE_ICONS},
    palette, time_of, view, Id, Store, WORKSPACE_COLORS,
};
use malakt_words::{say, tell};
use serde::Deserialize;
use serde_json::{json, Value};

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct Days {
    value: Option<String>,
    date: String,
    time: String,
    month: Option<String>,
    task: Option<Id>,
    field: String,
    workspace: Option<Id>,
}

fn hint_look(hint: Hint) -> Value {
    match hint {
        Hint::Empty(text) => json!({"text":text,"tone":"muted"}),
        Hint::Ok(parts) => json!({"text":parts.join(" "),"tone":""}),
        Hint::Invalid => json!({"text":say!("解釈できません"),"tone":"danger"}),
    }
}

fn time_name(time: &str) -> &str {
    time.strip_prefix('0').unwrap_or(time)
}

pub fn days(s: &Store, ask: Days) -> Result<Value> {
    let now = view::now();
    let today = calendar::parse_date(&now).unwrap_or_default();
    let task = ask.task.as_deref().map(|id| s.task(id)).transpose()?;
    let workspace = ask
        .workspace
        .or_else(|| task.as_ref().and_then(|t| t.workspace_id.clone()));
    let base = match workspace {
        Some(id) => s.workspace(&id)?.date,
        None => None,
    }
    .as_deref()
    .and_then(calendar::parse_date);
    let value = ask.value.filter(|v| !v.is_empty());
    let picked = value.as_deref().and_then(calendar::parse_date);
    let time = value.as_deref().and_then(time_of);
    let at = |day: String| match time {
        Some(time) => format!("{day} {time}"),
        None => day,
    };
    let (typed, date_hint) = calendar::date_hint(&ask.date, &now, value.is_some());
    let (typed_time, time_hint) = calendar::time_hint(&ask.time, &now, value.is_some());
    let (year, month) = ask
        .month
        .as_deref()
        .and_then(|m| {
            let (y, m) = m.split_once('-')?;
            Some((y.parse().ok()?, m.parse().ok()?))
        })
        .unwrap_or_else(|| calendar::month_of(picked.unwrap_or(today)));
    let key = |(y, m): (i32, u32)| format!("{y}-{m:02}");
    let other = task
        .as_ref()
        .and_then(|t| match ask.field.as_str() {
            "start" => t.due.as_deref(),
            "due" => t.start.as_deref(),
            _ => None,
        })
        .and_then(calendar::parse_date);
    let span = picked
        .zip(other)
        .map(|(a, b)| (a.min(b), a.max(b)))
        .filter(|(a, b)| a != b);
    let grid: Vec<Value> = calendar::month_grid(year, month)
        .into_iter()
        .map(|day| {
            let holiday = calendar::holiday_name(day);
            json!({
                "day":calendar::day_of(day),"value":at(calendar::ymd(day)),
                "tone":match calendar::weekday(day) {
                    _ if holiday.is_some() => "danger",
                    0 => "danger",
                    6 => "info",
                    _ => "",
                },
                "holiday":holiday,"out":calendar::month_of(day) != (year, month),"today":day == today,
                "on":picked == Some(day),"base":base == Some(day),"other":other == Some(day),
                "band":span.is_some_and(|(from, to)| from <= day && day <= to)
            })
        })
        .collect();
    let quick: Vec<Value> = calendar::quick_dates(today, base)
        .into_iter()
        .map(|(name, day)| {
            json!({"name":name,"value":at(calendar::ymd(day)),"on":picked == Some(day)})
        })
        .collect();
    let holidays: Vec<Value> = calendar::month_holidays(year, month)
        .into_iter()
        .map(|(day, name)| {
            json!({"day":say!("{day}日({weekday})", day = calendar::day_of(day), weekday = tell(WEEKDAYS[calendar::weekday(day)])),"name":name})
        })
        .collect();
    let day = value.as_deref().map(date_of);
    let mut times: Vec<Value> = TIME_CHIPS
        .iter()
        .map(|t| {
            json!({
                "name":time_name(t),"on":time == Some(*t),
                "value":day.map(|day| format!("{day} {t}"))
            })
        })
        .collect();
    times.push(json!({"name":say!("終日"),"on":day.is_some() && time.is_none(),"value":day}));
    let mut legend = Vec::new();
    if base.is_some() {
        legend.push(json!({"name":say!("基準日"),"kind":"base"}));
    }
    if other.is_some() {
        legend.push(json!({"name":say!("開始日〜期限"),"kind":"band"}));
    }
    Ok(json!({
        "value":value,
        "date":picked.map(calendar::slash),"time":time,
        "typed":typed.map(|typed| match time {
            Some(time) if time_of(&typed).is_none() => format!("{typed} {time}"),
            _ => typed,
        }),
        "typedTime":typed_time.and_then(|time| Some(format!("{} {time}", day?))),
        "dateHint":hint_look(date_hint),"timeHint":hint_look(time_hint),
        "quick":quick,"title":calendar::month_title(year, month),
        "before":key(calendar::shift_month(year, month, -1)),
        "after":key(calendar::shift_month(year, month, 1)),
        "now":key(calendar::month_of(today)),
        "months":calendar::month_choices(today, (year, month))
            .into_iter()
            .map(|(y, m)| json!({
                "name":calendar::month_title(y, m),"value":key((y, m)),"on":(y, m) == (year, month)
            }))
            .collect::<Vec<_>>(),
        "weekdays":WEEKDAYS.map(tell),"days":grid,
        "holidays":holidays,"noHoliday":say!("この月の祝日はありません"),
        "legend":legend,"times":times
    }))
}

pub fn dated(text: &str) -> Value {
    match download::subfolder(text, download::today()) {
        Ok(path) => json!({"text":path,"fault":null}),
        Err(fault) => json!({"text":null,"fault":fault}),
    }
}

pub fn estimate(text: &str) -> Value {
    let reading = estimate::read(text);
    let current = match &reading {
        Reading::Value(e) => Some(*e),
        _ => None,
    };
    let hint = match &reading {
        Reading::Empty => json!({"text":say!("未設定"),"tone":"muted"}),
        Reading::Value(e) => json!({"text":e.label(),"tone":""}),
        Reading::Unreadable => json!({"text":say!("解釈できません"),"tone":"danger"}),
    };
    let nudged = |unit: Unit, step: i32| {
        current
            .unwrap_or_default()
            .nudge(unit, step)
            .non_zero()
            .map_or_else(String::new, |e| e.label())
    };
    json!({
        "hint":hint,"readable":!matches!(reading, Reading::Unreadable),
        "common":estimate::common()
            .map(|e: Estimate| json!({"name":e.label(),"on":current == Some(e)})),
        "units":Unit::ALL.map(|unit| json!({
            "name":unit.label(),"count":current.unwrap_or_default().get(unit),
            "less":nudged(unit, -1),"more":nudged(unit, 1)
        }))
    })
}

#[derive(Deserialize)]
#[serde(default)]
pub struct Glyphs {
    q: String,
    category: Option<usize>,
    limit: usize,
}

impl Default for Glyphs {
    fn default() -> Self {
        Self {
            q: String::new(),
            category: None,
            limit: 120,
        }
    }
}

pub fn for_home<'a>(names: &[&'a str]) -> Vec<&'a str> {
    let fits = |name: &&str| WORKSPACE_ICONS.contains(name);
    names.iter().copied().filter(fits).collect()
}

pub fn glyphs(s: &Store, ask: Glyphs) -> Result<Value> {
    let category = ask.category.and_then(|i| Category::ALL.get(i).copied());
    let found = glyph::search(&ask.q, category, &WORKSPACE_ICONS, ask.limit);
    let own = if ask.q.trim().is_empty() && category.is_none() {
        s.custom_icons()?
    } else {
        Vec::new()
    };
    Ok(json!({
        "own":own,
        "categories":Category::ALL
            .iter()
            .enumerate()
            .map(|(i, c)| json!({
                "name":c.label(),"icon":c.icon(),"value":i,"on":Some(i) == ask.category
            }))
            .collect::<Vec<_>>(),
        "home":for_home(&found),
        "icons":found,
        "colors":WORKSPACE_COLORS
            .iter()
            .map(|name| json!({"name":name,"tint":palette::tint(name)}))
            .collect::<Vec<_>>()
    }))
}
