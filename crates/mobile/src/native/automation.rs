use super::{invalid, option, optional, Form, Kind, Values};
use malakt_core::{
    repeat::{Rule, Unit},
    routine::RoutinePatch,
    rules::{Apply, RulePatch},
    schedule::SchedulePatch,
    view, Result, Store,
};
use serde_json::Value;

fn ids(raw: &str) -> Vec<String> {
    raw.split(',')
        .filter(|v| !v.is_empty())
        .map(String::from)
        .collect()
}

impl Form {
    pub(super) fn repeat_fields(&mut self, current: Option<&Rule>, optional: bool) {
        let mut units = Vec::new();
        if optional {
            units.push(option("", "なし"));
        }
        units.extend(Unit::ALL.iter().map(|u| option(u.as_str(), u.label())));
        let initial = Rule {
            time: (!optional).then(|| "09:00".into()),
            ..Rule::daily(&view::today())
        };
        let rule = current.unwrap_or(&initial);
        let unit = if optional && current.is_none() {
            ""
        } else {
            rule.unit.as_str()
        };
        self.choice("repeat", "繰り返し", unit, units);
        self.add("every", "繰り返しの間隔", rule.every, "number", vec![]);
        self.text(
            "from",
            "繰り返しの基準日（YYYY-MM-DD）",
            if optional && current.is_none() {
                ""
            } else {
                &rule.from
            },
        );
        self.text(
            "at",
            "繰り返しの時刻（HH:mm）",
            rule.time.as_deref().unwrap_or_default(),
        );
        self.add(
            "weekdays",
            "繰り返す曜日（週単位）",
            rule.weekdays
                .iter()
                .map(u8::to_string)
                .collect::<Vec<_>>()
                .join(","),
            "multi",
            ["月", "火", "水", "木", "金", "土", "日"]
                .iter()
                .enumerate()
                .map(|(i, label)| option(&i.to_string(), label))
                .collect(),
        );
    }

    pub(super) fn automation(
        &mut self,
        s: &Store,
        id: Option<&str>,
        workspace: Option<&str>,
        mut spaces: Vec<Value>,
    ) -> Result<()> {
        if id.is_none() {
            spaces[0] = option("", "全体");
            self.choice(
                "workspace",
                "ワークスペース",
                workspace.unwrap_or_default(),
                spaces,
            );
        }
        match self.kind {
            Kind::Schedule => {
                let entry = id.map(|key| s.schedule(key)).transpose()?;
                let item = entry.as_ref();
                self.text("title", "タイトル", item.map_or("", |v| &v.title));
                self.flag(
                    "enabled",
                    "定時にタスクを作成",
                    item.is_some_and(|v| v.enabled),
                );
                self.repeat_fields(item.map(|v| &v.rule), false);
                self.add(
                    "people",
                    "担当者",
                    item.map_or_else(String::new, |v| v.assignee_ids.join(",")),
                    "multi",
                    s.people()?.iter().map(|p| option(&p.id, &p.name)).collect(),
                );
                self.text(
                    "due_days",
                    "期限までの日数",
                    &item
                        .and_then(|v| v.due_days)
                        .map(|v| v.to_string())
                        .unwrap_or_default(),
                );
                self.text(
                    "due_time",
                    "期限の時刻（HH:mm）",
                    item.and_then(|v| v.due_time.as_deref()).unwrap_or_default(),
                );
                let template = item.map(|v| v.task.clone()).unwrap_or_default();
                self.area(
                    "description",
                    "説明の雛形",
                    template.description.as_deref().unwrap_or_default(),
                );
                self.area("urls", "URL（各行に 1 つ）", &template.urls.join("\n"));
                self.area(
                    "subtasks",
                    "サブタスク（各行に 1 つ）",
                    &template.subtasks.join("\n"),
                );
                self.area("ai", "AI への指示（PC 用）", item.map_or("", |v| &v.ai));
            }
            Kind::Routine => {
                let entry = id.map(|key| s.routine(key)).transpose()?;
                let item = entry.as_ref();
                self.text("name", "名前", item.map_or("", |v| &v.name));
                self.flag("enabled", "PC で自動実行", item.is_some_and(|v| v.enabled));
                let bot = match item {
                    Some(v) => v.bot_id.clone(),
                    None => s.main_ai_bot()?.id,
                };
                self.choice(
                    "bot",
                    "実行する bot",
                    bot,
                    s.ai_bots()?
                        .iter()
                        .map(|b| option(&b.id, &b.name))
                        .collect(),
                );
                self.area(
                    "prompt",
                    "実行する指示（PC 用）",
                    item.map_or("", |v| &v.prompt),
                );
                self.repeat_fields(item.map(|v| &v.rule), false);
            }
            Kind::Rule => {
                let entry = id.map(|key| s.ai_rule(key)).transpose()?;
                let item = entry.as_ref();
                self.text("name", "名前", item.map_or("", |v| &v.name));
                self.flag(
                    "enabled",
                    "PC の AI に適用",
                    item.is_some_and(|v| v.enabled),
                );
                self.choice(
                    "apply",
                    "適用する場面",
                    item.map_or(Apply::Always, |v| v.apply).as_str(),
                    Apply::ALL
                        .iter()
                        .map(|v| option(v.as_str(), v.label()))
                        .collect(),
                );
                self.area("body", "ルール", item.map_or("", |v| &v.body));
            }
            _ => return Err(invalid("項目を確認してください")),
        }
        Ok(())
    }
}

