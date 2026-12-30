use std::collections::BTreeMap;
use std::path::PathBuf;

use gpui_kit::*;
use malakt_term::profile::Kind;
use malakt_words::say;
use serde::{Deserialize, Serialize};

use super::{TaskContext, Terms};

const SETTING: &str = "update.terminals";

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Bot {
    id: String,
    label: String,
    given: Option<String>,
    number: u32,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Kept {
    profile: String,
    folder: Option<String>,
    task: Option<TaskContext>,
    bot: Option<Bot>,
    lent: bool,
    hidden: bool,
    active: bool,
}

struct Seen {
    kept: Kept,
    wsl: Option<(String, String)>,
}

impl Terms {
    fn seen(&self) -> Vec<Seen> {
        let live = self.tabs.iter().filter(|tab| tab.exit.is_none());
        live.map(|tab| {
            let env = |name: &str| {
                let found = tab.env.iter().find(|(key, _)| key == name);
                found.map(|(_, value)| value.clone()).unwrap_or_default()
            };
            let task = tab.task.as_ref().map(|title| TaskContext {
                id: env("MALAKT_TASK_ID"),
                title: title.to_string(),
                workspace: env("MALAKT_WORKSPACE"),
                dir: None,
            });
            let bot = tab.bot_id.as_ref().map(|id| Bot {
                id: id.to_string(),
                label: tab.bot.clone().unwrap_or_default().to_string(),
                given: tab.bot_given.as_ref().map(|name| name.to_string()),
                number: tab.bot_number,
            });
            let in_wsl = tab.profile.kind == Kind::Wsl;
            let own = (!in_wsl).then(|| tab.terminal.own_dir()).flatten();
            let folder = own
                .map(|dir| dir.to_string_lossy().into_owned())
                .or_else(|| tab.terminal.reported_dir());
            Seen {
                kept: Kept {
                    profile: tab.profile.id.clone(),
                    folder,
                    task,
                    bot,
                    lent: tab.lent,
                    hidden: self.hidden.contains(&tab.id),
                    active: self.active == Some(tab.id),
                },
                wsl: (tab.job.clone().filter(|_| in_wsl))
                    .map(|job| (tab.profile.name.clone(), job)),
            }
        })
        .collect()
    }

    pub(super) fn load_kept(&mut self, cx: &mut Context<Self>) {
        let saved = self.db.read(cx).store.setting(SETTING);
        let kept = saved.map_err(|e| e.to_string()).and_then(|saved| {
            saved.map_or(Ok(Vec::new()), |saved| {
                serde_json::from_str(&saved).map_err(|e| e.to_string())
            })
        });
        match kept {
            Ok(kept) => self.to_reopen = kept,
            Err(e) => self.fail(say!("開いていたターミナルを読めませんでした: {e}", e), cx),
        }
        if !self.to_reopen.is_empty() {
            cx.spawn(async move |this, cx| {
                let _ = this.update(cx, |this, cx| this.reopen_kept(cx));
            })
            .detach();
        }
    }

    pub(super) fn reopen_kept(&mut self, cx: &mut Context<Self>) {
        if self.remote || self.to_reopen.is_empty() || !self.db.read(cx).unlocked {
            return;
        }
        let kept = std::mem::take(&mut self.to_reopen);
        let saved = self
            .db
            .update(cx, |db, _| db.store.set_setting(SETTING, None));
        if let Err(e) = saved {
            self.fail(
                say!("開いていたターミナルの控えを消せませんでした: {e}", e),
                cx,
            );
        }
        let before = self.active;
        let mut active = None;
        for one in kept {
            let folder = one.folder.clone().map(PathBuf::from);
            self.wsl_folder = one.folder.clone();
            self.for_bot = one.bot.as_ref().map(|bot| bot.id.clone());
            let opened = self.open_tab(Some(&one.profile), false, one.task, folder, cx);
            self.for_bot = None;
            self.wsl_folder = None;
            let Some(id) = opened else {
                continue;
            };
            if let Some(tab) = self.tabs.iter_mut().find(|tab| tab.id == id) {
                tab.lent = one.lent;
                if let Some(bot) = one.bot {
                    tab.bot = Some(bot.label.into());
                    tab.bot_id = Some(bot.id.into());
                    tab.bot_given = bot.given.map(Into::into);
                    tab.bot_number = bot.number;
                }
            }
            if one.hidden {
                self.hidden.push(id);
            }
            if one.active {
                active = Some(id);
            }
        }
        self.active = active.or(before);
        self.focus_wanted = false;
        self.settle_active();
        self.watch_idle(cx);
        cx.notify();
    }
}

fn with_folders(
    seen: Vec<Seen>,
    ask: impl Fn(&str, &[String]) -> std::io::Result<Vec<(String, String)>>,
) -> Vec<Kept> {
    let mut jobs = BTreeMap::<String, Vec<String>>::new();
    for (distro, job) in seen.iter().filter_map(|one| one.wsl.clone()) {
        jobs.entry(distro).or_default().push(job);
    }
    let mut folders = BTreeMap::new();
    for (distro, jobs) in jobs {
        match ask(&distro, &jobs) {
            Ok(found) => folders.extend(found),
            Err(error) => eprintln!(
                "{}",
                say!(
                    "WSL のターミナルの場所を調べられませんでした: {error}",
                    error
                )
            ),
        }
    }
    seen.into_iter()
        .map(|Seen { mut kept, wsl }| {
            if let Some(folder) = wsl.and_then(|(_, job)| folders.remove(&job)) {
                kept.folder = Some(folder);
            }
            kept
        })
        .collect()
}

pub(crate) fn gather(cx: &mut App) -> Task<Vec<Kept>> {
    let seen = super::shared(cx).read(cx).seen();
    cx.background_executor()
        .spawn(async move { with_folders(seen, malakt_ai::shell::wsl_folders) })
}

fn store(kept: Option<&[Kept]>, cx: &mut App) -> Result<(), String> {
    let value = kept
        .map(serde_json::to_string)
        .transpose()
        .map_err(|e| e.to_string())?;
    crate::db::shared(cx)
        .update(cx, |db, _| db.store.set_setting(SETTING, value.as_deref()))
        .map_err(|e| e.to_string())
}

pub(crate) fn save(kept: &[Kept], cx: &mut App) -> Result<(), String> {
    store((!kept.is_empty()).then_some(kept), cx)
}

pub(crate) fn forget(cx: &mut App) {
    if let Err(error) = store(None, cx) {
        eprintln!(
            "{}",
            say!(
                "開いていたターミナルの控えを消せませんでした: {e}",
                e = error
            )
        );
    }
}

#[cfg(test)]
mod tests {
    use super::{forget, save, with_folders, Kept, Seen, SETTING};
    use gpui_kit::App;

    fn seen(folder: &str, job: Option<&str>) -> Seen {
        Seen {
            kept: Kept {
                profile: "q7xk2mvp".into(),
                folder: Some(folder.into()),
                ..Kept::default()
            },
            wsl: job.map(|job| ("h3ndwzr".to_owned(), job.to_owned())),
        }
    }

    #[test]
    fn a_wsl_terminal_keeps_the_folder_its_distribution_tells() {
        let kept = with_folders(
            vec![seen("/w8rn", None), seen("/p5ke", Some("a"))],
            |distro, jobs| {
                assert_eq!((distro, jobs), ("h3ndwzr", &["a".to_owned()][..]));
                Ok(vec![("a".to_owned(), "/y4cn".to_owned())])
            },
        );
        let folders: Vec<_> = kept.iter().map(|one| one.folder.as_deref()).collect();
        assert_eq!(folders, [Some("/w8rn"), Some("/y4cn")]);
    }

    #[gpui_kit::test]
    fn kept_terminals_stay_saved_until_they_are_forgotten(cx: &mut gpui_kit::TestAppContext) {
        cx.update(|cx| crate::init(malakt_core::Store::open_in_memory().unwrap(), cx));
        let kept = vec![seen("/w8rn", None).kept];
        let saved = |cx: &mut App| {
            let db = crate::db::shared(cx);
            let value = db.read(cx).store.setting(SETTING).unwrap();
            value.map(|value| serde_json::from_str::<Vec<Kept>>(&value).unwrap())
        };
        cx.update(|cx| {
            save(&kept, cx).unwrap();
            assert_eq!(saved(cx), Some(kept.clone()));
            forget(cx);
            assert_eq!(saved(cx), None);
        });
    }
}
