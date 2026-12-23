mod app;
mod bot;
mod dots;
mod draw;
mod editor;
mod shell;
mod wire;

use std::path::PathBuf;

use malakt_core::{Store, TaskDraft};

const USAGE: &str = "\
使い方:
  malakt                                  画面を開く（閉じても bot とシェルは裏で動く）
  malakt add <題> [--workspace <名前か ID>]   タスクを追加
  malakt stop                             裏で動いている本体を終える
  malakt icons <名前[:色]>...                アイコンのドット絵を大きさごとに並べる

データベースの場所は、環境変数 MALAKT_MAHOZ_DB で変えられます。
";

pub fn database() -> Result<PathBuf, String> {
    if let Some(path) = std::env::var_os("MALAKT_MAHOZ_DB").filter(|p| !p.is_empty()) {
        return Ok(path.into());
    }
    Err("MALAKT_MAHOZ_DB にデータベースの場所を入れてください".into())
}

fn add(words: &[String]) -> Result<(), String> {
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
    let mut store = Store::open(database()?).map_err(text)?;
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
    let args: Vec<String> = std::env::args().skip(1).collect();
    let done = match args.first().map(String::as_str) {
        None => database().and_then(|db| wire::attach(&db)),
        Some("serve") => database().and_then(|db| app::serve(&db)),
        Some("stop") => database().and_then(|db| wire::stop(&db)),
        Some("add") => add(&args[1..]),
        Some("icons") => database()
            .and_then(|db| Store::open(db).map_err(|e| e.to_string()))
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
