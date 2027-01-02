#[cfg(feature = "desktop")]
pub mod acp;
pub mod acp_options;
#[cfg(feature = "desktop")]
pub mod acp_tools;
#[cfg(feature = "desktop")]
mod acp_trouble;
pub mod advice;
#[cfg(feature = "desktop")]
pub mod agent;
#[cfg(feature = "desktop")]
pub mod agents_here;
#[cfg(feature = "desktop")]
pub mod ansi;
pub mod api;
pub mod app_summary;
#[cfg(all(feature = "reach", feature = "files"))]
pub mod artifact;
#[cfg(feature = "desktop")]
mod av;
#[cfg(feature = "desktop")]
pub use av::in_wsl;
#[cfg(feature = "desktop")]
pub mod chatgpt;
pub mod check;
pub mod cli;
#[cfg(feature = "files")]
pub mod compact;
pub mod context;
pub mod control;
#[cfg(feature = "desktop")]
pub mod cursor;
#[cfg(feature = "desktop")]
pub mod cursor_api;
#[cfg(feature = "desktop")]
pub mod cursor_hook;
#[cfg(feature = "desktop")]
pub mod cursor_sdk;
pub mod doing;
#[cfg(feature = "desktop")]
mod download;

#[cfg(feature = "files")]
pub mod fence;
pub mod files;
#[cfg(feature = "desktop")]
pub mod forge;
pub mod forge_watch;
#[cfg(feature = "files")]
pub mod fresh;
pub mod gauge;
#[cfg(feature = "desktop")]
pub mod github;
#[cfg(feature = "desktop")]
mod handing;
pub mod harm;
#[cfg(feature = "desktop")]
pub mod http;
#[cfg(all(feature = "reach", feature = "files"))]
pub mod imagine;
#[cfg(feature = "reach")]
pub mod inputs;
#[cfg(all(feature = "desktop", any(windows, test)))]
mod job;
#[cfg(feature = "desktop")]
pub mod kept;
#[cfg(feature = "desktop")]
pub mod keys;
pub mod link;
pub mod local;
pub mod moved;
#[cfg(feature = "desktop")]
pub mod page;
pub mod page_files;
#[cfg(feature = "files")]
pub mod pdf;
pub mod peers;
pub mod permit;
pub mod picture;
pub mod pr;
pub mod provider;
pub mod queue;
#[cfg(feature = "reach")]
pub mod reach;
pub mod reply;
pub mod route;
pub mod runs;
#[cfg(feature = "desktop")]
pub mod safekeep;
pub mod script;
pub mod seat;
pub mod settings_patch;
pub mod shelf;
#[cfg(feature = "desktop")]
pub mod shell;
pub mod side;
#[cfg(feature = "desktop")]
pub mod slack;
pub mod speed;
#[cfg(feature = "desktop")]
pub mod stage;
#[cfg(feature = "files")]
pub mod talk;
pub mod toolbox;
pub mod tools;
#[cfg(feature = "desktop")]
pub mod trash;
pub mod upkeep;
pub mod usage;
pub mod view_args;
pub mod watch;
pub mod watched;
#[cfg(feature = "files")]
pub mod wire;

#[cfg(feature = "desktop")]
pub use provider::{Effort, Provider};
#[cfg(feature = "files")]
pub use wire::{Reply, ToolCall, Turn, Wire};

pub const MAX_TOOL_OUTPUT_CHARS: usize = 20_000;

pub fn clip_tail(text: &str, max: usize) -> String {
    let count = text.chars().count();
    if count <= max {
        return text.to_owned();
    }
    let tail: String = text.chars().skip(count - max).collect();
    malakt_words::say!(
        "（長いので先頭の {n} 文字を省略）\n{tail}",
        n = count - max,
        tail
    )
}

pub fn fault(headline: &str, detail: impl std::fmt::Display) -> String {
    let detail = detail.to_string();
    let detail = detail.trim();
    if detail.is_empty() {
        return headline.to_owned();
    }
    format!("{headline}\n{detail}")
}

pub fn brief(error: &str) -> &str {
    error.lines().next().unwrap_or_default().trim_end()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fault_shows_only_its_headline() {
        let error = fault("サーバーがエラーを返しました。", "q7xk2mvp y9fz3wqd");
        assert_eq!(error, "サーバーがエラーを返しました。\nq7xk2mvp y9fz3wqd");
        assert_eq!(brief(&error), "サーバーがエラーを返しました。");
        assert_eq!(fault("吾輩は猫である。", " "), "吾輩は猫である。");
        assert_eq!(brief("吾輩は猫である。"), "吾輩は猫である。");
    }

    #[test]
    fn clip_keeps_the_tail_on_char_boundaries() {
        assert_eq!(clip_tail("ある名", 3), "ある名");
        let clipped = clip_tail("ある名前は", 2);
        assert!(clipped.ends_with("前は"));
        assert!(clipped.contains("3 文字を省略"));
    }
}
