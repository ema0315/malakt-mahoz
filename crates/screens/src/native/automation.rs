use super::{invalid, optional, Form, Values};
use malakt_core::{
    repeat::{Rule, Unit},
    view, Result,
};
use malakt_words::say;

fn ids(raw: &str) -> Vec<String> {
    raw.split(',')
        .filter(|v| !v.is_empty())
        .map(String::from)
        .collect()
}

impl Form {
    pub fn repeat(&mut self, current: Option<&Rule>) {
        let initial = Rule {
            time: None,
            ..Rule::daily(&view::today())
        };
        let rule = current.unwrap_or(&initial);
        self.set("repeat", current.map_or("", |rule| rule.unit.as_str()));
        self.set("every", rule.every);
        self.set("from", current.map_or("", |rule| &rule.from));
        self.set("at", rule.time.as_deref().unwrap_or_default());
        let days: Vec<String> = rule.weekdays.iter().map(u8::to_string).collect();
        self.set("weekdays", days.join(","));
    }
}

pub fn rule(v: &Values) -> Result<Rule> {
    let unit =
        Unit::parse(&v["repeat"]).ok_or_else(|| invalid(say!("繰り返しを選び直してください")))?;
    let start = optional(&v["from"]).unwrap_or_else(view::today);
    let mut rule = Rule::of(unit, &start);
    rule.every = v["every"]
        .parse()
        .map_err(|_| invalid(say!("繰り返しの間隔は数字で入力してください")))?;
    rule.time = optional(&v["at"]);
    if unit == Unit::Week && !v["weekdays"].is_empty() {
        rule.weekdays = ids(&v["weekdays"])
            .iter()
            .map(|val| {
                val.parse::<u8>()
                    .map_err(|_| invalid(say!("曜日を選んでください")))
            })
            .collect::<Result<_>>()?;
    }
    rule.clean()
}
