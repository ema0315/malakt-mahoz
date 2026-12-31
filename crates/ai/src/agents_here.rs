use std::path::PathBuf;
use std::time::UNIX_EPOCH;

use crate::acp::programs;
use crate::provider::Compat;
use crate::shell::{self, Shell};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Place {
    env: &'static str,
    dir: &'static str,
    file: &'static str,
    mark: &'static str,
}

const fn at(env: &'static str, dir: &'static str, file: &'static str) -> Place {
    marked(env, dir, file, "")
}

const fn marked(
    env: &'static str,
    dir: &'static str,
    file: &'static str,
    mark: &'static str,
) -> Place {
    Place {
        env,
        dir,
        file,
        mark,
    }
}

struct Trace {
    id: &'static str,
    signs: &'static [Place],
    uses: &'static [Place],
}

const CONFIG: &str = "XDG_CONFIG_HOME";
const DATA: &str = "XDG_DATA_HOME";
const APPDATA: &str = "APPDATA";
const ROAMING: &str = "AppData/Roaming";

const TRACES: [Trace; 11] = [
    Trace {
        id: "acp-claude",
        signs: &[
            at("CLAUDE_CONFIG_DIR", ".claude", ".credentials.json"),
            marked("CLAUDE_CONFIG_DIR", "", ".claude.json", "\"oauthAccount\""),
        ],
        uses: &[
            at("CLAUDE_CONFIG_DIR", ".claude", "history.jsonl"),
            at("CLAUDE_CONFIG_DIR", ".claude", "projects"),
        ],
    },
    Trace {
        id: "acp-codex",
        signs: &[at("CODEX_HOME", ".codex", "auth.json")],
        uses: &[
            at("CODEX_HOME", ".codex", "history.jsonl"),
            at("CODEX_HOME", ".codex", "sessions"),
        ],
    },
    Trace {
        id: "acp-agy",
        signs: &[at("", ".gemini/antigravity-cli", "history.jsonl")],
        uses: &[
            at("", ".gemini/antigravity-cli", "history.jsonl"),
            at("", ".gemini/antigravity-cli", "conversations"),
        ],
    },
    Trace {
        id: "acp-copilot",
        signs: &[marked("", ".copilot", "config.json", "\"login\"")],
        uses: &[at("", ".copilot", "session-state")],
    },
    Trace {
        id: "acp-cursor",
        signs: &[
            at(CONFIG, ".config", "cursor/auth.json"),
            at(APPDATA, ROAMING, "Cursor/auth.json"),
            at(APPDATA, ROAMING, "Cursor/auth.dpapi"),
            at("GROK_HOME", ".grok", "auth.json"),
            marked(
                "CURSOR_CONFIG_DIR",
                ".cursor",
                "cli-config.json",
                "\"authInfo\"",
            ),
        ],
        uses: &[
            at("CURSOR_CONFIG_DIR", ".cursor", "chats"),
            at(CONFIG, ".config", "cursor/prompt_history.json"),
            at("GROK_HOME", ".grok", "sessions"),
        ],
    },
    Trace {
        id: "acp-grok-v1",
        signs: &[at("GROK_HOME", ".grok", "auth.json")],
        uses: &[at("GROK_HOME", ".grok", "sessions")],
    },
    Trace {
        id: "acp-opencode",
        signs: &[
            at(DATA, ".local/share", "opencode/auth.json"),
            at(DATA, ".local/share", "opencode/opencode.db"),
            at(CONFIG, ".config", "opencode/opencode.json"),
            at(CONFIG, ".config", "opencode/opencode.jsonc"),
        ],
        uses: &[
            at(DATA, ".local/share", "opencode/opencode.db"),
            at(DATA, ".local/share", "opencode/opencode.db-wal"),
        ],
    },
    Trace {
        id: "acp-goose",
        signs: &[
            at(CONFIG, ".config", "goose/config.yaml"),
            at(APPDATA, ROAMING, "Block/goose/config/config.yaml"),
        ],
        uses: &[
            at(DATA, ".local/share", "goose/sessions/sessions.db"),
            at(APPDATA, ROAMING, "Block/goose/sessions/sessions.db"),
        ],
    },
    Trace {
        id: "acp-qwen",
        signs: &[at("", ".qwen", "oauth_creds.json")],
        uses: &[at("", ".qwen", "projects")],
    },
    Trace {
        id: "acp-pi",
        signs: &[at("PI_CODING_AGENT_DIR", ".pi/agent", "auth.json")],
        uses: &[at("PI_CODING_AGENT_DIR", ".pi/agent", "sessions")],
    },
    Trace {
        id: "acp-muse",
        signs: &[marked(CONFIG, ".config", "muse/auth.json", "\"meta\"")],
        uses: &[at(DATA, ".local/share", "muse/sessions")],
    },
];

