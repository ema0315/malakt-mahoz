use anyhow::Result;
use malakt_core::{
    estimate::elapsed_label,
    timing::{self, Bar, Period, Stats, Survey},
};
use malakt_words::say;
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
            tile(say!("完了"), say!("{n} 件"; "stats", n = s.done), None),
            tile(say!("平均"), label(s.mean_ms), None),
            tile(say!("中央値"), label(s.median_ms), None),
            tile(
                say!("合計"),
                label((s.done > 0).then_some(s.total_ms)),
                s.longest_ms
                    .map(|l| say!("最長 {time}", time = elapsed_label(l))),
            )
        ],
        [
            tile(
                say!("予想工数に収まった"),
                percent(s.within_percent()),
                estimated.then(|| say!("{part} / {n} 件", part = s.within, n = s.estimated)),
            ),
            tile(
                say!("予想工数に対する所要時間"),
                percent(s.actual_percent()),
                estimated.then(|| format!(
                    "{} / {}",
                    elapsed_label(s.estimated_actual_ms),
                    elapsed_label(s.estimated_ms)
                )),
            ),
            tile(
                say!("未完了の予想工数"),
                label((s.open_estimated > 0).then_some(s.open_estimate_ms)),
                Some(say!("{part} / {n} 件", part = s.open_estimated, n = s.open)),
            ),
            tile(
                say!("予想工数を超えて進行中"),
                say!("{n} 件"; "stats", n = s.open_over),
                None
            )
        ]
    ])
}

fn chart(name: &str, bars: &[Bar]) -> Value {
    let most = bars.iter().map(Bar::total).max().unwrap_or(0);
    json!({
        "name":name,"most":most,"mostLabel":say!("最大 {n} 件", n = most),
        "bars":bars
            .iter()
            .map(|bar| json!({
                "name":bar.label,"within":bar.within,"over":bar.over,"plain":bar.unestimated
            }))
            .collect::<Vec<_>>()
    })
}

fn table(name: &str, rows: &[(String, Stats)]) -> Value {
    let mut lines = vec![json!([
        name,
        say!("完了"),
        say!("平均"),
        say!("中央値"),
        say!("予想内")
    ])];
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
            Some(id) => say!("「{name}」の統計", name = ctx.space_name(Some(id))),
            None => say!("すべてのタスクの統計").into(),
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
            {"name":say!("予想工数に収まった"),"tone":"success"},
            {"name":say!("予想工数を超えた"),"tone":"danger"},
            {"name":say!("予想工数なし"),"tone":"muted"}
        ]);
        out["charts"] = json!([
            chart(say!("終わった数の推移"), &report.charts.trend),
            chart(say!("所要時間の分布"), &report.charts.spread),
            chart(say!("予想工数との比"), &report.charts.ratio)
        ]);
    }
    let mut tables = Vec::new();
    if !report.people.is_empty() {
        tables.push(table(say!("担当"), &report.people));
    }
    if !report.groups.is_empty() {
        tables.push(table(say!("ワークスペース"), &report.groups));
    }
    out["tables"] = json!(tables);
    Ok(out)
}
