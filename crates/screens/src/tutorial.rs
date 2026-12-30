use malakt_core::{
    tutorial::{guide_url, Progress, Step},
    Store,
};
use malakt_words::{lang, Lang};
use serde::Deserialize;
use serde_json::{json, Map, Value};

const AGENTS: [&str; 5] = [
    "acp-claude",
    "acp-codex",
    "acp-agy",
    "acp-cursor",
    "acp-grok-v1",
];

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Turn {
    Start,
    Close,
    Sent,
}

pub fn turn(s: &mut Store, turn: Turn) -> malakt_core::Result<()> {
    let mut progress = s.tutorial()?;
    match turn {
        Turn::Start => progress.start(s.tutorial_counts()?),
        Turn::Close => progress.close(),
        Turn::Sent => {
            progress.mark(Step::Choose);
            progress.mark(Step::Send);
        }
    }
    s.save_tutorial(&progress)
}

pub fn watch(s: &mut Store) -> malakt_core::Result<()> {
    let mut progress = s.tutorial().unwrap_or_default();
    if progress.on && progress.observe(s.tutorial_counts()?) {
        s.save_tutorial(&progress)?;
    }
    Ok(())
}

pub fn shown(s: &Store) -> malakt_core::Result<Value> {
    let mut progress: Progress = s.tutorial().unwrap_or_default();
    if progress.on {
        progress.observe(s.tutorial_counts()?);
    }
    let japanese = lang() == Lang::Ja;
    let guides: Map<String, Value> = AGENTS
        .iter()
        .filter(|_| progress.on)
        .filter_map(|id| Some(((*id).to_owned(), json!(guide_url(id, japanese)?))))
        .collect();
    let task = progress.task_step().map(|step| match step {
        Step::CompleteTask => "complete",
        _ => "add",
    });
    let bot = progress.bot_step().map(|step| match step {
        Step::Choose => "choose",
        _ => "send",
    });
    Ok(json!({
        "offered":!progress.answered,"on":progress.on,"task":task,"bot":bot,"guides":guides
    }))
}
