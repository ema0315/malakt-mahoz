use std::time::Duration;

pub const HEARD_GRACE: Duration = Duration::from_secs(1);

pub const STILL_RUNNING: &str =
    "コマンドはまだ動いています。止めていません。結果は終わったらこの会話に届きます。\
     ユーザーから続きの発言が届いたので、先にそれを読んでください。";

pub fn ended_report(command: &str, text: &str) -> String {
    format!("裏で実行していたコマンドが終わりました。\nコマンド: {command}\n{text}")
}
