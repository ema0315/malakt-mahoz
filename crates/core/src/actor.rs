//! 誰が変えたか。タスクの作成者・最終更新者、変更履歴の 1 件、コメントに付ける。
//!
//! データベースには 1 つの文字列で置く（[`Actor::as_string`]）。空は「記録する前の変更」で、
//! 誰がしたか分からない。

use serde::{Deserialize, Serialize};

use crate::caldav::Kind;
use crate::model::Id;

/// 名前として残す文字数の上限。外から来る名前（MCP の相手の名前など）を切り詰める。
const MAX_NAME_CHARS: usize = 60;

#[derive(Debug, Clone, PartialEq, Eq, Hash, Default)]
pub enum Actor {
    /// 記録する前の変更。
    Unknown,
    /// アプリの画面を使っている自分。
    #[default]
    Me,
    /// 完了チケットで報告した人。`None` は担当者を決めずに発行したチケット。
    Ticket(Option<Id>),
    /// アプリの中の AI。`name` は AI の名前（Claude など）、`run` は自動で始めた実行の種類
    /// （GitHub の定期チェックなど）。チャットで頼んだときは `None`。
    Ai { name: String, run: Option<String> },
    /// MCP でつないだ外のエージェント。名前は相手が名乗ったもの。
    Agent(String),
    /// `malakt-mahoz call` などのコマンド。
    Command,
    /// OS のリマインダーで完了にした・戻した自分。
    Reminders,
    /// 繰り返しで、アプリが次の回を作った。
    Repeat,
    /// 定時タスクで、アプリがタスクを作った。
    Schedule,
    /// CalDAV のサーバーから受け取った変更。名前はサーバー（`ホスト名`）。
    Sync(String),
    /// プラグイン。名前はマニフェストの `name`。
    Plugin(String),
    /// AI bot がしたこと。bot 自身の会話（`via` は [`Actor::Ai`]）のほか、bot が起こした
    /// エージェントの CLI が MCP（[`Actor::Agent`]）やコマンド（[`Actor::Command`]）でしたことも、
    /// その bot のものにする。`name` は、したときの bot の名前（bot を消したあとに出す）。
    Bot {
        id: Id,
        name: String,
        via: Box<Actor>,
    },
}

/// 同期の名前のうち、CalDAV でないサービスのもの（`notion:チーム` など）の、サービスと名前。
/// `host:8080` のようなポート付きのホスト名は CalDAV のまま。
fn service_of(name: &str) -> Option<(Kind, &str)> {
    let (tag, rest) = name.split_once(':')?;
    let kind = Kind::from_tag(tag)?;
    (rest.is_empty() || !rest.chars().all(|c| c.is_ascii_digit())).then_some((kind, rest))
}

/// 名前から、改行などの制御文字を除き、長すぎる分を切る。
fn clean(name: &str) -> String {
    name.chars()
        .filter(|c| !c.is_control() && *c != '|')
        .take(MAX_NAME_CHARS)
        .collect::<String>()
        .trim()
        .to_owned()
}

impl Actor {
    pub fn ai(name: &str, run: Option<&str>) -> Self {
        Actor::Ai {
            name: clean(name),
            run: run.map(clean).filter(|r| !r.is_empty()),
        }
    }

    /// CalDAV のサーバー。
    pub fn sync(name: &str) -> Self {
        Actor::Sync(clean(name))
    }

    /// CalDAV でないサービス。`name` は Notion ならワークスペース、Redmine ならサーバーのホスト名。
    pub fn service(kind: Kind, name: &str) -> Self {
        Actor::Sync(clean(&format!("{}:{name}", kind.tag())))
    }

    /// プラグイン。
    pub fn plugin(name: &str) -> Self {
        Actor::Plugin(clean(name))
    }

    /// 外のエージェント。名乗らなかったら「外部エージェント」と出す。
    pub fn agent(name: &str) -> Self {
        Actor::Agent(clean(name))
    }

    /// AI bot `id`（名前は `name`）がしたこと。`self` は実際に動いたもの（AI、MCP、コマンド）。
    /// もう bot のものなら、bot を付け替える。ID が空なら、そのまま返す。
    pub fn by_bot(self, id: &str, name: &str) -> Self {
        let id = clean(id);
        if id.is_empty() {
            return self;
        }
        let via = match self {
            Actor::Bot { via, .. } => via,
            other => Box::new(other),
        };
        Actor::Bot {
            id,
            name: clean(name),
            via,
        }
    }

