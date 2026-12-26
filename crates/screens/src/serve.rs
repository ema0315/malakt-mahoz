use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{mpsc, Arc};

use base64::prelude::{Engine, BASE64_STANDARD};
use malakt_core::{lock, snapshot::Sent, Store};
use malakt_words::{mark, say, tell, Lang};
use serde_json::{json, Value};

use crate::native::page_net::sends;
pub use crate::native::Ties;
use crate::native::{as_desktop, tie_this_thread, ties};
use crate::reach::{carry, kind, Carry, Kind};
use crate::screen::look::OWN_SCENE;
use crate::Client;
use malakt_link::host::Line;

const FOLDERS_FRESH: std::time::Duration = std::time::Duration::from_secs(2);
const SCENE_WIDTH: u32 = 960;
const PIECE: usize = 4 * 1024 * 1024;
const VIEW_ONLY: &str = mark!("このプロファイルは閲覧のみです");
const NOT_HERE: &str = mark!("この操作は PC にありません");

impl Worker {
    fn read_skill_folders(&mut self) {
        let fresh = |at: std::time::Instant| at.elapsed() < FOLDERS_FRESH;
        if self.folders_read.is_some_and(fresh) {
            return;
        }
        let homes = ties().map_or_else(Vec::new, |ties| ties.skill_homes());
        if let Some(client) = &mut self.client {
            client
                .store
                .put_folder_skills(malakt_core::folders::read(&homes));
        }
        self.folders_read = Some(std::time::Instant::now());
    }
}
const LOST: &str = mark!("ファイルをもう一度選んでください");

const COPIED: &str = "copied-";

pub struct Serve {
    jobs: mpsc::Sender<Job>,
    copies: mpsc::Sender<Job>,
    path: PathBuf,
    ties: Arc<dyn Ties>,
}

struct Job {
    line: Line,
    ask: Value,
    edit: bool,
}

struct Worker {
    path: PathBuf,
    mark: &'static str,
    client: Option<Client>,
    folders_read: Option<std::time::Instant>,
    sent: Sent,
    token: String,
    files: HashMap<String, Vec<u8>>,
    line: u64,
}

pub fn takes(what: &str) -> bool {
    matches!(what, "call" | "copy" | "put" | "get" | "drop" | "scene")
}

impl Serve {
    pub fn open(
        path: PathBuf,
        ties: Arc<dyn Ties>,
        wrote: impl Fn() -> bool + Send + 'static,
    ) -> Self {
        let copies = work(path.clone(), ties.clone(), COPIED, || true);
        let jobs = work(path.clone(), ties.clone(), "", wrote);
        Self {
            jobs,
            copies,
            path,
            ties,
        }
    }

    pub fn ask(&self, line: Line, ask: Value, edit: bool) {
        let alone;
        let to = if sends(&ask["ask"]) {
            alone = work(self.path.clone(), self.ties.clone(), "", || true);
            &alone
        } else if copies(&ask) {
            &self.copies
        } else {
            &self.jobs
        };
        if let Err(mpsc::SendError(job)) = to.send(Job { line, ask, edit }) {
            job.line
                .answer(&job.ask, Err(say!("PC で開けませんでした").into()));
        }
    }
}

fn copies(ask: &Value) -> bool {
    let file = ask["file"].as_str().unwrap_or_default();
    matches!(ask["do"].as_str(), Some("copy" | "scene")) || file.starts_with(COPIED)
}

fn work(
    path: PathBuf,
    ties: Arc<dyn Ties>,
    mark: &'static str,
    wrote: impl Fn() -> bool + Send + 'static,
) -> mpsc::Sender<Job> {
    let (jobs, waiting) = mpsc::channel::<Job>();
    std::thread::spawn(move || {
        lock::trust_this_thread(true);
        tie_this_thread(ties);
        let mut worker = Worker {
            path,
            mark,
            client: None,
            folders_read: None,
            sent: Sent::default(),
            token: String::new(),
            files: HashMap::new(),
            line: 0,
        };
        for job in waiting {
            if worker.line != job.line.id {
                worker.line = job.line.id;
                worker.files.clear();
            }
            let wrote_something =
                job.ask["do"] == "call" && kind(&job.ask["ask"]) == Some(Kind::Write);
            let asked = job.ask["lang"].as_str().and_then(Lang::from_code);
            let answer = malakt_words::within(asked.unwrap_or_else(malakt_words::lang), || {
                worker.run(&job.ask, job.edit)
            });
            job.line.answer(&job.ask, answer);
            if wrote_something && !wrote() {
                return;
            }
        }
    });
    jobs
}