pub(super) fn rule(v: &Values) -> Result<Rule> {
    let unit = Unit::parse(&v["repeat"]).ok_or_else(|| invalid("繰り返しを確認してください"))?;
    let start = optional(&v["from"]).unwrap_or_else(view::today);
    let mut rule = Rule::of(unit, &start);
    rule.every = v["every"]
        .parse()
        .map_err(|_| invalid("繰り返しの間隔を確認してください"))?;
    rule.time = optional(&v["at"]);
    if unit == Unit::Week && !v["weekdays"].is_empty() {
        rule.weekdays = ids(&v["weekdays"])
            .iter()
            .map(|val| {
                val.parse::<u8>()
                    .map_err(|_| invalid("曜日を選んでください"))
            })
            .collect::<Result<_>>()?;
    }
    rule.clean()
}

pub(super) fn save(s: &mut Store, kind: Kind, id: Option<&str>, v: &Values) -> Result<String> {
    let now = view::now();
    let workspace = v
        .get("workspace")
        .map(String::as_str)
        .filter(|s| !s.is_empty());
    let enabled = Some(
        v["enabled"]
            .parse::<bool>()
            .map_err(|_| invalid("有効かどうかを選んでください"))?,
    );
    match kind {
        Kind::Schedule => {
            let rule = rule(v)?;
            let before = match id {
                Some(key) => s.schedule(key)?,
                None => s.create_schedule(workspace, &v["title"], Some(&rule), &now)?,
            };
            let mut template = before.task.clone();
            let people = ids(&v["people"]);
            template.roles = people
                .iter()
                .map(|id| before.roles_of(id).unwrap_or_default())
                .collect();
            if template.description.as_deref().unwrap_or_default() != v["description"] {
                template.description = Some(v["description"].clone());
            }
            template.urls = v["urls"].lines().map(String::from).collect();
            template.subtasks = v["subtasks"].lines().map(String::from).collect();
            let patch = SchedulePatch {
                title: Some(v["title"].clone()),
                enabled,
                rule: Some(rule),
                task: Some(template),
                ai: Some(v["ai"].clone()),
                assignee_ids: Some(people),
                due_days: Some(
                    optional(&v["due_days"])
                        .map(|v| {
                            v.parse::<i64>()
                                .map_err(|_| invalid("期限までの日数を確認してください"))
                        })
                        .transpose()?,
                ),
                due_time: Some(optional(&v["due_time"])),
            };
            Ok(s.update_schedule(&before.id, &patch, &now)?.id)
        }
        Kind::Routine => {
            let rule = rule(v)?;
            let key = match id {
                Some(key) => key.to_string(),
                None => {
                    s.create_routine(workspace, Some(&v["bot"]), &v["name"], Some(&rule), &now)?
                        .id
                }
            };
            let patch = RoutinePatch {
                name: Some(v["name"].clone()),
                enabled,
                rule: Some(rule),
                bot_id: Some(v["bot"].clone()),
                prompt: Some(v["prompt"].clone()),
            };
            Ok(s.update_routine(&key, &patch, &now)?.id)
        }
        Kind::Rule => {
            let key = match id {
                Some(key) => key.to_string(),
                None => s.create_ai_rule(workspace, &v["name"], &v["body"])?.id,
            };
            let patch = RulePatch {
                name: Some(v["name"].clone()),
                body: Some(v["body"].clone()),
                enabled,
                apply: Some(
                    Apply::parse(&v["apply"])
                        .ok_or_else(|| invalid("適用する場面を選んでください"))?,
                ),
            };
            Ok(s.update_ai_rule(&key, &patch)?.id)
        }
        _ => Err(invalid("項目を確認してください")),
    }
}