    /// AI bot がしたことなら、その bot の ID。
    pub fn bot_id(&self) -> Option<&str> {
        match self {
            Actor::Bot { id, .. } => Some(id),
            _ => None,
        }
    }

    /// AI bot がしたことなら、実際に動いたもの。ほかは自分。
    pub fn via(&self) -> &Actor {
        match self {
            Actor::Bot { via, .. } => via,
            other => other,
        }
    }

    pub fn as_string(&self) -> String {
        match self {
            Actor::Unknown => String::new(),
            Actor::Me => "me".into(),
            Actor::Ticket(person) => format!("ticket:{}", person.as_deref().unwrap_or_default()),
            Actor::Ai { name, run: None } => format!("ai:{name}"),
            Actor::Ai {
                name,
                run: Some(run),
            } => format!("ai:{name}|{run}"),
            Actor::Agent(name) => format!("mcp:{name}"),
            Actor::Command => "cli".into(),
            Actor::Reminders => "reminders".into(),
            Actor::Repeat => "repeat".into(),
            Actor::Schedule => "schedule".into(),
            Actor::Sync(name) => format!("sync:{name}"),
            Actor::Plugin(name) => format!("plugin:{name}"),
            Actor::Bot { id, name, via } => format!("bot:{id}|{name}|{}", via.as_string()),
        }
    }

    /// 知らない形は、誰がしたか分からないものとして読む。
    pub fn parse(s: &str) -> Self {
        match s.split_once(':') {
            None => match s {
                "me" => Actor::Me,
                "cli" => Actor::Command,
                "reminders" => Actor::Reminders,
                "repeat" => Actor::Repeat,
                "schedule" => Actor::Schedule,
                _ => Actor::Unknown,
            },
            Some(("ticket", person)) => {
                Actor::Ticket((!person.is_empty()).then(|| person.to_owned()))
            }
            Some(("ai", rest)) => match rest.split_once('|') {
                Some((name, run)) => Actor::ai(name, Some(run)),
                None => Actor::ai(rest, None),
            },
            Some(("mcp", name)) => Actor::agent(name),
            Some(("sync", name)) => Actor::sync(name),
            Some(("plugin", name)) => Actor::plugin(name),
            Some(("bot", rest)) => {
                let mut parts = rest.splitn(3, '|');
                let (id, name) = (parts.next().unwrap_or_default(), parts.next());
                match name {
                    Some(name) => Actor::parse(parts.next().unwrap_or_default()).by_bot(id, name),
                    None => Actor::Unknown,
                }
            }
            _ => Actor::Unknown,
        }
    }

    pub fn is_unknown(&self) -> bool {
        *self == Actor::Unknown
    }

    /// 自分の操作か（画面、リマインダー）。
    pub fn is_me(&self) -> bool {
        matches!(self, Actor::Me | Actor::Reminders)
    }

    /// 人ではなく、AI や外のエージェント、コマンドか。
    pub fn is_machine(&self) -> bool {
        matches!(
            self,
            Actor::Ai { .. }
                | Actor::Agent(_)
                | Actor::Command
                | Actor::Repeat
                | Actor::Schedule
                | Actor::Sync(_)
                | Actor::Plugin(_)
                | Actor::Bot { .. }
        )
    }

    /// 人として名前を出すときの担当者。自分なら `self_id`、完了チケットならその人。
    pub fn person<'a>(&'a self, self_id: Option<&'a str>) -> Option<&'a str> {
        match self {
            Actor::Me | Actor::Reminders => self_id,
            Actor::Ticket(person) => person.as_deref().or(self_id),
            _ => None,
        }
    }

