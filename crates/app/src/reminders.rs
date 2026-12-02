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
    _watch: Subscription,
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
        (Target::Reminders, false) => "リマインダーと連携する",
        (Target::Reminders, true) => "リマインダーとの連携を解除する",
        (Target::Toasts, false) => "期限の通知を予約する",
        (Target::Toasts, true) => "期限の通知の予約を解除する",
    })
}

pub fn setting_label(cx: &App) -> Option<&'static str> {
    Some(match cx.global::<Reminders>().target? {
        Target::Reminders => "リマインダーと連携",
        Target::Toasts => "期限の通知を予約",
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
        run: Arc::new(|_, _| Err("この OS にはリマインダーがありません".into())),
    });
    let db = db::shared(cx);
    let sync = cx.new(|cx| Mirror {
        _watch: cx.observe(&db, |this: &mut Mirror, _, cx| this.request(false, cx)),
        db,
        running: false,
        again: false,
        stopped: false,
        last: None,
    });
    cx.set_global(Shared(sync.clone()));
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
    shared(cx).update(cx, |sync, _| sync.stopped = false);
    db::shared(cx).update(cx, |db, cx| {
        db.store.set_reminders_enabled(on)?;
        cx.notify();
        Ok(())
    })
}

impl Mirror {
    pub fn request(&mut self, poll: bool, cx: &mut Context<Self>) {
        if self.stopped || cx.global::<Reminders>().target.is_none() {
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
                cx.emit(Failed(
                    format!("リマインダーに渡すタスクを読めませんでした。{error}").into(),
                ));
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
                    Err(save) => format!("{error}（設定も保存できませんでした。{save}）"),
                };
                cx.emit(Failed(text.into()));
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
                        errors.push(format!("連携の控えを保存できませんでした。{error}"));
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
            cx.emit(Failed(failure_text(&errors).into()));
        }
        if std::mem::take(&mut self.again) && !changed {
            self.request(false, cx);
        }
    }
}

fn failure_text(errors: &[String]) -> String {
    match errors {
        [only] => format!("リマインダーに反映できませんでした。{only}"),
        [first, ..] => format!(
            "リマインダーに反映できませんでした（{} 件）。{first}",
            errors.len()
        ),
        [] => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::failure_text;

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