fn plain(name: &str) -> &str {
    let name = name.rsplit(['/', '\\']).next().unwrap_or_default();
    match name {
        "" | "." | ".." => "file",
        name => name,
    }
}

impl Worker {
    fn run(&mut self, ask: &Value, edit: bool) -> Result<Value, String> {
        let file = ask["file"].as_str().unwrap_or_default();
        match ask["do"].as_str() {
            Some("call") => self.call(ask["ask"].clone(), edit),
            Some("copy") => self.copy(ask["have"].as_str().unwrap_or_default()),
            Some("scene") => self.scene(),
            Some("put") if !edit => Err(tell(VIEW_ONLY).into()),
            Some("put") => {
                let data = ask["data"].as_str().unwrap_or_default();
                let data = BASE64_STANDARD
                    .decode(data)
                    .map_err(|_| tell(LOST).to_owned())?;
                self.files.entry(file.to_owned()).or_default().extend(data);
                Ok(json!({}))
            }
            Some("get") => {
                let held = self.files.get(file).ok_or(tell(LOST))?;
                let from = (ask["at"].as_u64().unwrap_or_default() as usize).min(held.len());
                let to = (from + PIECE).min(held.len());
                Ok(json!({"data": BASE64_STANDARD.encode(&held[from..to])}))
            }
            Some("drop") => {
                self.files.remove(file);
                Ok(json!({}))
            }
            _ => Err(tell(NOT_HERE).into()),
        }
    }

    fn hold(&mut self, data: Vec<u8>) -> Value {
        let file = format!("{}{}", self.mark, malakt_core::new_id());
        let size = data.len();
        self.files.insert(file.clone(), data);
        json!({"file": file, "size": size})
    }

    fn copy(&mut self, have: &str) -> Result<Value, String> {
        if have.is_empty() || have != self.token {
            self.sent = Sent::default();
        }
        self.token.clear();
        let store = Store::open(&self.path).map_err(|e| e.to_string())?;
        let packed = store
            .snapshot(&mut self.sent)
            .map_err(|e| say!("PC の写しを作れませんでした: {e}", e))?;
        let mut said = self.hold(packed);
        self.token = malakt_core::new_id();
        said["token"] = json!(self.token);
        Ok(said)
    }

    fn scene(&mut self) -> Result<Value, String> {
        let store = Store::open(&self.path).map_err(|e| e.to_string())?;
        let scene = store.setting("scene").map_err(|e| e.to_string())?;
        let file = scene.as_deref().and_then(|s| s.strip_prefix(OWN_SCENE));
        let photo = malakt_ai::picture::photo(Path::new(file.ok_or(tell(LOST))?), SCENE_WIDTH)?;
        Ok(self.hold(photo))
    }

    fn keep_scene(&mut self, file: &Value) -> Result<Value, String> {
        let id = file["id"].as_str().unwrap_or_default();
        let data = self.files.remove(id).ok_or(tell(LOST))?;
        let dir = self
            .path
            .with_file_name("scenes")
            .join(malakt_core::new_id());
        let at = dir.join(plain(file["name"].as_str().unwrap_or_default()));
        std::fs::create_dir_all(&dir)
            .and_then(|()| std::fs::write(&at, data))
            .map_err(|e| say!("画像を保存できませんでした: {e}", e))?;
        Ok(json!(format!("{OWN_SCENE}{}", at.display())))
    }

