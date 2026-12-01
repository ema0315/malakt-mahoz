//! アプリが落ちた理由を、ファイルに残す。
//!
//! Windows のリリース版はコンソールを持たず、パニックでそのまま終わるので、理由がどこにも出ない。
//! データベースと同じフォルダの `crash.log` に、最後に落ちたときの理由だけを残す（上書きするので増えない）。

use std::path::{Path, PathBuf};

/// 落ちた理由を残すファイルの名前。
pub const FILE: &str = "crash.log";

/// 落ちた理由を残すファイルの場所。データベースと同じフォルダ。
pub fn path(database: &Path) -> PathBuf {
    database.with_file_name(FILE)
}

/// パニックの理由を `crash.log` に残すようにする。アプリの起動のときに呼ぶ。
pub fn record(database: &Path) {
    let file = path(database);
    let before = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let trace = std::backtrace::Backtrace::force_capture();
        // 書けなくても、落ちる途中にできることはない。ターミナルには、このあと前の出し方で出る
        let _ = std::fs::write(&file, report(&info.to_string(), &trace.to_string()));
        before(info);
    }));
}

/// ファイルに残す文。
fn report(panic: &str, trace: &str) -> String {
    format!(
        "{}\nmalakt-mahoz {}\n{panic}\n\n{trace}\n",
        chrono::Local::now().format("%Y-%m-%d %H:%M:%S"),
        env!("CARGO_PKG_VERSION"),
    )
}

#[cfg(test)]
mod tests {
    use super::{path, report, FILE};
    use std::path::Path;

    #[test]
    fn the_report_sits_next_to_the_database() {
        assert_eq!(
            path(Path::new("/data/app/tasks.db")),
            Path::new("/data/app").join(FILE)
        );
    }

    #[test]
    fn the_report_says_what_failed() {
        let text = report("panicked at src/a.rs:1:2:\nalready borrowed", "0: frame");
        assert!(text.contains("src/a.rs:1:2"));
        assert!(text.contains("already borrowed"));
        assert!(text.contains("0: frame"));
        assert!(text.contains(env!("CARGO_PKG_VERSION")));
    }
}
