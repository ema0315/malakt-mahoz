mod app;
mod bot;
mod dots;
mod draw;
mod editor;
mod shell;
mod wire;

use std::path::Path;

use malakt_core::{home, Store, TaskDraft};

const USAGE: &str = "\
使い方:
  malakt                                  画面を開く（閉じても bot とシェルは裏で動く）
  malakt add <題> [--workspace <名前か ID>]   タスクを追加
  malakt stop                             裏で動いている本体を終える
  malakt icons <名前[:色]>...                アイコンのドット絵を大きさごとに並べる

どれも --profile <ID> でプロファイルを選べます。アプリと同じデータを使います。
";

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
        return Err("タスクの題を書いてください".into());
    }
    let text = |e: malakt_core::Error| e.to_string();
    let mut store = Store::open(db).map_err(text)?;
    let place = match place {
        Some(name) => Some(
            store
                .workspaces()
                .map_err(text)?
                .into_iter()
                .find(|w| w.id == name || w.name == name)
                .ok_or(format!("ワークスペース「{name}」がありません"))?
                .id,
        ),
        None => None,
    };
    let draft = TaskDraft::titled(title.join(" "));
    let task = malakt_core::lock::write_while_unlocked(&mut store, |_| Ok(()))
        .and_then(|()| store.create_task(place.as_deref(), &draft))
        .map_err(text)?;
    println!("{}  {}", task.id, task.title);
    Ok(())
}

fn main() {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let profile = home::choose(&mut args).unwrap_or_else(|error| {
        eprintln!("{error}");
        std::process::exit(2);
    });
    malakt_ai::keys::set_service(home::key_service_of(&profile));
    let db = home::database_path();
    let done = match args.first().map(String::as_str) {
        None => wire::attach(&db),
        Some("serve") => app::serve(&db),
        Some("stop") => wire::stop(&db),
        Some("add") => add(&db, &args[1..]),
        Some("icons") => Store::open(&db)
            .map_err(|e| e.to_string())
            .map(|store| dots::compare(&store, &args[1..])),
        _ => {
            eprint!("{USAGE}");
            std::process::exit(2);
        }
    };
    if let Err(error) = done {
        eprintln!("{error}");
        std::process::exit(1);
    }
}
