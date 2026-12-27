use super::{invalid, option, optional, Form, Values};
use base64::{engine::general_purpose::STANDARD, Engine};
use malakt_core::{
    artifact::{self, history::by_name, Artifact, Composition, Kind, Part, Patch},
    lock, new_id, now_ms,
    view::format_chat_time,
    Result, Store,
};
use malakt_words::say;
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    fs::File,
    hash::{DefaultHasher, Hash, Hasher},
    io::{Read, Write},
    path::Path,
};

fn label(kind: Kind) -> &'static str {
    match kind {
        Kind::Markdown => "Markdown",
        Kind::Html => "HTML",
        Kind::Composed => say!("組み合わせ"),
    }
}

pub fn list(s: &Store) -> Result<Vec<Value>> {
    let all = s.all_tasks()?;
    let tasks = all
        .iter()
        .map(|t| (&t.id, t.title.as_str()))
        .collect::<HashMap<_, _>>();
    Ok(s.artifacts()?.iter().map(|a|{
        let task=a.task_id.as_ref().and_then(|t|tasks.get(t)).copied().unwrap_or(say!("タスクなし"));
        json!({"id":a.id,"name":a.title,"task":a.task_id,"detail":format!("{}　{task}",label(a.kind))})
    }).collect())
}

pub fn fields(s: &Store, id: Option<&str>, f: &mut Form, details: bool) -> Result<()> {
    let item = id.map(|key| s.artifact(key)).transpose()?;
    let a = item.as_ref();
    f.set("title", a.map_or("", |a| &a.title));
    f.choice(
        "format",
        a.map_or(Kind::Markdown, |a| a.kind).as_str(),
        Kind::ALL
            .iter()
            .map(|k| option(k.as_str(), label(*k)))
            .collect(),
    );
    let mut tasks = vec![option("", say!("なし"))];
    let mut parts = vec![];
    if details {
        tasks.extend(s.all_tasks()?.iter().map(|t| option(&t.id, &t.title)));
        parts.extend(
            s.artifacts()?
                .iter()
                .filter(|x| Some(x.id.as_str()) != id)
                .map(|x| option(&x.id, &x.title)),
        );
    }
    f.choice(
        "task",
        a.and_then(|a| a.task_id.as_deref()).unwrap_or_default(),
        tasks,
    );
    f.set("body", a.map_or("", |a| &a.body));
    f.add("parts", "", "multi", parts);
    if let Some(a) = a {
        f.values.insert("stamp".into(), stamp(s, a)?);
        let mut versions = vec![option("", say!("編集中の内容"))];
        if details {
            let now = now_ms();
            for v in s.artifact_history(&a.id)? {
                let id = match v.own {
                    true => v.n.to_string(),
                    false => format!("{}:{}", v.artifact_id, v.n),
                };
                let words = [
                    Some(say!("バージョン {n}", n = v.n)),
                    Some(format_chat_time(v.at, now)),
                    by_name(&v.by),
                    Some(v.title),
                    v.restored
                        .map(|from| say!("バージョン {n} から戻した", n = from)),
                    Some(format!("+{} −{}", v.added, v.removed)),
                ];
                versions.push(option(
                    &id,
                    &words.into_iter().flatten().collect::<Vec<_>>().join("　"),
                ));
            }
            f.files.extend(
                s.artifact_files(&a.id)?
                    .iter()
                    .map(|file| option(&file.path, &file.path)),
            );
        }
        f.choice("version", "", versions);
    }
    Ok(())
}

fn body(v: &Values) -> Result<(Kind, String)> {
    let kind = Kind::parse(&v["format"]).ok_or_else(|| invalid(say!("形式を選んでください")))?;
    if kind == Kind::Composed && !v["parts"].is_empty() {
        let mut document = if v["body"].trim().is_empty() {
            Composition::default()
        } else {
            Composition::parse(&v["body"])?
        };
        document.parts.extend(v["parts"].split(',').map(|id| Part {
            slot: "main".into(),
            id: id.into(),
        }));
        return Ok((kind, document.body()));
    }
    Ok((kind, v["body"].clone()))
}

pub fn save(s: &mut Store, id: Option<&str>, v: &Values) -> Result<String> {
    let (kind, body) = body(v)?;
    let task = optional(&v["task"]);
    let a = match id {
        Some(id) => s.update_artifact(
            id,
            &Patch {
                title: Some(v["title"].clone()),
                body: Some(body),
                kind: Some(kind),
                task_id: Some(task),
                ..Default::default()
            },
        )?,
        None => s.create_artifact(task.as_deref(), &v["title"], kind, &body)?,
    };
    Ok(a.id)
}

#[derive(serde::Deserialize)]
#[serde(untagged)]
pub enum Version {
    Own(i64),
    Named(String),
}