impl Place {
    fn path(&self) -> Option<PathBuf> {
        let own = std::env::var_os(self.env).filter(|dir| !self.env.is_empty() && !dir.is_empty());
        let dir = match own {
            Some(dir) => PathBuf::from(dir),
            None => dirs::home_dir()?.join(self.dir),
        };
        Some(dir.join(self.file))
    }

    fn changed(&self) -> Option<u64> {
        let path = self.path()?;
        let at = std::fs::metadata(&path).ok()?.modified().ok()?;
        let marked = self.mark.is_empty()
            || std::fs::read_to_string(&path).is_ok_and(|text| text.contains(self.mark));
        marked.then(|| at.duration_since(UNIX_EPOCH).map_or(0, |at| at.as_secs()))
    }

    fn word(&self) -> String {
        let home = match self.dir {
            "" => "$HOME".to_owned(),
            dir => format!("$HOME/{dir}"),
        };
        match self.env {
            "" => format!("\"{home}/{}\"", self.file),
            env => format!("\"${{{env}:-{home}}}/{}\"", self.file),
        }
    }

    fn test(&self) -> String {
        match self.mark {
            "" => format!("[ -e {} ]", self.word()),
            mark => format!("grep -q '{mark}' {} 2>/dev/null", self.word()),
        }
    }
}

fn programs_of(id: &str) -> Vec<String> {
    let agent = Compat::AGENTS.iter().find(|agent| agent.id == id);
    agent.map(|agent| programs(agent.base)).unwrap_or_default()
}

fn latest_first(mut found: Vec<(String, u64)>) -> Vec<String> {
    found.sort_by_key(|(_, used)| std::cmp::Reverse(*used));
    found.into_iter().map(|(id, _)| id).collect()
}

fn ranked(
    installed: impl Fn(&str) -> bool,
    changed: impl Fn(&Place) -> Option<u64>,
) -> Vec<String> {
    let found = TRACES.iter().filter_map(|trace| {
        let ready = trace.signs.iter().any(|sign| changed(sign).is_some())
            && programs_of(trace.id)
                .iter()
                .any(|program| installed(program));
        let used = trace.uses.iter().filter_map(&changed).max();
        ready.then(|| (trace.id.to_owned(), used.unwrap_or(0)))
    });
    latest_first(found.collect())
}

fn script() -> String {
    TRACES
        .iter()
        .map(|trace| {
            let any = |tests: Vec<String>| tests.join(" || ");
            let runs = programs_of(trace.id)
                .iter()
                .map(|program| format!("command -v {program} >/dev/null 2>&1"))
                .collect();
            let signs = trace.signs.iter().map(Place::test).collect();
            let uses: Vec<String> = trace.uses.iter().map(Place::word).collect();
            format!(
                "if {{ {}; }} && {{ {}; }}; then echo \"{} $(stat -c %Y {} 2>/dev/null | sort -n | tail -n 1)\"; fi",
                any(runs),
                any(signs),
                trace.id,
                uses.join(" ")
            )
        })
        .collect::<Vec<_>>()
        .join("\n")
}

pub fn signs_script(id: &str) -> Option<String> {
    let trace = TRACES.iter().find(|trace| trace.id == id)?;
    let signs: Vec<String> = trace.signs.iter().map(Place::test).collect();
    Some(signs.join(" || "))
}

fn told(output: &str) -> Vec<String> {
    let found = output.lines().filter_map(|line| {
        let mut words = line.split_whitespace();
        let id = words.next()?;
        let known = TRACES.iter().any(|trace| trace.id == id);
        let used = words.next().and_then(|at| at.parse().ok()).unwrap_or(0);
        known.then(|| (id.to_owned(), used))
    });
    latest_first(found.collect())
}

fn answered(code: Option<i32>, output: &str) -> Option<Vec<String>> {
    (code == Some(0)).then(|| told(output))
}