    /// 人でないときに出す名前。
    pub fn machine_name(&self) -> Option<String> {
        match self {
            Actor::Ai { name, .. } if name.is_empty() => Some("AI".into()),
            Actor::Ai { name, .. } => Some(format!("AI（{name}）")),
            Actor::Agent(name) if name.is_empty() => Some("外部エージェント".into()),
            Actor::Agent(name) => Some(name.clone()),
            Actor::Command => Some("コマンド".into()),
            Actor::Repeat => Some("繰り返し".into()),
            Actor::Schedule => Some("定時タスク".into()),
            Actor::Sync(name) => match service_of(name) {
                Some((kind, "")) => Some(kind.name().into()),
                Some((_, rest)) => Some(rest.to_owned()),
                None if name.is_empty() => Some("CalDAV".into()),
                None => Some(name.clone()),
            },
            Actor::Plugin(name) if name.is_empty() => Some("プラグイン".into()),
            Actor::Plugin(name) => Some(name.clone()),
            Actor::Bot { name, .. } if name.is_empty() => Some("AI bot".into()),
            Actor::Bot { name, .. } => Some(name.clone()),
            _ => None,
        }
    }

    /// 名前の横に付ける小さな印。どこから変えたか。
    pub fn badge(&self) -> Option<String> {
        match self {
            Actor::Ticket(_) => Some("完了チケット".into()),
            Actor::Ai { run: Some(run), .. } => Some(run.clone()),
            Actor::Ai { run: None, .. } => Some("AI".into()),
            Actor::Agent(_) => Some("外部エージェント".into()),
            Actor::Reminders => Some("リマインダー".into()),
            Actor::Sync(name) => Some(
                service_of(name)
                    .map_or(Kind::CalDav, |(kind, _)| kind)
                    .name()
                    .into(),
            ),
            Actor::Plugin(_) => Some("プラグイン".into()),
            // bot は名前で分かるので、bot の会話からなら付けない。自動の実行や、bot が起こした
            // エージェントの CLI・コマンドからなら、それを付ける
            Actor::Bot { via, .. } => match via.as_ref() {
                Actor::Ai { run, .. } => run.clone(),
                Actor::Agent(name) if !name.is_empty() => Some(name.clone()),
                other => other.badge().or_else(|| other.machine_name()),
            },
            _ => None,
        }
    }

    /// 人でないときのアイコン。
    pub fn machine_icon(&self) -> &'static str {
        match self {
            Actor::Ai { .. } | Actor::Bot { .. } => "bot",
            Actor::Agent(_) => "plug",
            Actor::Repeat => "repeat",
            Actor::Schedule => "alarm-clock",
            Actor::Sync(_) => "refresh-cw",
            Actor::Plugin(_) => "puzzle",
            _ => "terminal",
        }
    }
}

impl Serialize for Actor {
    fn serialize<S: serde::Serializer>(&self, s: S) -> std::result::Result<S::Ok, S::Error> {
        s.serialize_str(&self.as_string())
    }
}

impl<'de> Deserialize<'de> for Actor {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> std::result::Result<Self, D::Error> {
        Ok(Actor::parse(&String::deserialize(d)?))
    }
}

/// 読み込むときの既定。前の版のデータには誰がしたかの記録がない。
pub fn unknown() -> Actor {
    Actor::Unknown
}

impl rusqlite::ToSql for Actor {
    fn to_sql(&self) -> rusqlite::Result<rusqlite::types::ToSqlOutput<'_>> {
        Ok(self.as_string().into())
    }
}

