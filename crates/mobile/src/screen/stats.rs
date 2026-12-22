use anyhow::Result;
use malakt_core::{
    estimate::elapsed_label,
    timing::{self, Bar, Period, Stats, Survey},
};
use serde::Deserialize;
use serde_json::{json, Value};

use super::{
    list::{scope_of, target_of},
    Ctx,
};

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct Query {
    scope: String,
    period: Option<String>,
}

fn label(ms: Option<i64>) -> String {
    ms.map_or_else(|| "—".into(), elapsed_label)
}

fn percent(value: Option<u32>) -> String {
    value.map_or_else(|| "—".into(), |p| format!("{p}%"))
}

fn tiles(s: &Stats) -> Value {
    let tile = |name: &str, value: String, note: Option<String>| json!({"name":name,"value":value,"note":note});
    let estimated = s.estimated > 0;
    json!([
        [
            tile("完了", format!("{} 件", s.done), None),
            tile("平均", label(s.mean_ms), None),
            tile("中央値", label(s.median_ms), None),
            tile(
                "合計",
                label((s.done > 0).then_some(s.total_ms)),
                s.longest_ms.map(|l| format!("最長 {}", elapsed_label(l))),
            )
        ],
        [
            tile(
                "予想工数に収まった",
                percent(s.within_percent()),
                estimated.then(|| format!("{} / {} 件", s.within, s.estimated)),
            ),
            tile(
                "予想工数に対する所要時間",
                percent(s.actual_percent()),
                estimated.then(|| format!(
                    "{} / {}",
                    elapsed_label(s.estimated_actual_ms),
                    elapsed_label(s.estimated_ms)
                )),
            ),
            tile(
                "未完了の予想工数",
                label((s.open_estimated > 0).then_some(s.open_estimate_ms)),
                Some(format!("{} / {} 件", s.open_estimated, s.open)),
            ),
            tile(
                "予想工数を超えて進行中",
                format!("{} 件", s.open_over),
                None
            )
        ]
    ])
}

fn chart(name: &str, bars: &[Bar]) -> Value {
    let most = bars.iter().map(Bar::total).max().unwrap_or(0);
    json!({
        "name":name,"most":most,"mostLabel":format!("最大 {most} 件"),
        "bars":bars
            .iter()
            .map(|bar| json!({
                "name":bar.label,"within":bar.within,"over":bar.over,"plain":bar.unestimated
            }))
            .collect::<Vec<_>>()
    })
}

fn table(name: &str, rows: &[(String, Stats)]) -> Value {
    let mut lines = vec![json!([name, "完了", "平均", "中央値", "予想内"])];
    lines.extend(rows.iter().map(|(name, s)| {
        json!([
            name,
            s.done.to_string(),
            label(s.mean_ms),
            label(s.median_ms),
            percent(s.within_percent())
        ])
    }));
    json!(lines)
}

pub fn stats(ctx: &Ctx<'_>, query: Query) -> Result<Value> {
    let prefs = ctx.s.stats_prefs()?;
    let period = query
        .period
        .as_deref()
        .and_then(Period::parse)
        .unwrap_or(prefs.period);
    let scope = target_of(&query.scope);
    let tasks = ctx.s.listed_tasks(scope_of(&query.scope))?;
    let report = timing::report(
        &tasks,
        &Survey {
            scope,
            workspaces: &ctx.workspaces,
            standard: ctx.standard,
            me: ctx.me(),
            now: malakt_core::now_ms(),
            period,
            week: prefs.week,
        },
        &|id| ctx.person_name(id),
    );
    let own = scope.and_then(|id| timing::workspace_basis(&ctx.workspaces, id));
    let mut out = json!({
        "title":match scope {
            Some(id) => format!("「{}」の統計", ctx.space_name(Some(id))),
            None => "すべてのタスクの統計".into(),
        },
        "periods":Period::ALL.map(|p| json!({
            "name":p.label(),"on":p == period,"set":{"period":p.key()}
        })),
        "basis":own.unwrap_or(ctx.standard).label(),
        "basisMenu":match scope {
            Some(id) => json!({"of":"workspace_basis","id":id}),
            None => json!({"of":"standard_basis"}),
        },
        "tiles":tiles(&report.total)
    });
    if report.total.done > 0 {
        out["legend"] = json!([
            {"name":"予想工数に収まった","tone":"success"},
            {"name":"予想工数を超えた","tone":"danger"},
            {"name":"予想工数なし","tone":"muted"}
        ]);
        out["charts"] = json!([
            chart("終わった数の推移", &report.charts.trend),
            chart("所要時間の分布", &report.charts.spread),
            chart("予想工数との比", &report.charts.ratio)
        ]);
    }
    let mut tables = Vec::new();
    if !report.people.is_empty() {
        tables.push(table("担当", &report.people));
    }
    if !report.groups.is_empty() {
        tables.push(table("ワークスペース", &report.groups));
    }
    out["tables"] = json!(tables);
    Ok(out)
}
