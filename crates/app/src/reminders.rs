use malakt_words::say;
use std::sync::Arc;
use std::time::Duration;

use gpui_kit::*;
use malakt_core::remind::{Link, Outcome, Snapshot};
use malakt_core::Status;
pub use malakt_reminders::Target;

use crate::db::{self, Db};

pub type Run = Arc<dyn Fn(Snapshot, Vec<Link>) -> Result<Outcome, String> + Send + Sync>;

pub struct Reminders {
    pub target: Option<Target>,
    pub run: Run,
}

impl Global for Reminders {}

pub struct Mirror {
    db: Entity<Db>,
    running: bool,
    again: bool,
    stopped: bool,
    last: Option<Snapshot>,
    remote: bool,
    _watch: Subscription,
}

pub const KEY: &str = "reminders";

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum Cmd {
    Resume,
}

fn target_name(target: Option<Target>) -> Option<&'static str> {
    match target? {
        Target::Reminders => Some("reminders"),
        Target::Toasts => Some("toasts"),
    }
}

fn target_named(name: &str) -> Option<Target> {
    match name {
        "reminders" => Some(Target::Reminders),
        "toasts" => Some(Target::Toasts),
        _ => None,
    }
}

impl crate::ipc::Shared for Mirror {
    type Cmd = Cmd;

    fn shown(
        &self,
        _only: Option<&std::collections::HashSet<String>>,
        cx: &App,
    ) -> serde_json::Map<String, serde_json::Value> {
        let mut fields = serde_json::Map::new();
        fields.insert(
            "target".into(),
            serde_json::json!(target_name(cx.global::<Reminders>().target)),
        );
        fields
    }

    fn take(&mut self, fields: serde_json::Map<String, serde_json::Value>, cx: &mut Context<Self>) {
        if let Some(name) = crate::ipc::field::<Option<String>>(&fields, "target") {
            let target = name.as_deref().and_then(target_named);
            if cx.global::<Reminders>().target != target {
                cx.global_mut::<Reminders>().target = target;
                cx.notify();
            }
        }
    }

    fn run(&mut self, cmd: Cmd, _cx: &mut Context<Self>) {
        match cmd {
            Cmd::Resume => self.stopped = false,
        }
    }

    fn take_event(&mut self, event: serde_json::Value, cx: &mut Context<Self>) {
        if let Some(text) = event.get("failed").and_then(serde_json::Value::as_str) {
            cx.emit(Failed(text.to_owned().into()));
        }
    }
}

pub struct Failed(pub SharedString);

impl EventEmitter<Failed> for Mirror {}

struct Shared(Entity<Mirror>);

impl Global for Shared {}

pub fn shared(cx: &App) -> Entity<Mirror> {
    cx.global::<Shared>().0.clone()
}

pub fn menu_label(cx: &App) -> Option<&'static str> {
    let on = enabled(cx);
    Some(match (cx.global::<Reminders>().target?, on) {
        (Target::Reminders, false) => say!("リマインダーと連携する"),
        (Target::Reminders, true) => say!("リマインダーとの連携を解除する"),
        (Target::Toasts, false) => say!("期限の通知を予約する"),
        (Target::Toasts, true) => say!("期限の通知の予約を解除する"),
    })
}

pub fn setting_label(cx: &App) -> Option<&'static str> {
    Some(match cx.global::<Reminders>().target? {
        Target::Reminders => say!("リマインダーと連携"),
        Target::Toasts => say!("期限の通知を予約"),
    })
}

pub fn is_app(cx: &App) -> bool {
    cx.global::<Reminders>().target == Some(Target::Reminders)
}

pub fn enabled(cx: &App) -> bool {
    db::shared(cx)
        .read(cx)
        .store
        .reminders_enabled()
        .unwrap_or(false)
}

pub fn connect_system(cx: &mut App) {
    cx.set_global(Reminders {
        target: malakt_reminders::target(),
        run: Arc::new(|snapshot, links| {
            malakt_reminders::run(crate::app_id(), crate::app_name(), &snapshot, &links)
        }),
    });
}

