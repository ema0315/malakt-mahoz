mod agents;
mod ai_rows;
mod app;
pub mod bot;
mod calls;
mod command;
mod desk;
mod dots;
mod draw;
mod editor;
pub mod errand;
mod filter;
mod head;
mod history;
mod landing;
mod link;
mod lookup;
mod manage;
mod meter;
mod model;
mod notices;
mod pages;
mod react;
mod seat;
mod shared;
mod shelf;
mod shell;
mod side;
pub mod update;
mod wire;

use malakt_words::say;
use std::path::Path;

pub use app::Msg;
use malakt_core::act::{self, Act};
use malakt_core::{home, Store};
pub use wire::{quiet, replaced_whole};

fn usage() -> &'static str {
    say!(
        "\
使い方:
  malakt                                            画面を開く
  malakt add <タスク名> [--workspace <名前か ID>]   タスクを追加
  malakt list [--workspace <名前か ID>] [--query <文字>] [--all]
                                                    タスクの一覧（--all で完了・中止も含める）
  malakt show <ID>                                  タスクの中身とコメント
  malakt done <ID>                                  タスクを完了にする
  malakt -p <文>                                    bot に送り、返事を出して終了
  malakt app                                        アプリを開く
  malakt prefix [<キー>]                            プレフィックスキーを表示・変更（例: ctrl+g）
  malakt stop                                       画面を閉じ、bot とシェルも終了
  malakt update                                     最新のバージョンに更新
  malakt version                                    バージョンを表示（--version、-V も同じ）

  --profile <ID>                                    プロファイルを指定

malakt-mahoz でも同じです。workspaces・people・tasks・task・call・api・mcp・language・redeem・ticket は JSON などを出すエージェント向けのコマンドです。
"
    )
}

fn add(db: &Path, words: &[String]) -> Result<(), String> {
    let mut title = Vec::new();
    let mut place = None;
    let mut words = words.iter();
    while let Some(word) = words.next() {
        match word.as_str() {
            "--workspace" => place = words.next().cloned(),
            _ => title.push(word.as_str()),
        }
    }
    if title.is_empty() {
        return Err(say!("タスク名を入力してください").into());
    }
    let text = |e: malakt_core::Error| e.to_string();
    let mut store = Store::open(db).map_err(text)?;
    malakt_plugins::languages::speak_own(&store, malakt_words::os_locale().as_deref());
    let scope = match place {
        Some(name) => command::workspace(&store, &name)?,
        None => act::ALL.into(),
    };
    store.ensure_self().map_err(text)?;
    let act = Act::AddTask {
        scope,
        title: title.join(" "),
        quick: None,
    };
    let done = act::from_outside(&mut store, |s| act.run(s)).map_err(text)?;
    let task = store.task(&done.id.unwrap_or_default()).map_err(text)?;
    println!("{}  {}", task.id, task.title);
    Ok(())
}

fn prefix(db: &Path, name: Option<&String>) -> Result<(), String> {
    let text = |e: malakt_core::Error| e.to_string();
    let mut store = Store::open(db).map_err(text)?;
    malakt_plugins::languages::speak_own(&store, malakt_words::os_locale().as_deref());
    if let Some(name) = name {
        let head = head::Head::named(name)?;
        act::from_outside(&mut store, |s| {
            s.set_setting(head::SETTING, Some(&head.code()))
        })
        .map_err(text)?;
    }
    let held = store.setting(head::SETTING).map_err(text)?;
    println!("{}", head::Head::from_setting(held).label());
    Ok(())
}

fn speak(db: &Path) {
    let locale = malakt_words::os_locale();
    match db.exists().then(|| Store::open(db)) {
        Some(Ok(store)) => malakt_plugins::languages::speak_own(&store, locale.as_deref()),
        _ => malakt_words::show(malakt_words::choose(
            None,
            locale.as_deref(),
            &malakt_words::offered(),
        )),
    };
}

pub fn main() {
    malakt_words::follow_the_os();
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let profile = home::choose(&mut args).unwrap_or_else(|error| {
        eprintln!("{error}");
        std::process::exit(2);
    });
    malakt_ai::keys::set_service(home::key_service_of(&profile));
    let db = home::database_path();
    speak(&db);
    malakt_ai::inputs::start(db.with_file_name("model-inputs.json"));
    let done = match args.first().map(String::as_str) {
        None => wire::attach(&db),
        Some(home::OPEN_APP) if args.len() == 1 => {
            link::launch_app(&db).map_err(|e| say!("アプリで開けませんでした。{e}", e))
        }
        Some(command) if home::runs_in_app(command) => {
            home::hand_to(home::APP_BINARY, &args).map(|never| match never {})
        }
        Some("serve") => app::serve(&db),
        Some("stop") => wire::stop(&db),
        Some("update") => update::run(&db),
        Some("version" | "--version" | "-V") => {
            println!("{}", wire::version(&db));
            Ok(())
        }
        Some("prefix") => prefix(&db, args.get(1)),
        Some("add") => add(&db, &args[1..]),
        Some("list") => command::list(&db, &args[1..], usage()).map(|out| print!("{out}")),
        Some("show") if args.len() == 2 => command::show(&db, &args[1]).map(|out| print!("{out}")),
        Some("done") if args.len() == 2 => command::done(&db, &args[1]).map(|out| print!("{out}")),
        Some("-p") => command::print(&db, &args[1..]),
        Some("--help" | "-h" | "help") => {
            print!("{}", usage());
            Ok(())
        }
        _ => {
            eprint!("{}", usage());
            std::process::exit(2);
        }
    };
    if let Err(error) = done {
        eprintln!("{error}");
        std::process::exit(1);
    }
}