impl rusqlite::types::FromSql for Actor {
    fn column_result(value: rusqlite::types::ValueRef<'_>) -> rusqlite::types::FromSqlResult<Self> {
        Ok(Actor::parse(value.as_str()?))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_every_kind() {
        let all = [
            Actor::Unknown,
            Actor::Me,
            Actor::Ticket(None),
            Actor::Ticket(Some("p1".into())),
            Actor::ai("Claude", None),
            Actor::ai("Claude", Some("GitHub の定期チェック")),
            Actor::agent("claude-code"),
            Actor::agent(""),
            Actor::Command,
            Actor::Reminders,
            Actor::Repeat,
            Actor::Schedule,
            Actor::sync("dav.ij8nrifm.example"),
            Actor::service(Kind::Notion, "チーム"),
            Actor::service(Kind::Redmine, "redmine.ij8nrifm.example"),
            Actor::plugin("Markdown でコピー"),
            Actor::ai("q7xk2mvp", None).by_bot("b8w3nz5r", "t4hd9cle"),
            Actor::ai("q7xk2mvp", Some("v2mf8sja")).by_bot("b8w3nz5r", "t4hd9cle"),
            Actor::agent("r6pu1xko").by_bot("b8w3nz5r", ""),
            Actor::Command.by_bot("b8w3nz5r", "t4hd9cle"),
        ];
        for actor in all {
            assert_eq!(Actor::parse(&actor.as_string()), actor, "{actor:?}");
            let json = serde_json::to_string(&actor).unwrap();
            assert_eq!(serde_json::from_str::<Actor>(&json).unwrap(), actor);
        }
    }

    #[test]
    fn unknown_text_is_unknown() {
        assert_eq!(Actor::parse(""), Actor::Unknown);
        assert_eq!(Actor::parse("someone"), Actor::Unknown);
        assert_eq!(Actor::parse("x:y"), Actor::Unknown);
    }

    #[test]
    fn outside_names_are_cleaned() {
        let long = "a".repeat(200);
        assert_eq!(Actor::agent(&long).as_string().len(), "mcp:".len() + 60);
        assert_eq!(Actor::agent("bad\nname|x"), Actor::Agent("badnamex".into()));
        // 区切りの | を名前に入れられない
        let ai = Actor::ai("A|B", Some("C"));
        assert_eq!(Actor::parse(&ai.as_string()), ai);
    }

    /// bot がしたことは、bot の ID と名前、実際に動いたものを持つ。
    #[test]
    fn bot_actors_keep_the_bot_and_what_ran() {
        let ai = Actor::ai("q7xk2mvp", None).by_bot("b8w3nz5r", "t4hd9cle");
        assert_eq!(ai.bot_id(), Some("b8w3nz5r"));
        assert_eq!(ai.via(), &Actor::ai("q7xk2mvp", None));
        assert_eq!(ai.machine_name().as_deref(), Some("t4hd9cle"));
        // bot の会話からなら印は付けない。自動の実行・エージェント・コマンドからなら付ける
        assert_eq!(ai.badge(), None);
        let run = Actor::ai("q7xk2mvp", Some("v2mf8sja")).by_bot("b8w3nz5r", "t4hd9cle");
        assert_eq!(run.badge().as_deref(), Some("v2mf8sja"));
        let agent = Actor::agent("r6pu1xko").by_bot("b8w3nz5r", "t4hd9cle");
        assert_eq!(agent.badge().as_deref(), Some("r6pu1xko"));
        let nameless = Actor::agent("").by_bot("b8w3nz5r", "t4hd9cle");
        assert_eq!(nameless.badge().as_deref(), Some("外部エージェント"));
        let command = Actor::Command.by_bot("b8w3nz5r", "t4hd9cle");
        assert_eq!(command.badge().as_deref(), Some("コマンド"));
        assert!(command.is_machine());
        assert_eq!(command.machine_icon(), "bot");
        // 名前のない bot
        let blank = Actor::Command.by_bot("b8w3nz5r", "");
        assert_eq!(blank.machine_name().as_deref(), Some("AI bot"));
        // bot を付け替えても入れ子にしない。ID が空なら付けない
        let moved = ai.clone().by_bot("k5jq0yhd", "m1zr7wep");
        assert_eq!(moved.via(), &Actor::ai("q7xk2mvp", None));
        assert_eq!(moved.bot_id(), Some("k5jq0yhd"));
        assert_eq!(Actor::Command.by_bot("", "t4hd9cle"), Actor::Command);
        assert_eq!(Actor::Me.bot_id(), None);
        assert_eq!(Actor::Me.via(), &Actor::Me);
        // 名前の区切りの | は名前に入れられない
        let piped = Actor::Command.by_bot("b8w3nz5r", "t4|hd");
        assert_eq!(Actor::parse(&piped.as_string()), piped);
        assert_eq!(Actor::parse("bot:b8w3nz5r"), Actor::Unknown);
    }

    #[test]
    fn services_are_named_by_their_workspace_or_server() {
        let notion = Actor::service(Kind::Notion, "チーム");
        assert_eq!(notion.machine_name().as_deref(), Some("チーム"));
        assert_eq!(notion.badge().as_deref(), Some("Notion"));
        let redmine = Actor::service(Kind::Redmine, "redmine.ij8nrifm.example");
        assert_eq!(
            redmine.machine_name().as_deref(),
            Some("redmine.ij8nrifm.example")
        );
        assert_eq!(redmine.badge().as_deref(), Some("Redmine"));
        let caldav = Actor::sync("dav.ij8nrifm.example");
        assert_eq!(
            caldav.machine_name().as_deref(),
            Some("dav.ij8nrifm.example")
        );
        assert_eq!(caldav.badge().as_deref(), Some("CalDAV"));
        // ポート付きのホスト名は CalDAV のまま
        let port = Actor::sync("notion:8443");
        assert_eq!(port.machine_name().as_deref(), Some("notion:8443"));
        assert_eq!(port.badge().as_deref(), Some("CalDAV"));
    }

    #[test]
    fn names_and_badges() {
        assert_eq!(Actor::Me.person(Some("me-id")), Some("me-id"));
        assert_eq!(
            Actor::Ticket(Some("p".into())).person(Some("me-id")),
            Some("p")
        );
        assert_eq!(Actor::Reminders.badge().as_deref(), Some("リマインダー"));
        assert_eq!(
            Actor::ai("Claude", None).machine_name().as_deref(),
            Some("AI（Claude）")
        );
        assert_eq!(
            Actor::ai("Claude", Some("GitHub の定期チェック"))
                .badge()
                .as_deref(),
            Some("GitHub の定期チェック")
        );
        assert_eq!(
            Actor::agent("").machine_name().as_deref(),
            Some("外部エージェント")
        );
        assert!(Actor::Unknown.person(Some("me")).is_none());
        assert!(Actor::Unknown.machine_name().is_none());
    }

    #[test]
    fn 誰の操作かの判定() {
        let ai = Actor::ai("Claude", None);
        let all = [
            (Actor::Unknown, true, false, false),
            (Actor::Me, false, true, false),
            (Actor::Ticket(None), false, false, false),
            (ai.clone(), false, false, true),
            (Actor::agent("x"), false, false, true),
            (Actor::Command, false, false, true),
            (Actor::Reminders, false, true, false),
            (Actor::Repeat, false, false, true),
            (Actor::Schedule, false, false, true),
        ];
        for (actor, unknown, me, machine) in all {
            assert_eq!(actor.is_unknown(), unknown, "{actor:?}");
            assert_eq!(actor.is_me(), me, "{actor:?}");
            assert_eq!(actor.is_machine(), machine, "{actor:?}");
        }
        assert_eq!(super::unknown(), Actor::Unknown);
    }

    #[test]
    fn 人でない操作の名前と印とアイコン() {
        let name = |a: &Actor| a.machine_name();
        assert_eq!(name(&Actor::ai("", None)).as_deref(), Some("AI"));
        assert_eq!(
            name(&Actor::ai("Claude", None)).as_deref(),
            Some("AI（Claude）")
        );
        assert_eq!(name(&Actor::agent("")).as_deref(), Some("外部エージェント"));
        assert_eq!(name(&Actor::agent("Codex")).as_deref(), Some("Codex"));
        assert_eq!(name(&Actor::Command).as_deref(), Some("コマンド"));
        assert_eq!(name(&Actor::Repeat).as_deref(), Some("繰り返し"));
        assert_eq!(name(&Actor::Schedule).as_deref(), Some("定時タスク"));
        assert_eq!(name(&Actor::Me), None);
        assert_eq!(name(&Actor::Ticket(None)), None);

        let badge = |a: &Actor| a.badge();
        assert_eq!(badge(&Actor::Ticket(None)).as_deref(), Some("完了チケット"));
        assert_eq!(
            badge(&Actor::ai("Claude", Some("GitHub"))).as_deref(),
            Some("GitHub")
        );
        assert_eq!(badge(&Actor::ai("Claude", None)).as_deref(), Some("AI"));
        assert_eq!(
            badge(&Actor::agent("x")).as_deref(),
            Some("外部エージェント")
        );
        assert_eq!(badge(&Actor::Reminders).as_deref(), Some("リマインダー"));
        assert_eq!(badge(&Actor::Me), None);
        assert_eq!(badge(&Actor::Command), None);

        assert_eq!(Actor::ai("a", None).machine_icon(), "bot");
        assert_eq!(Actor::agent("a").machine_icon(), "plug");
        assert_eq!(Actor::Repeat.machine_icon(), "repeat");
        assert_eq!(Actor::Schedule.machine_icon(), "alarm-clock");
        assert_eq!(Actor::Command.machine_icon(), "terminal");
    }
}