pub fn init(cx: &mut App) {
    cx.set_global(Reminders {
        target: None,
        run: Arc::new(|_, _| Err(say!("この OS にはリマインダーがありません").into())),
    });
    let db = db::shared(cx);
    let remote = crate::ipc::is_child(cx);
    let sync = cx.new(|cx| Mirror {
        _watch: cx.observe(&db, |this: &mut Mirror, _, cx| this.request(false, cx)),
        db,
        running: false,
        again: false,
        stopped: false,
        last: None,
        remote,
    });
    cx.set_global(Shared(sync.clone()));
    if remote {
        crate::ipc::hold(KEY, &sync, cx);
        return;
    }
    crate::ipc::share(KEY, &sync, cx);
    cx.observe_global::<Reminders>(|cx| crate::ipc::mark(KEY, cx))
        .detach();
    let weak = sync.downgrade();
    cx.spawn(async move |cx| loop {
        if weak.update(cx, |this, cx| this.request(true, cx)).is_err() {
            break;
        }
        cx.background_executor()
            .timer(Duration::from_secs(60))
            .await;
    })
    .detach();
}

pub fn set_enabled(on: bool, cx: &mut App) -> malakt_core::Result<()> {
    shared(cx).update(cx, |sync, cx| sync.resume(cx))?;
    db::shared(cx).update(cx, |db, cx| {
        db.store.set_reminders_enabled(on)?;
        cx.notify();
        Ok(())
    })
}

impl Mirror {
    fn resume(&mut self, cx: &mut Context<Self>) -> malakt_core::Result<()> {
        if !self.remote {
            self.stopped = false;
            return Ok(());
        }
        if crate::ipc::call(KEY, &Cmd::Resume, cx) {
            Ok(())
        } else {
            Err(malakt_core::Error::Invalid(
                say!("リマインダーとの連携をアプリに頼めませんでした").into(),
            ))
        }
    }

    fn failed(&mut self, text: SharedString, cx: &mut Context<Self>) {
        if !self.remote {
            crate::ipc::send_event(KEY, serde_json::json!({ "failed": text.as_ref() }), cx);
        }
        cx.emit(Failed(text));
    }

    pub fn request(&mut self, poll: bool, cx: &mut Context<Self>) {
        let at_phone = self.db.read(cx).at_phone();
        if at_phone || self.remote || self.stopped || cx.global::<Reminders>().target.is_none() {
            return;
        }
        let read = {
            let store = &self.db.read(cx).store;
            store.reminders_enabled().and_then(|on| {
                let links = store.reminder_links()?;
                let snapshot = if on {
                    store.reminder_snapshot()?
                } else {
                    Snapshot::default()
                };
                Ok((on, snapshot, links))
            })
        };
        let (on, snapshot, links) = match read {
            Ok(read) => read,
            Err(error) => {
                self.failed(
                    say!("リマインダーに渡すタスクを読めませんでした。{error}", error).into(),
                    cx,
                );
                return;
            }
        };
        if !on && links.is_empty() {
            self.last = None;
            return;
        }
        if self.running {
            self.again = true;
            return;
        }
        if !poll && self.last.as_ref() == Some(&snapshot) {
            return;
        }
        self.running = true;
        let run = cx.global::<Reminders>().run.clone();
        let wanted = snapshot.clone();
        let task = cx
            .background_executor()
            .spawn(async move { run(snapshot, links) });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| this.finish(wanted, result, cx));
        })
        .detach();
    }

    fn finish(
        &mut self,
        wanted: Snapshot,
        result: Result<Outcome, String>,
        cx: &mut Context<Self>,
    ) {
        self.running = false;
        let outcome = match result {
            Ok(outcome) => outcome,
            Err(error) => {
                self.stopped = true;
                self.again = false;
                let saved = self.db.update(cx, |db, cx| {
                    cx.notify();
                    db.store.set_reminders_enabled(false)
                });
                let text = match saved {
                    Ok(()) => error,
                    Err(save) => say!("{error}（設定も保存できませんでした。{save}）", error, save),
                };
                self.failed(text.into(), cx);
                return;
            }
        };
        let mut errors = outcome.errors.clone();
        let changed = self.db.update(cx, |db, cx| {
            let store = &mut db.store;
            match store.reminder_links() {
                Ok(links) if links == outcome.links => {}
                _ => {
                    if let Err(error) = store.replace_reminder_links(&outcome.links) {
                        errors.push(say!("連携の控えを保存できませんでした。{error}", error));
                    }
                }
            }
            let turns = outcome
                .completed
                .iter()
                .map(|id| (id, Status::Completed))
                .chain(outcome.reopened.iter().map(|id| (id, Status::NeedsAction)));
            let mut changed = false;
            for (id, status) in turns {
                match store.acting(malakt_core::Actor::Reminders, |s| {
                    s.set_task_status(id, status)
                }) {
                    Ok(_) => changed = true,
                    Err(malakt_core::Error::NotFound(_)) => {}
                    Err(error) => errors.push(error.to_string()),
                }
            }
            if changed {
                cx.notify();
            }
            changed
        });
        self.last = errors.is_empty().then_some(wanted);
        if !errors.is_empty() {
            self.failed(failure_text(&errors).into(), cx);
        }
        if std::mem::take(&mut self.again) && !changed {
            self.request(false, cx);
        }
    }
}