pub fn find(shell: &Shell) -> Option<Vec<String>> {
    if !shell.is_wsl() {
        return Some(ranked(shell::installed, Place::changed));
    }
    let failed = |why: &str| eprintln!("{} のエージェントを探せませんでした: {why}", shell.name());
    match shell::run(&shell.spec(&script())) {
        Ok((code, output, all)) => answered(code, &output).or_else(|| {
            failed(&all);
            None
        }),
        Err(error) => {
            failed(&error.to_string());
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(programs: &[&str], files: &[(&str, u64)]) -> Vec<String> {
        ranked(
            |program| programs.contains(&program),
            |place| {
                let name = format!("{}/{}", place.dir, place.file);
                files.iter().find(|(file, _)| *file == name).map(|f| f.1)
            },
        )
    }

    #[test]
    fn signed_in_agents_come_with_the_last_used_one_first() {
        let files = [
            (".claude/.credentials.json", 900),
            (".claude/history.jsonl", 100),
            (".codex/auth.json", 1),
            (".codex/sessions", 300),
            (".grok/auth.json", 1),
            (".grok/sessions", 200),
        ];
        assert_eq!(
            found(&["npx"], &files),
            ["acp-codex", "acp-grok-v1", "acp-claude"]
        );
    }

    #[test]
    fn an_agent_needs_both_its_program_and_its_sign_in() {
        let signed_in = [(".config/cursor/auth.json", 1)];
        assert!(found(&["npx"], &signed_in).is_empty());
        assert_eq!(found(&["agent"], &signed_in), ["acp-cursor"]);
        assert!(found(&["agent", "npx"], &[(".cursor/chats", 1)]).is_empty());
    }

    #[test]
    fn opencode_is_found_without_a_sign_in_once_it_has_run_or_been_configured() {
        for file in [
            ".local/share/opencode/opencode.db",
            ".config/opencode/opencode.json",
            ".config/opencode/opencode.jsonc",
        ] {
            assert_eq!(found(&["opencode"], &[(file, 1)]), ["acp-opencode"]);
        }
    }

    #[test]
    fn agents_without_a_record_of_use_keep_the_order_of_the_list() {
        let files = [(".codex/auth.json", 9), (".claude/.credentials.json", 1)];
        assert_eq!(found(&["npx"], &files), ["acp-claude", "acp-codex"]);
    }

    #[test]
    fn every_built_in_agent_can_be_found() {
        let traced: Vec<&str> = TRACES.iter().map(|trace| trace.id).collect();
        let listed: Vec<&str> = Compat::AGENTS.iter().map(|agent| agent.id).collect();
        assert_eq!(traced, listed);
        assert!(TRACES.iter().all(|t| !programs_of(t.id).is_empty()));
    }

    #[test]
    fn a_search_that_failed_is_not_the_same_as_finding_nothing() {
        assert_eq!(answered(Some(0), ""), Some(Vec::new()));
        assert_eq!(answered(Some(1), ""), None);
        assert_eq!(answered(None, "acp-codex 1\n"), None);
    }

    #[test]
    fn the_answer_of_a_distribution_is_read_past_the_words_of_its_login() {
        let output = "q7xk2mvp 900\nacp-claude 100\nacp-pi \nacp-codex 300\n";
        assert_eq!(told(output), ["acp-codex", "acp-claude", "acp-pi"]);
        let script = script();
        assert!(script.contains("[ -e \"${CODEX_HOME:-$HOME/.codex}/auth.json\" ]"));
        assert!(script
            .contains("grep -q '\"oauthAccount\"' \"${CLAUDE_CONFIG_DIR:-$HOME}/.claude.json\""));
    }

    #[test]
    fn a_sign_in_tells_when_it_changed_only_with_its_mark() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("q7xk2mvp");
        std::fs::write(&path, "zr4n8wdc").unwrap();
        let file = std::fs::File::options().write(true).open(&path).unwrap();
        file.set_modified(UNIX_EPOCH + std::time::Duration::from_secs(4096))
            .unwrap();
        let folder: &'static str =
            Box::leak(dir.path().to_string_lossy().into_owned().into_boxed_str());
        assert_eq!(at("", folder, "q7xk2mvp").changed(), Some(4096));
        assert_eq!(
            marked("", folder, "q7xk2mvp", "zr4n8wdc").changed(),
            Some(4096)
        );
        assert_eq!(marked("", folder, "q7xk2mvp", "h5tq9bsm").changed(), None);
        assert_eq!(at("", folder, "y3fj6ukd").changed(), None);
    }

    #[test]
    fn a_search_outside_wsl_always_answers() {
        assert!(find(&Shell::Cmd).is_some());
    }
}
