use crate::doing::{Calls, Kind};
use base64::engine::general_purpose::STANDARD;
use base64::Engine as _;
use malakt_words::say;
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub use crate::control::{is_on, param_value, value_label, Choice, Control, Param};
use crate::control::{param_for_ui, FAST};
use std::path::{Path, PathBuf};

use crate::chatgpt::GetFn;

// https://docs.grok.com/build/agents-window/cloud-agent/api/endpoints
pub const MODELS_URL: &str = "https://api.cursor.com/v1/models";

const EFFORT: &str = "effort";
const REASONING: &str = "reasoning";
const THINKING: &str = "thinking";
const SWITCH_IDS: [&str; 2] = [FAST, THINKING];
const ID_EFFORT_TOKENS: [&str; 6] = ["xhigh", "medium", "high", "low", "max", "none"];
const LABEL_TAIL_WORDS: [&str; 9] = [
    "Extra High",
    "Standard",
    "XHigh",
    "Medium",
    "Fast",
    "High",
    "None",
    "Low",
    "Max",
];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ValueDef {
    pub value: String,
    pub name: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ParamDef {
    pub id: String,
    pub name: Option<String>,
    pub values: Vec<ValueDef>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Variant {
    pub params: Vec<Param>,
    pub label: String,
    pub default: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Selection {
    pub id: String,
    pub params: Vec<Param>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    pub id: String,
    pub label: String,
    pub parameters: Vec<ParamDef>,
    pub variants: Vec<Variant>,
    pub api: Vec<(String, Selection)>,
}

pub fn catalog(key: &str, get: &GetFn) -> Result<Vec<Entry>, String> {
    let text = get(
        MODELS_URL,
        &[
            ("authorization", basic_auth(key)),
            ("accept", "application/json".to_owned()),
        ],
    )?;
    let value: Value = serde_json::from_str(&text)
        .map_err(|e| crate::fault(say!("Grok Build のモデルの一覧を読めませんでした。"), e))?;
    parse_catalog(&value)
}

fn basic_auth(key: &str) -> String {
    format!("Basic {}", STANDARD.encode(format!("{key}:")))
}

fn text(value: &Value, key: &str) -> Option<String> {
    value
        .get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}

pub fn parse_catalog(payload: &Value) -> Result<Vec<Entry>, String> {
    if let Some(message) = payload.get("message").and_then(Value::as_str) {
        if !message.is_empty() {
            return Err(crate::fault(
                say!("Grok Build のモデルの一覧を読めませんでした。"),
                message,
            ));
        }
    }
    let mut entries = Vec::new();
    let items = payload.get("items").and_then(Value::as_array);
    for model in items.into_iter().flatten() {
        let Some(id) = text(model, "id") else {
            continue;
        };
        let base = text(model, "displayName").unwrap_or_else(|| id.clone());
        let parameters: Vec<ParamDef> = model
            .get("parameters")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .map(|p| ParamDef {
                id: text(p, "id").unwrap_or_default(),
                name: text(p, "displayName"),
                values: p
                    .get("values")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .map(|v| ValueDef {
                        value: text(v, "value").unwrap_or_default(),
                        name: text(v, "displayName"),
                    })
                    .collect(),
            })
            .collect();
        let raw: Vec<&Value> = model
            .get("variants")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .collect();
        let variants = if raw.is_empty() {
            vec![Variant {
                params: Vec::new(),
                label: "Default".into(),
                default: true,
            }]
        } else {
            raw.into_iter()
                .map(|v| {
                    let params: Vec<Param> = v
                        .get("params")
                        .and_then(Value::as_array)
                        .into_iter()
                        .flatten()
                        .filter_map(|p| {
                            Some(Param {
                                id: text(p, "id")?,
                                value: text(p, "value")?,
                            })
                        })
                        .collect();
                    let label = text(v, "displayName")
                        .unwrap_or_else(|| variant_label(&base, &params, &parameters));
                    Variant {
                        params,
                        label,
                        default: v.get("isDefault").and_then(Value::as_bool) == Some(true),
                    }
                })
                .collect()
        };
        entries.push(Entry {
            id,
            label: base,
            parameters,
            variants,
            api: Vec::new(),
        });
    }
    let mut grouped = group_families(entries);
    grouped.sort_by(|a, b| {
        a.label
            .to_lowercase()
            .cmp(&b.label.to_lowercase())
            .then_with(|| a.label.cmp(&b.label))
    });
    Ok(grouped)
}

pub fn catalog_model(entry: Entry) -> crate::provider::CatalogModel {
    crate::provider::CatalogModel {
        id: entry.id.clone(),
        name: Some(entry.label.clone()),
        api: None,
        efforts: Vec::new(),
        tools: None,
        vision: None,
        context: None,
        cursor: Some(entry),
        agent: None,
    }
}

pub fn preset_key(params: &[Param]) -> String {
    let mut sorted = params.to_vec();
    sorted.sort_by(|a, b| a.id.cmp(&b.id));
    sorted
        .iter()
        .map(|p| format!("{}={}", p.id, p.value))
        .collect::<Vec<_>>()
        .join(",")
}

pub fn parse_preset(key: &str) -> Vec<Param> {
    key.trim()
        .split(',')
        .filter_map(|part| {
            let (id, value) = part.split_once('=')?;
            let (id, value) = (id.trim(), value.trim());
            (!id.is_empty() && !value.is_empty()).then(|| Param::new(id, value))
        })
        .collect()
}

fn param_label(parameters: &[ParamDef], param: &Param) -> String {
    let def = parameters.iter().find(|d| d.id == param.id);
    if let Some(name) = def
        .and_then(|d| d.values.iter().find(|v| v.value == param.value))
        .and_then(|v| v.name.clone())
    {
        return name;
    }
    if let Some(name) = def.and_then(|d| d.name.clone()) {
        return format!("{name}: {}", param.value);
    }
    format!("{}={}", param.id, param.value)
}

fn option_title(label: &str, params: &[Param]) -> String {
    if params.is_empty() {
        return label.to_owned();
    }
    let suffix = params
        .iter()
        .map(param_for_ui)
        .collect::<Vec<_>>()
        .join("　");
    if label.contains(&suffix) {
        return label.to_owned();
    }
    format!("{label}　{suffix}")
}

fn variant_label(base: &str, params: &[Param], parameters: &[ParamDef]) -> String {
    if params.is_empty() {
        return "Default".into();
    }
    let shown: Vec<Param> = params
        .iter()
        .map(|p| Param {
            id: p.id.clone(),
            value: param_label(parameters, p),
        })
        .collect();
    option_title(base, &shown)
}

fn presets(entry: &Entry) -> Vec<(String, Vec<Param>)> {
    let mut out: Vec<(String, Vec<Param>)> = Vec::new();
    for variant in &entry.variants {
        let key = preset_key(&variant.params);
        if out.iter().all(|(k, _)| *k != key) {
            out.push((key, variant.params.clone()));
        }
    }
    if out.is_empty() {
        out.push((String::new(), Vec::new()));
    }
    out
}

fn preset_params(entry: &Entry, key: &str) -> Vec<Param> {
    presets(entry)
        .into_iter()
        .find(|(k, _)| k == key)
        .map(|(_, params)| params)
        .unwrap_or_else(|| parse_preset(key))
}

fn effort_rank(value: &str) -> u8 {
    match value {
        "minimal" => 1,
        "low" => 2,
        "medium" => 3,
        "high" => 4,
        "extra-high" | "xhigh" => 5,
        "max" => 6,
        _ => 0,
    }
}

struct IdSuffix {
    base: String,
    effort: Option<String>,
    fast: bool,
}

fn parse_id_suffix(id: &str) -> IdSuffix {
    let mut parts: Vec<&str> = id.split('-').filter(|p| !p.is_empty()).collect();
    let fast = parts.last() == Some(&FAST);
    if fast {
        parts.pop();
    }
    let effort = parts
        .last()
        .and_then(|last| ID_EFFORT_TOKENS.iter().find(|t| *t == last))
        .map(|t| t.to_string());
    if effort.is_some() {
        parts.pop();
    }
    IdSuffix {
        base: parts.join("-"),
        effort,
        fast,
    }
}

fn strip_label_tail(label: &str) -> String {
    let mut rest = label.to_owned();
    loop {
        let lower = rest.to_ascii_lowercase();
        let mut cut = None;
        for word in LABEL_TAIL_WORDS {
            let word = word.to_ascii_lowercase();
            let paren = format!("({word})");
            if let Some(head) = lower.strip_suffix(&paren) {
                cut = Some(head.trim_end().len());
                break;
            }
            if let Some(head) = lower.strip_suffix(&word) {
                if head.ends_with(char::is_whitespace) {
                    cut = Some(head.trim_end().len());
                    break;
                }
            }
        }
        match cut {
            Some(at) if rest.is_char_boundary(at) => rest.truncate(at),
            _ => return rest.trim().to_owned(),
        }
    }
}

fn family_label(members: &[Entry]) -> String {
    let mut counts: Vec<(String, usize)> = Vec::new();
    for member in members {
        let cleaned = strip_label_tail(&member.label);
        if cleaned.is_empty() {
            continue;
        }
        match counts.iter_mut().find(|(l, _)| *l == cleaned) {
            Some((_, n)) => *n += 1,
            None => counts.push((cleaned, 1)),
        }
    }
    let mut best = members.first().map(|m| m.label.clone()).unwrap_or_default();
    let mut best_count = 0;
    for (label, count) in counts {
        if count > best_count
            || (count == best_count && label.chars().count() < best.chars().count())
        {
            best = label;
            best_count = count;
        }
    }
    best
}

fn group_families(entries: Vec<Entry>) -> Vec<Entry> {
    let mut groups: Vec<(String, Vec<Entry>)> = Vec::new();
    for entry in entries {
        let base = Some(parse_id_suffix(&entry.id).base)
            .filter(|b| !b.is_empty())
            .unwrap_or_else(|| entry.id.clone());
        match groups.iter_mut().find(|(b, _)| *b == base) {
            Some((_, members)) => members.push(entry),
            None => groups.push((base, vec![entry])),
        }
    }
    let mut grouped = Vec::new();
    for (base, members) in groups {
        match family_entry(&base, &members) {
            Some(family) => grouped.push(family),
            None => grouped.extend(members),
        }
    }
    grouped
}

fn params_from_controls(effort_id: Option<&str>, effort: &str, fast: &str) -> Vec<Param> {
    let mut params = Vec::new();
    if !effort.is_empty() {
        params.push(Param::new(effort_id.unwrap_or(EFFORT), effort));
    }
    if !fast.is_empty() {
        params.push(Param::new(FAST, fast));
    }
    params
}

fn family_entry(base: &str, members: &[Entry]) -> Option<Entry> {
    if members.len() < 2 {
        return None;
    }
    let sendable: Vec<(&Entry, IdSuffix)> = members
        .iter()
        .map(|e| (e, parse_id_suffix(&e.id)))
        .filter(|(_, s)| s.effort.is_some())
        .collect();
    if sendable.is_empty() {
        return None;
    }
    let any_fast_suffix = sendable.iter().any(|(_, s)| s.fast);
    let mut api: Vec<(String, Selection)> = Vec::new();
    let mut variants: Vec<Variant> = Vec::new();
    let mut register = |ui: Vec<Param>, id: &str, params: Vec<Param>, label: &str| {
        let key = preset_key(&ui);
        if key.is_empty() || api.iter().any(|(k, _)| *k == key) {
            return;
        }
        api.push((
            key,
            Selection {
                id: id.to_owned(),
                params,
            },
        ));
        variants.push(Variant {
            params: ui,
            label: label.to_owned(),
            default: false,
        });
    };
    let has_fast_param = |e: &Entry| !param_choices(e, FAST).is_empty();
    for (entry, suffix) in sendable.iter().filter(|(_, s)| !s.fast) {
        let effort = suffix.effort.as_deref().unwrap_or_default();
        if has_fast_param(entry) {
            continue;
        }
        register(
            params_from_controls(None, effort, if any_fast_suffix { "false" } else { "" }),
            &entry.id,
            Vec::new(),
            &entry.label,
        );
    }
    for (entry, suffix) in sendable.iter().filter(|(_, s)| s.fast) {
        let effort = suffix.effort.as_deref().unwrap_or_default();
        register(
            params_from_controls(None, effort, "true"),
            &entry.id,
            Vec::new(),
            &entry.label,
        );
    }
    for (entry, suffix) in sendable.iter().filter(|(_, s)| !s.fast) {
        let effort = suffix.effort.as_deref().unwrap_or_default();
        if !has_fast_param(entry) {
            continue;
        }
        for fast in ["false", "true"] {
            register(
                params_from_controls(None, effort, fast),
                &entry.id,
                vec![Param::new(FAST, fast)],
                &entry.label,
            );
        }
    }
    if api.is_empty() {
        return None;
    }
    let mut efforts: Vec<String> = Vec::new();
    for (_, suffix) in &sendable {
        if let Some(e) = &suffix.effort {
            if !efforts.contains(e) {
                efforts.push(e.clone());
            }
        }
    }
    efforts.sort_by_key(|e| effort_rank(e));
    let has_fast = any_fast_suffix || sendable.iter().any(|(e, _)| has_fast_param(e));
    let mut parameters = Vec::new();
    if !efforts.is_empty() {
        parameters.push(ParamDef {
            id: EFFORT.into(),
            name: Some("Effort".into()),
            values: efforts
                .into_iter()
                .map(|value| ValueDef { value, name: None })
                .collect(),
        });
    }
    if has_fast {
        parameters.push(ParamDef {
            id: FAST.into(),
            name: Some("Fast".into()),
            values: vec![
                ValueDef {
                    value: "false".into(),
                    name: None,
                },
                ValueDef {
                    value: "true".into(),
                    name: Some("Fast".into()),
                },
            ],
        });
    }
    Some(Entry {
        id: base.to_owned(),
        label: family_label(members),
        parameters,
        variants,
        api,
    })
}

fn param_choices(entry: &Entry, id: &str) -> Vec<Choice> {
    let mut choices: Vec<Choice> = Vec::new();
    if let Some(def) = entry.parameters.iter().find(|d| d.id == id) {
        for v in &def.values {
            if v.value.is_empty() || choices.iter().any(|c| c.value == v.value) {
                continue;
            }
            choices.push(Choice {
                value: v.value.clone(),
                label: v.name.clone().unwrap_or_else(|| v.value.clone()),
            });
        }
    }
    if !choices.is_empty() {
        return choices;
    }
    for variant in &entry.variants {
        let Some(param) = variant.params.iter().find(|p| p.id == id) else {
            continue;
        };
        if choices.iter().any(|c| c.value == param.value) {
            continue;
        }
        choices.push(Choice {
            value: param.value.clone(),
            label: param_label(&entry.parameters, param),
        });
    }
    choices
}

fn is_intensity(id: &str) -> bool {
    id == EFFORT || id == REASONING || id.to_lowercase().contains("effort")
}

pub fn controls(entry: &Entry) -> Vec<Control> {
    let mut controls = Vec::new();
    for parameter in &entry.parameters {
        if parameter.id.is_empty() {
            continue;
        }
        let choices = param_choices(entry, &parameter.id);
        if choices.is_empty() {
            continue;
        }
        let boolean = choices
            .iter()
            .all(|c| c.value == "true" || c.value == "false");
        controls.push(Control {
            id: parameter.id.clone(),
            label: parameter
                .name
                .clone()
                .unwrap_or_else(|| parameter.id.clone()),
            switch: (SWITCH_IDS.contains(&parameter.id.as_str()) || boolean) && choices.len() <= 2,
            choices,
        });
    }
    controls
}

fn highest_effort(values: &[&str]) -> String {
    let Some(first) = values.first() else {
        return String::new();
    };
    let (mut highest, mut rank) = (*first, effort_rank(first));
    for value in values {
        if effort_rank(value) > rank {
            highest = value;
            rank = effort_rank(value);
        }
    }
    if rank == 0 {
        return values.last().map(|v| v.to_string()).unwrap_or_default();
    }
    highest.to_owned()
}

fn fast_value(choices: &[Choice]) -> String {
    if choices.iter().any(|c| c.value == "false") {
        return "false".into();
    }
    choices.first().map(|c| c.value.clone()).unwrap_or_default()
}

fn has(variant: &Variant, want: &Param) -> bool {
    variant.params.iter().any(|p| p == want)
}

fn matching_variant_params(entry: &Entry, requested: &[Param], locked: &[&str]) -> Vec<Param> {
    let variants = &entry.variants;
    if variants.iter().all(|v| v.params.is_empty()) {
        return requested.to_vec();
    }
    let held: Vec<&Param> = requested
        .iter()
        .filter(|p| locked.contains(&p.id.as_str()))
        .collect();
    let mut pool: Vec<&Variant> = variants.iter().collect();
    if !held.is_empty() {
        let narrowed: Vec<&Variant> = variants
            .iter()
            .filter(|v| held.iter().all(|want| has(v, want)))
            .collect();
        if !narrowed.is_empty() {
            pool = narrowed;
        }
    }
    let exact: Vec<&Variant> = pool
        .iter()
        .copied()
        .filter(|v| requested.iter().all(|want| has(v, want)))
        .collect();
    let candidates = if exact.is_empty() { pool } else { exact };
    let count = |v: &Variant| requested.iter().filter(|want| has(v, want)).count();
    let mut best = candidates.first().copied().or(variants.first());
    let mut best_count = best.map_or(0, count);
    for variant in &candidates {
        let n = count(variant);
        if n > best_count {
            best = Some(variant);
            best_count = n;
            continue;
        }
        if n == best_count && variant.default && !best.is_some_and(|b| b.default) {
            best = Some(variant);
        }
    }
    let others: Vec<&Param> = variants
        .iter()
        .find(|v| v.default)
        .map(|v| v.params.iter().collect::<Vec<_>>())
        .unwrap_or_default()
        .into_iter()
        .filter(|p: &&Param| {
            !locked.contains(&p.id.as_str()) && !requested.iter().any(|r| r.id == p.id)
        })
        .collect();
    let with_others = candidates
        .iter()
        .copied()
        .find(|v| count(v) == best_count && others.iter().all(|o| has(v, o)));
    with_others
        .or(best)
        .map(|v| v.params.clone())
        .unwrap_or_default()
}

fn ui_values(entry: &Entry, preferred: Option<&str>) -> Vec<Param> {
    let stored = preferred.map(parse_preset).unwrap_or_default();
    let default = entry
        .variants
        .iter()
        .find(|v| v.default)
        .or(entry.variants.first());
    let mut requested = Vec::new();
    for control in controls(entry) {
        let stored_value = param_value(&stored, &control.id).or_else(|| {
            (control.id == REASONING)
                .then(|| param_value(&stored, EFFORT))
                .flatten()
        });
        if let Some(value) = stored_value.filter(|v| control.choices.iter().any(|c| c.value == *v))
        {
            requested.push(Param::new(&control.id, value));
            continue;
        }
        if is_intensity(&control.id) {
            let values: Vec<&str> = control.choices.iter().map(|c| c.value.as_str()).collect();
            requested.push(Param::new(&control.id, &highest_effort(&values)));
            continue;
        }
        if control.id == FAST {
            requested.push(Param::new(&control.id, &fast_value(&control.choices)));
            continue;
        }
        if let Some(value) = default
            .and_then(|v| param_value(&v.params, &control.id))
            .filter(|v| control.choices.iter().any(|c| c.value == *v))
        {
            requested.push(Param::new(&control.id, value));
            continue;
        }
        if let Some(first) = control.choices.first() {
            requested.push(Param::new(&control.id, &first.value));
        }
    }
    requested
}

pub fn resolve_preset_key(entry: &Entry, preferred: Option<&str>, locked: &[&str]) -> String {
    let requested = ui_values(entry, preferred);
    preset_key(&matching_variant_params(entry, &requested, locked))
}

pub fn api_selection(entry: &Entry, params: &[Param], locked: &[&str]) -> Selection {
    if !entry.api.is_empty() {
        let requested = preset_key(params);
        let resolved = resolve_preset_key(entry, Some(&requested), locked);
        let fallback = resolve_preset_key(entry, None, &[]);
        let find = |key: &str| entry.api.iter().find(|(k, _)| k == key).map(|(_, s)| s);
        if let Some(selected) = find(&requested)
            .or_else(|| find(&resolved))
            .or_else(|| find(&fallback))
        {
            return selected.clone();
        }
        if let Some((_, first)) = entry.api.first() {
            return first.clone();
        }
    }
    let complete = resolve_preset_key(entry, Some(&preset_key(params)), locked);
    Selection {
        id: entry.id.clone(),
        params: preset_params(entry, &complete),
    }
}

pub fn chosen(entry: &Entry, stored: Option<&str>) -> Vec<Param> {
    parse_preset(&resolve_preset_key(entry, stored, &[]))
}

pub fn choose(entry: &Entry, current: &[Param], id: &str, value: &str) -> String {
    let mut next: Vec<Param> = current.iter().filter(|p| p.id != id).cloned().collect();
    next.push(Param::new(id, value));
    let selection = api_selection(entry, &next, &[id]);
    if entry.api.is_empty() {
        preset_key(&selection.params)
    } else {
        resolve_preset_key(entry, Some(&preset_key(&next)), &[id])
    }
}

pub fn cli_model(selection: &Selection) -> String {
    let mut slug = selection.id.clone();
    if param_value(&selection.params, THINKING) == Some("true") {
        slug.push_str("-thinking");
    }
    if let Some(effort) = selection
        .params
        .iter()
        .find(|p| is_intensity(&p.id))
        .map(|p| p.value.as_str())
    {
        slug.push('-');
        slug.push_str(if effort == "extra-high" {
            "xhigh"
        } else {
            effort
        });
    }
    if param_value(&selection.params, FAST) == Some("true") {
        slug.push_str("-fast");
    }
    slug
}

pub const CLI_PROGRAMS: [&str; 2] = ["cursor-agent", "agent"];

pub fn cli_versions_dir(windows: bool, var: impl Fn(&str) -> Option<String>) -> Option<PathBuf> {
    if windows {
        var("LOCALAPPDATA").map(|dir| PathBuf::from(dir).join("cursor-agent").join("versions"))
    } else {
        var("HOME").map(|home| {
            PathBuf::from(home)
                .join(".local")
                .join("share")
                .join("cursor-agent")
                .join("versions")
        })
    }
}

pub fn cli_launcher(windows: bool) -> &'static str {
    if windows {
        "cursor-agent.cmd"
    } else {
        "cursor-agent"
    }
}

fn version_order(name: &str) -> Option<Vec<u32>> {
    let mut parts = name.split('-');
    let date = parts
        .next()?
        .split('.')
        .map(|part| part.parse().ok())
        .collect::<Option<Vec<u32>>>()?;
    let rest: Vec<&str> = parts.collect();
    let time = match rest.len() {
        1 => vec![0, 0, 0],
        4 => rest[..3]
            .iter()
            .map(|part| part.parse().ok())
            .collect::<Option<Vec<u32>>>()?,
        _ => return None,
    };
    (date.len() == 3).then(|| [date, time].concat())
}

pub fn newest_cli(versions: &Path, launcher: &str) -> Option<PathBuf> {
    std::fs::read_dir(versions)
        .ok()?
        .filter_map(|entry| {
            let entry = entry.ok()?;
            let name = entry.file_name().into_string().ok()?;
            let order = version_order(&name)?;
            let path = entry.path().join(launcher);
            path.is_file().then_some((order, name, path))
        })
        .max()
        .map(|(_, _, path)| path)
}

pub fn cli_program(
    installed: impl Fn(&str) -> bool,
    versions: Option<&Path>,
    launcher: &str,
) -> String {
    if let Some(path) = versions.and_then(|dir| newest_cli(dir, launcher)) {
        return path.to_string_lossy().into_owned();
    }
    CLI_PROGRAMS
        .into_iter()
        .find(|program| installed(program))
        .unwrap_or(CLI_PROGRAMS[0])
        .to_owned()
}

pub fn cli_here(installed: impl Fn(&str) -> bool, versions: Option<&Path>, launcher: &str) -> bool {
    versions.and_then(|dir| newest_cli(dir, launcher)).is_some()
        || CLI_PROGRAMS.into_iter().any(installed)
}

pub fn cli_result(stdout: &str) -> Option<Value> {
    stdout.lines().rev().find_map(|line| {
        let line = line.trim().trim_start_matches('\u{feff}');
        let value: Value = serde_json::from_str(line).ok()?;
        value
            .get("result")
            .is_some_and(Value::is_string)
            .then_some(value)
    })
}

const PROJECT_PERMISSIONS: &str = r#"{"permissions":{"allow":[],"deny":["Shell(*)","Read(**)","Read(/**)","Write(**)","Mcp(*:*)"]}}"#;

pub fn fence(dir: &Path) -> std::io::Result<()> {
    let project = dir.join(".cursor");
    std::fs::create_dir_all(&project)?;
    std::fs::write(project.join("cli.json"), PROJECT_PERMISSIONS)
}

pub const CLI_ARGS: [&str; 10] = [
    "-p",
    "--output-format",
    "stream-json",
    "--stream-partial-output",
    "--trust",
    "--single-turn",
    "--disable-indexing",
    "--disable-auto-update",
    "--allowed-tools",
    "web_search_tool_call,web_fetch_tool_call,fetch_tool_call,x_search_tool_call",
];

pub fn without_tool_limit(args: &mut Vec<String>) {
    if let Some(at) = args.iter().position(|arg| arg == "--allowed-tools") {
        args.drain(at..(at + 2).min(args.len()));
    }
}

pub fn image_args(prompt: &str, wsl: bool) -> Vec<String> {
    crate::files::sent_images(prompt)
        .into_iter()
        .flat_map(|image| {
            let path = image.path.display().to_string();
            let path = match wsl {
                true => crate::stage::wsl_form(&path).unwrap_or(path),
                false => path,
            };
            ["--image".to_owned(), path]
        })
        .collect()
}

#[derive(Debug, Default)]
pub struct CliStream {
    text: String,
    calls: String,
    before: String,
    view: String,
    doing: Calls,
    used_own_tools: bool,
    streamed: bool,
    open: Vec<(String, String)>,
    session: Option<String>,
    result: Option<Value>,
}

impl CliStream {
    pub fn line(&mut self, line: &str) -> bool {
        let line = line.trim().trim_start_matches('\u{feff}');
        let Ok(event) = serde_json::from_str::<Value>(line) else {
            return true;
        };
        if let Some(session) = event.get("session_id").and_then(Value::as_str) {
            self.session = Some(session.to_owned());
        }
        match event.get("type").and_then(Value::as_str) {
            Some("result") if event.get("result").is_some_and(Value::is_string) => {
                let mut event = event;
                if self.used_own_tools {
                    let last = match self.streamed {
                        true => self.text.as_str(),
                        false => event["result"].as_str().unwrap_or_default(),
                    };
                    event["result"] = Value::String(format!("{}{last}", self.calls));
                }
                self.result = Some(event);
                true
            }
            Some("tool_call") => {
                let id = event["call_id"].as_str().unwrap_or_default();
                if event.get("subtype").and_then(Value::as_str) == Some("completed") {
                    self.doing.end(id);
                    self.open.retain(|(open, _)| open != id);
                }
                if event.get("subtype").and_then(Value::as_str) == Some("started") {
                    let (kind, target) = own_call(&event["tool_call"]);
                    self.doing.start(id, kind, target);
                    self.open.retain(|(open, _)| open != id);
                    self.open
                        .push((id.to_owned(), own_name(&event["tool_call"])));
                    self.used_own_tools = true;
                    self.streamed = true;
                    self.calls.push_str(&fenced_calls(&self.text));
                    self.before = self.joined(&prose(&self.text));
                    self.text.clear();
                    self.look();
                }
                true
            }
            Some("assistant") => {
                let delta =
                    event.get("timestamp_ms").is_some() && event.get("model_call_id").is_none();
                if delta {
                    if let Some(parts) = event["message"]["content"].as_array() {
                        for part in parts {
                            if let Some(text) = part["text"].as_str() {
                                self.text.push_str(text);
                                self.streamed = true;
                                self.doing.wrote();
                                self.look();
                            }
                        }
                    }
                }
                false
            }
            Some("thinking") => {
                self.doing.think();
                false
            }
            Some("user") => false,
            _ => true,
        }
    }

    fn look(&mut self) {
        self.view = self.joined(&writing(&self.text));
    }

    fn joined(&self, now: &str) -> String {
        format!("{}\n\n{now}", self.before).trim().to_owned()
    }

    pub fn shown(&self) -> &str {
        &self.view
    }

    pub fn result(&self) -> Option<&Value> {
        self.result.as_ref()
    }

    pub fn session(&self) -> Option<&str> {
        self.session.as_deref()
    }

    pub fn used_own_tools(&self) -> bool {
        self.used_own_tools
    }

    pub fn carry_on(&self) -> Self {
        Self {
            calls: format!("{}{}", self.calls, fenced_calls(&self.text)),
            before: self.view.clone(),
            view: self.view.clone(),
            used_own_tools: true,
            ..Self::default()
        }
    }

    pub fn cut_off(&self) -> String {
        match self.open.last() {
            Some((_, tool)) if !tool.is_empty() => CliTrouble::InTool(tool),
            _ if !self.view.is_empty() => CliTrouble::CutShort,
            _ => CliTrouble::Silent,
        }
        .headline()
    }
}

impl crate::shell::Follow for CliStream {
    fn line(&mut self, line: &str) -> bool {
        CliStream::line(self, line)
    }

    fn shown(&self) -> &str {
        CliStream::shown(self)
    }

    fn done(&self) -> bool {
        self.result.is_some()
    }

    fn doing(&self) -> Option<&str> {
        self.doing.now()
    }
}

fn own_name(call: &Value) -> String {
    let Some((kind, body)) = call.as_object().and_then(|call| call.iter().next()) else {
        return String::new();
    };
    ["toolName", "name"]
        .iter()
        .find_map(|key| body["args"][*key].as_str())
        .unwrap_or_else(|| kind.trim_end_matches("ToolCall"))
        .to_owned()
}

fn own_call(call: &Value) -> (Kind, Option<&str>) {
    let Some((name, body)) = call.as_object().and_then(|call| call.iter().next()) else {
        return (Kind::Other, None);
    };
    let kind = match name.as_str() {
        "readToolCall" => Kind::Read,
        "writeToolCall" | "editToolCall" => Kind::Edit,
        "deleteToolCall" => Kind::Delete,
        "shellToolCall" => Kind::Execute,
        "grepToolCall" | "globToolCall" | "lsToolCall" | "semSearchToolCall" => Kind::Search,
        "webFetchToolCall" | "webSearchToolCall" => Kind::Fetch,
        _ => Kind::Other,
    };
    let asked = [
        "pattern",
        "globPattern",
        "query",
        "searchTerm",
        "url",
        "path",
    ];
    let target = asked.iter().find_map(|key| body["args"][*key].as_str());
    (kind, target)
}

pub(crate) fn closed(text: &str) -> usize {
    let open = format!("```{}", crate::wire::CURSOR_FENCE);
    let mut at = 0;
    while let Some(start) = text[at..].find(&open) {
        let inside = at + start + open.len();
        let Some(end) = text[inside..].find("```") else {
            return at + start;
        };
        at = inside + end + 3;
    }
    text.len()
}

pub(crate) fn writing(text: &str) -> String {
    prose(crate::fence::settled(text))
}

pub(crate) fn prose(text: &str) -> String {
    let open = format!("```{}", crate::wire::CURSOR_FENCE);
    let mut shown = String::new();
    let mut rest = &text[..closed(text)];
    while let Some(start) = rest.find(&open) {
        shown.push_str(&rest[..start]);
        let inside = &rest[start + open.len()..];
        rest = inside.find("```").map_or("", |end| &inside[end + 3..]);
    }
    shown.push_str(rest);
    crate::fence::without_empty(&shown).trim().to_owned()
}

pub(crate) fn fenced_calls(text: &str) -> String {
    let open = format!("```{}", crate::wire::CURSOR_FENCE);
    let mut kept = String::new();
    let mut rest = text;
    while let Some(start) = rest.find(&open) {
        let after = &rest[start + open.len()..];
        let Some(end) = after.find("```") else {
            break;
        };
        kept.push_str(&open);
        kept.push_str(&after[..end + 3]);
        kept.push('\n');
        rest = &after[end + 3..];
    }
    kept
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CliTrouble<'a> {
    Untrusted,
    Outdated,
    Login,
    NoModel(&'a str),
    Failed,
    Silent,
    CutShort,
    InTool(&'a str),
}

impl CliTrouble<'_> {
    pub fn headline(self) -> String {
        match self {
            Self::Untrusted => {
                say!("Grok Build の CLI が作業フォルダーを信頼済みにできませんでした").into()
            }
            Self::Outdated => say!(
                "Grok Build の CLI が古いため起動できませんでした。cursor-agent update で更新してください"
            )
            .into(),
            Self::Login => say!("Grok Build の CLI のログインが通りませんでした。「設定」の Grok Build の API キーを確認してください")
                .into(),
            Self::NoModel(model) => say!(
                "Grok Build ではモデル {model} を使えません。「設定」の「モデル」で選び直してください",
                model
            ),
            Self::Failed => say!("Grok Build の CLI が失敗しました。").into(),
            Self::Silent => {
                say!("Grok Build の CLI から返事を受け取れませんでした。もう一度送ってください。").into()
            }
            Self::CutShort => {
                say!("Grok Build の CLI が返事の途中で終わりました。もう一度送ってください。").into()
            }
            Self::InTool(tool) => say!(
                "Grok Build の CLI が「{tool}」の実行中に終わりました。もう一度送ってください。",
                tool
            ),
        }
    }

    pub fn shows(self, error: &str) -> bool {
        crate::brief(error) == self.headline()
    }
}

pub fn cli_failure(code: Option<i32>, output: &str) -> String {
    if output.contains("Workspace Trust Required") || output.contains("Failed to trust workspace") {
        return CliTrouble::Untrusted.headline();
    }
    if output.contains("unknown option") {
        return CliTrouble::Outdated.headline();
    }
    if output.contains("Authentication required") {
        return CliTrouble::Login.headline();
    }
    if let Some(rest) = output.split("Cannot use this model: ").nth(1) {
        let model = rest
            .split(". Available models")
            .next()
            .unwrap_or(rest)
            .trim();
        return CliTrouble::NoModel(model).headline();
    }
    crate::fault(
        &CliTrouble::Failed.headline(),
        say!(
            "終了コード {code}\n{output}",
            code = code.map_or(say!("なし"; "exit code").to_owned(), |c| c.to_string()),
            output
        ),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::sync::{Arc, Mutex};

    fn api_payload() -> Value {
        json!({"items": [
            {"id": "q7xk2mvp", "displayName": "Q7xk 2mvp",
             "parameters": [
                {"id": "effort", "displayName": "Effort",
                 "values": [{"value": "low"}, {"value": "xhigh", "displayName": "Extra High"}]},
                {"id": "fast", "displayName": "Fast", "values": [{"value": "true"}, {"value": "false"}]}],
             "variants": [
                {"params": [{"id": "effort", "value": "low"}, {"id": "fast", "value": "false"}]},
                {"params": [{"id": "effort", "value": "low"}, {"id": "fast", "value": "true"}]},
                {"params": [{"id": "effort", "value": "xhigh"}, {"id": "fast", "value": "false"}],
                 "isDefault": true},
                {"params": [{"id": "effort", "value": "xhigh"}, {"id": "fast", "value": "true"}]}]},
            {"id": "h3nd8wzr-high", "displayName": "H3nd 8wzr High"},
            {"id": "h3nd8wzr-xhigh-fast", "displayName": "H3nd 8wzr Extra High Fast"},
            {"id": "h3nd8wzr-low", "displayName": "H3nd 8wzr (Low)"},
            {"id": "b5tc", "displayName": "B5tc"},
        ]})
    }

    #[test]
    fn the_cursor_cli_is_given_each_attached_image_by_its_path() {
        let dir = tempfile::tempdir().unwrap();
        let bytes = b"\x89PNG\r\n\x1a\nq7xk2mvp".to_vec();
        let hash = malakt_core::attachment::hash_of(&bytes);
        let path = dir.path().join(&hash[..16]).join("y9fz3wqd.png");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, &bytes).unwrap();
        let path = path.display().to_string();
        let prompt = format!(
            "- 「y9fz3wqd.png」（image/png、16 B）: 画像として添付しています。パス: {path}"
        );
        assert_eq!(image_args(&prompt, false), ["--image".to_owned(), path]);
        assert_eq!(image_args("q7xk2mvp", false), Vec::<String>::new());
    }

    #[test]
    fn the_catalog_is_read_with_the_key_as_basic_auth() {
        let asked = Arc::new(Mutex::new(Vec::new()));
        let seen = asked.clone();
        let get = move |url: &str, headers: &[(&'static str, String)]| {
            seen.lock()
                .unwrap()
                .push((url.to_owned(), headers.to_vec()));
            Ok(api_payload().to_string())
        };
        let entries = catalog("k9vt4bqe", &get).unwrap();
        assert_eq!(
            entries
                .iter()
                .map(|e| (e.id.as_str(), e.label.as_str()))
                .collect::<Vec<_>>(),
            [
                ("b5tc", "B5tc"),
                ("h3nd8wzr", "H3nd 8wzr"),
                ("q7xk2mvp", "Q7xk 2mvp")
            ]
        );
        let model = catalog_model(entries[2].clone());
        assert_eq!(
            (model.id.as_str(), model.name.as_deref()),
            ("q7xk2mvp", Some("Q7xk 2mvp"))
        );
        assert_eq!(model.cursor.as_ref(), Some(&entries[2]));
        let asked = asked.lock().unwrap();
        assert_eq!(asked[0].0, "https://api.cursor.com/v1/models");
        assert!(asked[0]
            .1
            .contains(&("authorization", "Basic azl2dDRicWU6".to_owned())));
    }

    #[test]
    fn a_model_with_parameters_offers_effort_and_fast() {
        let entries = parse_catalog(&api_payload()).unwrap();
        let entry = entries.iter().find(|e| e.id == "q7xk2mvp").unwrap();
        let controls = controls(entry);
        assert_eq!(
            controls
                .iter()
                .map(|c| (c.id.as_str(), c.label.as_str(), c.switch))
                .collect::<Vec<_>>(),
            [("effort", "Effort", false), ("fast", "Fast", true)]
        );
        assert_eq!(
            controls[0]
                .choices
                .iter()
                .map(|c| value_label(&controls[0], &c.value))
                .collect::<Vec<_>>(),
            ["low", "Extra High"]
        );
        assert_eq!(value_label(&controls[1], "true"), "Fast");
        assert_eq!(value_label(&controls[1], "false"), "Standard");
        let thinking = Control {
            id: "thinking".into(),
            label: "Thinking".into(),
            switch: true,
            choices: Vec::new(),
        };
        assert_eq!(value_label(&thinking, "true"), "Thinking");
        assert_eq!(value_label(&thinking, "false"), "Thinking なし");
        assert_eq!(
            entry.variants[0].label,
            "Q7xk 2mvp　Effort: low　Fast: false"
        );

        let first = chosen(entry, None);
        assert_eq!(preset_key(&first), "effort=xhigh,fast=false");
        let fast = choose(entry, &first, "fast", "true");
        assert_eq!(fast, "effort=xhigh,fast=true");
        let low = choose(entry, &parse_preset(&fast), "effort", "low");
        assert_eq!(low, "effort=low,fast=true");
        let selection = api_selection(entry, &chosen(entry, Some(&low)), &[]);
        assert_eq!(selection.id, "q7xk2mvp");
        assert_eq!(cli_model(&selection), "q7xk2mvp-low-fast");
        assert_eq!(
            cli_model(&api_selection(entry, &first, &[])),
            "q7xk2mvp-xhigh"
        );
    }

    #[test]
    fn models_named_with_effort_and_fast_become_one_family() {
        let entries = parse_catalog(&api_payload()).unwrap();
        let family = entries.iter().find(|e| e.id == "h3nd8wzr").unwrap();
        let controls = controls(family);
        assert_eq!(
            controls
                .iter()
                .map(|c| (
                    c.id.as_str(),
                    c.choices
                        .iter()
                        .map(|x| x.value.as_str())
                        .collect::<Vec<_>>()
                ))
                .collect::<Vec<_>>(),
            [
                ("effort", vec!["low", "high", "xhigh"]),
                ("fast", vec!["false", "true"])
            ]
        );
        let first = chosen(family, None);
        assert_eq!(preset_key(&first), "effort=high,fast=false");
        assert_eq!(
            cli_model(&api_selection(family, &first, &[])),
            "h3nd8wzr-high"
        );
        let fast = choose(family, &first, "fast", "true");
        assert_eq!(fast, "effort=xhigh,fast=true");
        assert_eq!(
            cli_model(&api_selection(family, &parse_preset(&fast), &[])),
            "h3nd8wzr-xhigh-fast"
        );
        let low = choose(family, &parse_preset(&fast), "effort", "low");
        assert_eq!(low, "effort=low,fast=false");
        assert_eq!(
            cli_model(&api_selection(family, &parse_preset(&low), &[])),
            "h3nd8wzr-low"
        );
        let plain = entries.iter().find(|e| e.id == "b5tc").unwrap();
        assert!(super::controls(plain).is_empty());
        assert_eq!(
            cli_model(&api_selection(plain, &chosen(plain, None), &[])),
            "b5tc"
        );
    }

    #[test]
    fn the_cursor_cli_is_started_as_cursor_agent_before_agent() {
        assert_eq!(cli_program(|_| true, None, "cursor-agent"), "cursor-agent");
        assert_eq!(cli_program(|p| p == "agent", None, "cursor-agent"), "agent");
        assert_eq!(
            cli_program(|p| p == "cursor-agent", None, "cursor-agent"),
            "cursor-agent"
        );
        assert_eq!(cli_program(|_| false, None, "cursor-agent"), "cursor-agent");
    }

    #[test]
    fn a_cursor_in_its_versions_folder_or_on_the_path_counts_as_here() {
        let dir = tempfile::tempdir().unwrap();
        let version = dir.path().join("2026.12.10-8b2e4d1");
        std::fs::create_dir_all(&version).unwrap();
        std::fs::write(version.join("cursor-agent"), "").unwrap();
        let here = |installed: &str, versions: Option<&Path>| {
            cli_here(|p| p == installed, versions, "cursor-agent")
        };
        assert!(here("", Some(dir.path())));
        assert!(here("agent", None));
        assert!(!here("", None));
    }

    #[test]
    fn the_newest_installed_cursor_cli_is_started_from_its_versions_folder() {
        let dir = tempfile::tempdir().unwrap();
        for windows in [false, true] {
            let launcher = cli_launcher(windows);
            let versions = dir.path().join(launcher);
            for name in [
                "2026.12.9-3f9a1c7",
                "2026.12.10-8b2e4d1",
                "2026.12.10-04-12-33-c5d7e9a",
                "2026.11.30-23-59-59-a1b2c3d",
            ] {
                std::fs::create_dir_all(versions.join(name)).unwrap();
                std::fs::write(versions.join(name).join(launcher), "").unwrap();
            }
            std::fs::create_dir_all(versions.join("2026.12.11-6e8f0a2")).unwrap();
            std::fs::create_dir_all(versions.join(".tmp-2026.12.12-9d1b3c5-1")).unwrap();
            std::fs::write(
                versions.join(".tmp-2026.12.12-9d1b3c5-1").join(launcher),
                "",
            )
            .unwrap();
            let newest = versions.join("2026.12.10-04-12-33-c5d7e9a").join(launcher);
            assert_eq!(newest_cli(&versions, launcher), Some(newest.clone()));
            assert_eq!(
                cli_program(|_| true, Some(&versions), launcher),
                newest.to_string_lossy()
            );
            assert_eq!(
                cli_program(
                    |p| p == "agent",
                    Some(&dir.path().join("q7xk2mvp")),
                    launcher
                ),
                "agent"
            );
        }
        assert_eq!(cli_launcher(true), "cursor-agent.cmd");
        assert_eq!(cli_launcher(false), "cursor-agent");
    }

    #[test]
    fn the_cursor_cli_versions_folder_is_under_local_app_data_or_home() {
        let var = |name: &str| Some(format!("/{name}"));
        assert_eq!(
            cli_versions_dir(true, var),
            Some(
                PathBuf::from("/LOCALAPPDATA")
                    .join("cursor-agent")
                    .join("versions")
            )
        );
        assert_eq!(
            cli_versions_dir(false, var),
            Some(
                PathBuf::from("/HOME")
                    .join(".local")
                    .join("share")
                    .join("cursor-agent")
                    .join("versions")
            )
        );
        assert_eq!(cli_versions_dir(true, |_| None), None);
        assert_eq!(cli_versions_dir(false, |_| None), None);
    }

    #[test]
    fn the_result_line_is_found_among_other_lines() {
        let line =
            json!({"type": "result", "result": "吾輩は猫である。", "session_id": "q7xk2mvp"});
        let only = cli_result(&format!("{line}\n")).unwrap();
        assert_eq!(only["result"], "吾輩は猫である。");
        let with_bom = cli_result(&format!("\u{feff}{line}\r\n")).unwrap();
        assert_eq!(with_bom["session_id"], "q7xk2mvp");
        let noisy = cli_result(&format!("y9fz3wqd\n{line}\nk3vn8rtc\n\n")).unwrap();
        assert_eq!(noisy["result"], "吾輩は猫である。");
        let stream = format!(
            "{}\n{line}\n",
            json!({"type": "assistant", "message": {"content": "名前は"}})
        );
        assert_eq!(cli_result(&stream).unwrap()["type"], "result");
        assert_eq!(cli_result("吾輩は猫である。\n"), None);
    }

    #[test]
    fn known_cli_failures_are_told_in_japanese() {
        let trust = "⚠ Workspace Trust Required\n  Cursor Agent can execute code and access files in this directory.";
        assert!(CliTrouble::Untrusted.shows(&cli_failure(Some(1), trust)));
        let login = "Authentication required. Please run 'agent login' first, or set CURSOR_API_KEY environment variable.";
        assert!(CliTrouble::Login.shows(&cli_failure(Some(1), login)));
        let model = "Cannot use this model: q7xk2mvp. Available models: y9fz3wqd, k3vn8rtc";
        assert!(CliTrouble::NoModel("q7xk2mvp").shows(&cli_failure(Some(1), model)));
        let failed = cli_failure(Some(2), "吾輩は猫である。");
        assert!(CliTrouble::Failed.shows(&failed), "{failed}");
        assert!(failed.ends_with("終了コード 2\n吾輩は猫である。"));
    }

    #[test]
    fn the_stream_shows_the_reply_as_it_comes_and_ends_at_the_result() {
        let mut stream = CliStream::default();
        let delta = |text: &str| {
            json!({"type": "assistant", "message": {"role": "assistant", "content": [{"type": "text", "text": text}]},
                   "session_id": "q7xk2mvp", "timestamp_ms": 1}).to_string()
        };
        let init =
            json!({"type": "system", "subtype": "init", "session_id": "q7xk2mvp"}).to_string();
        assert!(stream.line(&init));
        let echo =
            json!({"type": "user", "message": {"content": [{"type": "text", "text": "吾輩は"}]}})
                .to_string();
        assert!(!stream.line(&echo));
        assert!(!stream.line(&delta("吾輩は")));
        assert!(!stream.line(&delta("猫である。")));
        assert_eq!(stream.shown(), "吾輩は猫である。");
        assert_eq!(crate::shell::Follow::shown(&stream), "吾輩は猫である。");
        let flushed = json!({"type": "assistant", "message": {"content": [{"type": "text", "text": "吾輩は猫である。"}]},
                             "session_id": "q7xk2mvp", "timestamp_ms": 2, "model_call_id": "y9fz3wqd"}).to_string();
        assert!(!stream.line(&flushed));
        assert!(!stream.line(&delta("\n```malakt-tool\n{\"name\": \"list_people\"}\n```")));
        assert_eq!(stream.shown(), "吾輩は猫である。");
        assert!(stream.result().is_none());
        let result = json!({"type": "result", "subtype": "success", "result": "吾輩は猫である。", "session_id": "q7xk2mvp"});
        assert!(stream.line(&result.to_string()));
        assert_eq!(stream.result(), Some(&result));
    }

    #[test]
    fn a_cursor_cli_that_ends_without_an_answer_says_where_it_ended() {
        let mut stream = CliStream::default();
        assert!(CliTrouble::Silent.shows(&stream.cut_off()));
        stream.line(
            &json!({"type": "assistant", "timestamp_ms": 1, "session_id": "q7xk2mvp",
                "message": {"content": [{"text": "吾輩は猫である。"}]}})
            .to_string(),
        );
        assert!(CliTrouble::CutShort.shows(&stream.cut_off()));
        stream.line(
            &json!({"type": "tool_call", "subtype": "started", "call_id": "k3vn8rtc",
                "tool_call": {"mcpToolCall": {"args": {"toolName": "h3nd8wzr"}}}})
            .to_string(),
        );
        assert!(CliTrouble::InTool("h3nd8wzr").shows(&stream.cut_off()));
        assert_eq!(stream.session(), Some("q7xk2mvp"));
    }

    #[test]
    fn a_resumed_cursor_cli_keeps_what_was_already_shown() {
        let mut stream = CliStream::default();
        stream.line(
            &json!({"type": "assistant", "timestamp_ms": 1,
                "message": {"content": [{"text": "吾輩は猫である。"}]}})
            .to_string(),
        );
        let mut resumed = stream.carry_on();
        assert_eq!(resumed.shown(), "吾輩は猫である。");
        resumed.line(
            &json!({"type": "assistant", "timestamp_ms": 2,
                "message": {"content": [{"text": "名前はまだ無い。"}]}})
            .to_string(),
        );
        assert_eq!(resumed.shown(), "吾輩は猫である。\n\n名前はまだ無い。");
    }

    #[test]
    fn a_resumed_cursor_cli_that_only_returns_a_result_keeps_that_answer() {
        let mut resumed = CliStream::default().carry_on();
        resumed.line(&json!({"type": "result", "result": "名前はまだ無い。"}).to_string());
        assert_eq!(resumed.result().unwrap()["result"], "名前はまだ無い。");
    }

    #[test]
    fn a_code_block_closed_right_before_cursors_own_tool_stays_closed() {
        let mut stream = CliStream::default();
        let delta = |text: &str| {
            json!({"type": "assistant", "message": {"content": [{"type": "text", "text": text}]},
                   "timestamp_ms": 1})
            .to_string()
        };
        let started = json!({"type": "tool_call", "subtype": "started"}).to_string();
        stream.line(&delta("```\nls\n```"));
        stream.line(&started);
        assert_eq!(stream.shown(), "```\nls\n```");
        stream.line(&delta("```"));
        stream.line(&started);
        stream.line(&delta("名前は"));
        assert_eq!(stream.shown(), "```\nls\n```\n\n名前は");
    }

    #[test]
    fn text_written_before_cursors_own_tools_is_shown_until_the_reply_and_left_out_of_it() {
        let mut stream = CliStream::default();
        let delta = |text: &str| {
            json!({"type": "assistant", "message": {"content": [{"type": "text", "text": text}]},
                   "session_id": "q7xk2mvp", "timestamp_ms": 1})
            .to_string()
        };
        let started = |id: &str| {
            json!({"type": "tool_call", "subtype": "started", "call_id": id, "session_id": "q7xk2mvp"})
                .to_string()
        };
        let fence = "```malakt-tool\n{\"name\": \"list_people\"}\n```";
        assert!(!stream.line(&delta("吾輩は猫である。")));
        assert!(!stream.line(&delta(&format!("\n{fence}"))));
        assert!(stream.line(&started("k3vn8rtc")));
        assert_eq!(stream.shown(), "吾輩は猫である。");
        let done =
            json!({"type": "tool_call", "subtype": "completed", "call_id": "k3vn8rtc"}).to_string();
        assert!(stream.line(&done));
        assert!(!stream.line(&delta("名前はまだ無い。")));
        assert_eq!(stream.shown(), "吾輩は猫である。\n\n名前はまだ無い。");
        let all = format!("吾輩は猫である。\n{fence}名前はまだ無い。");
        let result = json!({"type": "result", "subtype": "success", "result": all, "session_id": "q7xk2mvp"});
        assert!(stream.line(&result.to_string()));
        let reply =
            crate::wire::parse(crate::wire::Wire::Cursor, stream.result().unwrap()).unwrap();
        assert_eq!(reply.text, "名前はまだ無い。");
        assert_eq!(reply.calls.len(), 1);
        assert_eq!(reply.calls[0].name, "list_people");
        assert_eq!(stream.result().unwrap()["session_id"], "q7xk2mvp");
    }

    #[test]
    fn the_tool_limit_can_be_left_out_of_a_second_start() {
        let mut args = CLI_ARGS.map(String::from).to_vec();
        args.extend(["--resume".to_owned(), "q7xk2mvp".to_owned()]);
        without_tool_limit(&mut args);
        let mut left = CLI_ARGS[..8].to_vec();
        left.extend(["--resume", "q7xk2mvp"]);
        assert_eq!(args, left);
    }

    #[test]
    fn a_tool_the_cli_runs_itself_is_named_until_it_ends() {
        let mut stream = CliStream::default();
        let event = |subtype: &str| {
            json!({"type": "tool_call", "subtype": subtype, "call_id": "k3vn8rtc",
                "tool_call": {"grepToolCall": {"args": {"pattern": "q7xk2mvp"}}}})
            .to_string()
        };
        stream.line(&event("started"));
        assert_eq!(
            crate::shell::Follow::doing(&stream),
            Some("検索中: q7xk2mvp")
        );
        stream.line(&event("completed"));
        assert_eq!(crate::shell::Follow::doing(&stream), Some("考え中"));
    }

    #[test]
    fn the_cli_runs_one_turn_and_streams_json() {
        assert_eq!(
            &CLI_ARGS[..4],
            [
                "-p",
                "--output-format",
                "stream-json",
                "--stream-partial-output"
            ]
        );
        assert!(CLI_ARGS.ends_with(&[
            "--allowed-tools",
            "web_search_tool_call,web_fetch_tool_call,fetch_tool_call,x_search_tool_call"
        ]));
        assert!(CLI_ARGS.contains(&"--trust"));
        assert!(CLI_ARGS.contains(&"--single-turn"));
        assert!(!CLI_ARGS.contains(&"--mode"));
        assert!(!CLI_ARGS.contains(&"--force"));
        let old = cli_failure(Some(1), "error: unknown option '--single-turn'");
        assert!(CliTrouble::Outdated.shows(&old), "{old}");
    }

    #[test]
    fn a_change_of_a_file_by_the_agent_is_told_by_what_it_does() {
        for (name, kind) in [
            ("writeToolCall", Kind::Edit),
            ("editToolCall", Kind::Edit),
            ("deleteToolCall", Kind::Delete),
        ] {
            let call = json!({name: {"args": {"path": "q7xk2mvp"}}});
            assert_eq!(own_call(&call), (kind, Some("q7xk2mvp")), "{name}");
        }
    }
}