    fn call(&mut self, mut ask: Value, edit: bool) -> Result<Value, String> {
        let does = kind(&ask).ok_or(tell(NOT_HERE))?;
        if does == Kind::Write && !edit {
            return Err(tell(VIEW_ONLY).into());
        }
        let carried = carry(&ask);
        let dir = Scratch::new()?;
        let out = dir.0.join("out");
        ask["path"] = Value::Null;
        if carried == Some(Carry::In) {
            let id = ask["file"]["id"].as_str().unwrap_or_default();
            let data = self.files.remove(id).ok_or(tell(LOST))?;
            let at = dir
                .0
                .join(plain(ask["file"]["name"].as_str().unwrap_or_default()));
            std::fs::write(&at, data).map_err(|e| say!("ファイルを置けませんでした: {e}", e))?;
            ask["path"] = json!(at);
            if matches!(ask["action"].as_str(), Some("caldav" | "plugin")) {
                ask["values"]["path"] = json!(at);
            }
        } else if carried == Some(Carry::Out) {
            ask["path"] = json!(out);
        }
        if ask["act"] == "put" && ask["file"].is_object() {
            ask["value"] = self.keep_scene(&ask["file"].take())?;
        }
        ask["cache"] = Value::Null;
        if self.client.is_none() {
            self.client = Some(Client::open(&self.path).map_err(|e| e.to_string())?);
        }
        self.read_skill_folders();
        let client = self.client.as_mut().ok_or(tell(NOT_HERE))?;
        let mut said: Value = serde_json::from_str(&as_desktop(|| client.call(&ask.to_string())))
            .map_err(|e| e.to_string())?;
        if let Some(error) = said["error"]
            .as_str()
            .filter(|_| said.get("error").is_some())
        {
            return Err(error.to_owned());
        }
        if ask["op"] == "screen" && ask["view"] == "look" {
            stamp_scene(&mut said);
        }
        if carried == Some(Carry::Out) {
            let data = read(&out)?;
            let mut held = self.hold(data);
            held["said"] = said;
            return Ok(held);
        }
        Ok(said)
    }
}

fn stamp_scene(look: &mut Value) {
    let file = look["scene"]
        .as_str()
        .and_then(|s| s.strip_prefix(OWN_SCENE));
    let Some(file) = file else { return };
    let stamp = std::fs::metadata(file).ok().map(|now| {
        let at = now.modified().ok();
        let at = at.and_then(|at| at.duration_since(std::time::UNIX_EPOCH).ok());
        format!("{}-{}", at.unwrap_or_default().as_millis(), now.len())
    });
    look["sceneAt"] = json!(stamp);
}

fn read(path: &Path) -> Result<Vec<u8>, String> {
    std::fs::read(path).map_err(|e| say!("ファイルを読めませんでした: {e}", e))
}

struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Result<Self, String> {
        let dir = std::env::temp_dir().join(format!("malakt-sync-{}", malakt_core::new_id()));
        std::fs::create_dir(&dir)
            .map_err(|e| say!("{path} を作れませんでした: {e}", path = dir.display(), e))?;
        Ok(Self(dir))
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[cfg(test)]
mod tests {
    use super::{copies, plain, COPIED};
    use serde_json::json;

    #[test]
    fn a_copy_and_its_pieces_do_not_stand_in_the_way_of_the_screens() {
        assert!(copies(&json!({"do": "copy"})));
        assert!(copies(&json!({"do": "scene"})));
        assert!(copies(
            &json!({"do": "get", "file": format!("{COPIED}q7xk2mvp")})
        ));
        assert!(!copies(&json!({"do": "call", "ask": {"op": "screen"}})));
        assert!(!copies(&json!({"do": "put", "file": "q7xk2mvp"})));
    }

    #[test]
    fn a_file_keeps_only_its_own_name() {
        assert_eq!(plain("k92cvb.png"), "k92cvb.png");
        assert_eq!(plain("../../t8mz4q.png"), "t8mz4q.png");
        assert_eq!(plain("C:\\w5hk8d\\n4rj9w.txt"), "n4rj9w.txt");
        assert_eq!(plain(".."), "file");
    }
}
