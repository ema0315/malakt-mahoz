#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Cli {
    Claude,
    Agy,
    Pi,
    Codex,
    Cursor,
    OpenCode,
}

impl Cli {
    pub const ALL: [Cli; 6] = [
        Cli::Claude,
        Cli::Agy,
        Cli::Pi,
        Cli::Codex,
        Cli::Cursor,
        Cli::OpenCode,
    ];

    pub fn key(self) -> &'static str {
        match self {
            Cli::Claude => "claude",
            Cli::Agy => "agy",
            Cli::Pi => "pi",
            Cli::Codex => "codex",
            Cli::Cursor => "cursor",
            Cli::OpenCode => "opencode",
        }
    }

    pub fn skill_folders(self) -> &'static [&'static str] {
        use malakt_core::folders::{AGENTS, CLAUDE, CODEX, CURSOR, OPENCODE, PI};
        match self {
            Cli::Claude => &[CLAUDE],
            Cli::Agy => &[],
            Cli::Pi => &[PI, AGENTS],
            Cli::Codex => &[AGENTS, CODEX],
            Cli::Cursor => &[AGENTS, CURSOR, CLAUDE, CODEX],
            Cli::OpenCode => &[OPENCODE, CLAUDE, AGENTS],
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|cli| cli.key() == key)
    }

    pub fn label(self) -> &'static str {
        match self {
            Cli::Claude => "Claude Code",
            Cli::Agy => "Antigravity",
            Cli::Pi => "pi",
            Cli::Codex => "Codex",
            Cli::Cursor => "Grok Build (Unified)",
            Cli::OpenCode => "opencode",
        }
    }

    pub fn program(self) -> &'static str {
        match self {
            Cli::Claude => "claude",
            Cli::Agy => "agy",
            Cli::Pi => "pi",
            Cli::Codex => "codex",
            Cli::Cursor => "agent",
            Cli::OpenCode => "opencode",
        }
    }

    pub fn names_session(self) -> bool {
        matches!(self, Cli::Claude | Cli::Pi)
    }
}

pub const RUN_KEY: &str = "agent_run";

pub fn resume_of(output: &str) -> Option<malakt_core::AgentRun> {
    let value: serde_json::Value = serde_json::from_str(output).ok()?;
    serde_json::from_value(value.get(RUN_KEY)?.clone()).ok()
}

pub fn talks_note(
    runs: &[malakt_core::AgentRun],
    state: impl Fn(&str) -> Option<String>,
) -> Option<String> {
    let mut seen = std::collections::HashSet::new();
    let talks: Vec<String> = runs
        .iter()
        .filter(|run| seen.insert(run.id.as_str()))
        .map(|run| {
            let state = state(&run.id).map_or(String::new(), |state| format!("、{state}"));
            format!("{} の {}（{}{state}）", run.cli, run.id, run.dir)
        })
        .collect();
    (!talks.is_empty()).then(|| {
        format!(
            "この会話で使ったエージェントの CLI の会話（CLI、会話の ID、フォルダー、状態）: {}",
            talks.join("、")
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_is_told_of_agent_talks_when_none_were_used() {
        assert_eq!(talks_note(&[], |_| None), None);
    }
}
