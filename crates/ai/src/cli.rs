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
            Cli::Cursor => "Cursor",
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