fn failure_text(errors: &[String]) -> String {
    match errors {
        [only] => say!("リマインダーに反映できませんでした。{only}", only),
        [first, ..] => say!(
            "リマインダーに反映できませんでした（{n} 件）。{first}",
            n = errors.len(),
            first
        ),
        [] => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use gpui_kit::TestAppContext;
    use malakt_core::remind::Memory;
    use malakt_core::{Status, Store, TaskDraft};

    use super::{failure_text, menu_label, set_enabled, setting_label, shared, Reminders, Target};
    use crate::db;

    fn start(cx: &mut TestAppContext, target: Target) -> Arc<Mutex<Memory>> {
        cx.update(|cx| crate::init(Store::open_in_memory().unwrap(), cx));
        let os = Arc::new(Mutex::new(Memory::default()));
        let inside = os.clone();
        cx.update(|cx| {
            cx.set_global(Reminders {
                target: Some(target),
                run: Arc::new(move |snapshot, links| {
                    Ok(malakt_core::remind::sync(
                        &mut *inside.lock().unwrap(),
                        &snapshot,
                        &links,
                    ))
                }),
            })
        });
        os
    }

    fn status(cx: &mut TestAppContext, id: &str) -> Status {
        cx.update(|cx| db::shared(cx).read(cx).store.task(id).unwrap().status)
    }

    #[gpui_kit::test]
    fn the_menu_names_what_turning_it_on_or_off_does(cx: &mut TestAppContext) {
        start(cx, Target::Reminders);
        cx.update(|cx| {
            assert_eq!(menu_label(cx), Some("リマインダーと連携する"));
            assert_eq!(setting_label(cx), Some("リマインダーと連携"));
            set_enabled(true, cx).unwrap();
            assert_eq!(menu_label(cx), Some("リマインダーとの連携を解除する"));
            cx.set_global(Reminders {
                target: Some(Target::Toasts),
                run: Arc::new(|_, _| Ok(Default::default())),
            });
            assert_eq!(menu_label(cx), Some("期限の通知の予約を解除する"));
            assert_eq!(setting_label(cx), Some("期限の通知を予約"));
            set_enabled(false, cx).unwrap();
            assert_eq!(menu_label(cx), Some("期限の通知を予約する"));
            cx.set_global(Reminders {
                target: None,
                run: Arc::new(|_, _| Ok(Default::default())),
            });
            assert_eq!(menu_label(cx), None);
            assert_eq!(setting_label(cx), None);
        });
    }

    #[gpui_kit::test]
    fn a_task_reopened_in_reminders_is_reopened_in_the_app(cx: &mut TestAppContext) {
        let os = start(cx, Target::Reminders);
        let id = cx.update(|cx| {
            db::shared(cx).update(cx, |db, cx| {
                let draft = TaskDraft::titled("z5mq8tkw");
                let task = db.store.create_task(None, &draft).unwrap();
                cx.notify();
                task.id
            })
        });
        cx.update(|cx| set_enabled(true, cx).unwrap());
        cx.run_until_parked();
        cx.update(|cx| {
            db::shared(cx).update(cx, |db, cx| {
                db.store.set_task_status(&id, Status::Completed).unwrap();
                cx.notify();
            })
        });
        cx.run_until_parked();
        let done = |os: &Arc<Mutex<Memory>>| {
            os.lock()
                .unwrap()
                .items
                .values()
                .find(|(_, item)| item.title == "z5mq8tkw")
                .map(|(_, item)| item.done)
        };
        assert_eq!(done(&os), Some(true));

        for (_, item) in os.lock().unwrap().items.values_mut() {
            item.done = false;
        }
        cx.update(|cx| shared(cx).update(cx, |m, cx| m.request(true, cx)));
        cx.run_until_parked();
        assert_eq!(status(cx, &id), Status::NeedsAction);
        assert_eq!(done(&os), Some(false));
    }

    #[test]
    fn many_failures_show_the_first_and_the_count() {
        let one = ["「A」: 保存できませんでした".to_owned()];
        assert_eq!(
            failure_text(&one),
            "リマインダーに反映できませんでした。「A」: 保存できませんでした"
        );
        let many = [one[0].clone(), "「B」: 保存できませんでした".to_owned()];
        assert_eq!(
            failure_text(&many),
            "リマインダーに反映できませんでした（2 件）。「A」: 保存できませんでした"
        );
    }
}