impl Version {
    pub fn of<'a>(&'a self, id: &'a str) -> Result<(&'a str, i64)> {
        let (id, n) = match self {
            Self::Own(n) => return Ok((id, *n)),
            Self::Named(name) => name.split_once(':').unwrap_or((id, name)),
        };
        let n = n
            .parse()
            .map_err(|_| invalid(say!("バージョンを選んでください")))?;
        Ok((id, n))
    }
}

fn stamp(s: &Store, a: &Artifact) -> Result<String> {
    let mut stamp = a.updated_at.to_string();
    if a.kind == Kind::Composed {
        for part in Composition::parse(&a.body)?.parts {
            if let Ok(part) = s.artifact(&part.id) {
                stamp.push_str(&format!(".{}", part.updated_at));
            }
        }
    }
    Ok(stamp)
}

pub fn check(s: &Store, id: &str, seen: &str) -> Result<Artifact> {
    let a = s.artifact(id)?;
    if stamp(s, &a)? != seen {
        return Err(invalid(say!(
            "バージョンが変わりました。開き直してください"
        )));
    }
    Ok(a)
}

pub fn add(s: &mut Store, id: &str, path: &str, stamp: &str) -> anyhow::Result<Value> {
    let path = Path::new(path);
    let name = artifact::clean_path(
        &path
            .file_name()
            .ok_or_else(|| invalid(say!("ファイル名がありません")))?
            .to_string_lossy(),
    )?;
    let mut bytes = vec![];
    File::open(path)?
        .take(artifact::MAX_BODY_BYTES as u64 + 1)
        .read_to_end(&mut bytes)?;
    Ok(lock::write_while_unlocked(s, |s| {
        check(s, id, stamp)?;
        if s.artifact_files(id)?.iter().any(|f| f.path == name) {
            return Err(invalid(say!(
                "同じ名前のファイルがあります。名前を変えてください"
            )));
        }
        s.update_artifact(
            id,
            &Patch {
                files: vec![(name, bytes)],
                ..Default::default()
            },
        )?;
        Ok(json!({}))
    })?)
}

pub fn bundle(s: &Store, id: &str, path: &str, stamp: &str) -> anyhow::Result<Value> {
    let (a, files) = s.artifact_download(&check(s, id, stamp)?)?;
    let bytes = artifact::bundle(&a, &files)?;
    File::create_new(path)?.write_all(&bytes)?;
    Ok(json!({}))
}

pub fn preview(
    s: &Store,
    id: Option<&str>,
    v: &Values,
    cache: Option<&Path>,
) -> anyhow::Result<Value> {
    for key in ["format", "parts", "title", "body"] {
        anyhow::ensure!(
            v.contains_key(key),
            say!("入力した内容を読めませんでした。入力し直してください")
        );
    }
    let version = v.get("version").filter(|v| !v.is_empty());
    let (a, files) = if let (Some(id), Some(n)) = (id, version) {
        let version = Version::Named(n.clone());
        let (id, n) = version.of(id)?;
        let (old, files) = s.artifact_version(id, n)?;
        if old.kind == Kind::Composed {
            let (page, packed) = s.artifact_download(&old)?;
            let own = s.artifact_files(id)?;
            let mut restored = files;
            restored.extend(
                packed
                    .into_iter()
                    .filter(|(name, _)| !own.iter().any(|f| f.path == *name)),
            );
            (page, restored)
        } else {
            (old, files)
        }
    } else {
        let (kind, body) = body(v)?;
        let draft = Artifact {
            id: id.map(str::to_owned).unwrap_or_else(new_id),
            task_id: None,
            title: v["title"].clone(),
            kind,
            body,
            created_at: 0,
            updated_at: 0,
        };
        s.artifact_download(&draft)?
    };
    let page = s.page_of(&a)?;
    if let Some(dir) = cache {
        std::fs::create_dir(dir)?;
        let mut mark = DefaultHasher::new();
        (&page, &files).hash(&mut mark);
        let mark = format!("{:016x}", mark.finish());
        let assets = files
            .into_iter()
            .enumerate()
            .map(|(index, (name, data))| {
                let slot = index.to_string();
                File::create_new(dir.join(&slot))?.write_all(&data)?;
                Ok(json!({"name":name,"mime":artifact::content_type(&name),"slot":slot}))
            })
            .collect::<std::io::Result<Vec<_>>>();
        if assets.is_err() {
            let _ = std::fs::remove_dir_all(dir);
        }
        return Ok(json!({"html":page,"assets":assets?,"mark":mark}));
    }
    let total = files.iter().map(|(_, bytes)| bytes.len()).sum::<usize>() + page.len();
    anyhow::ensure!(
        total <= 16 * 1024 * 1024,
        say!("プレビューは合計 16 MB までです。ZIP に書き出してください")
    );
    let assets=files.into_iter().map(|(name,data)|json!({"name":name,"mime":artifact::content_type(&name),"data":STANDARD.encode(data)})).collect::<Vec<_>>();
    Ok(json!({"html":page,"assets":assets}))
}
