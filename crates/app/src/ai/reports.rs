use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use gpui_kit::Task;
use malakt_ai::{clip_tail, MAX_TOOL_OUTPUT_CHARS};

pub(super) struct JobResult {
    pub(super) text: String,
    pub(super) session: Option<String>,
    pub(super) failed: Option<String>,
    pub(super) pasted: Vec<String>,
}

pub(super) struct AgentDone {
    pub(super) title: String,
    pub(super) task: String,
    pub(super) result: Result<JobResult, String>,
}

pub(super) enum AgentEvent {
    Done(AgentDone),
    Talk(String),
    Poke,
}

type Bell = Box<dyn Fn() + Send>;

pub(super) struct Reports {
    tx: async_channel::Sender<AgentEvent>,
    rx: async_channel::Receiver<AgentEvent>,
    left: Mutex<usize>,
    bell: Mutex<Option<Bell>>,
}

fn open<T>(lock: &Mutex<T>) -> MutexGuard<'_, T> {
    lock.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Reports {
    fn new() -> Arc<Self> {
        let (tx, rx) = async_channel::unbounded();
        Arc::new(Self {
            tx,
            rx,
            left: Mutex::new(0),
            bell: Mutex::default(),
        })
    }

    pub(super) fn left(&self) -> usize {
        *open(&self.left)
    }

    pub(super) fn tell(&self, event: AgentEvent) {
        drop(self.tx.try_send(event));
        if let Some(bell) = &*open(&self.bell) {
            bell();
        }
    }

    pub(super) async fn next(&self) -> Option<AgentEvent> {
        self.rx.recv().await.ok()
    }

    pub(super) fn ring(&self, bell: impl Fn() + Send + 'static) {
        *open(&self.bell) = Some(Box::new(bell));
    }

    pub(super) fn ready(&self, first: Option<AgentEvent>) -> Option<String> {
        let mut left = open(&self.left);
        let mut done = Vec::new();
        let mut talks = Vec::new();
        for event in first
            .into_iter()
            .chain(std::iter::from_fn(|| self.rx.try_recv().ok()))
        {
            match event {
                AgentEvent::Done(one) => done.push(one),
                AgentEvent::Talk(text) => talks.push(text),
                AgentEvent::Poke => {}
            }
        }
        if done.is_empty() && talks.is_empty() {
            return None;
        }
        *left = left.saturating_sub(done.len() + talks.len());
        if done.is_empty() {
            let left = *left;
            let mut text = talks.join("\n\n");
            if left > 0 {
                text = format!(
                    "ほかに頼んだ {left} 件の作業は裏で動いています。結果は終わったものから順にこの会話に届きます。\n{text}"
                );
            }
            return Some(text);
        }
        talks.push(agents_report(&done, *left));
        Some(talks.join("\n\n"))
    }
}

pub(super) enum ShellNews {
    Ended(Result<String, String>),
    Heard,
    Due,
}

pub(super) struct AgentWait {
    pub(super) reports: Arc<Reports>,
    pub(super) waiting: bool,
    pub(super) called: bool,
    tasks: Vec<Task<()>>,
    shell: Option<async_channel::Sender<ShellNews>>,
}

impl AgentWait {
    pub(super) fn new() -> Self {
        Self {
            reports: Reports::new(),
            waiting: false,
            called: false,
            tasks: Vec::new(),
            shell: None,
        }
    }

    pub(super) fn left(&self) -> usize {
        self.reports.left()
    }

    pub(super) fn begin(&mut self, tasks: Vec<Task<()>>) {
        *open(&self.reports.left) += tasks.len();
        self.tasks.extend(tasks);
    }

    pub(super) fn listen(&mut self, shell: async_channel::Sender<ShellNews>) {
        self.shell = Some(shell);
    }

    pub(super) fn poke(&self) {
        if let Some(shell) = &self.shell {
            let _ = shell.try_send(ShellNews::Heard);
        }
        if self.left() > 0 {
            self.reports.tell(AgentEvent::Poke);
        }
    }

    pub(super) fn clear(&mut self) {
        *self = Self::new();
    }
}

fn agents_report(done: &[AgentDone], left: usize) -> String {
    let count = done.len();
    let failed = done
        .iter()
        .filter(|one| one.result.as_ref().map_or(true, |r| r.failed.is_some()))
        .count();
    let mut text = if failed == 0 {
        format!("並列で頼んだ作業のうち {count} 件が終わりました。")
    } else {
        format!(
            "並列で頼んだ作業のうち {} 件が終わり、{failed} 件が失敗しました。",
            count - failed
        )
    };
    if left > 0 {
        text.push_str(&format!(
            "残りの {left} 件は裏で動いています。残りの結果は、終わったものから順にこの会話に届きます。\
             全部を待たずに、届いた結果をその都度処理して、ユーザーに短く伝えてください（待つためのツールは呼ばないでください）。"
        ));
    } else {
        text.push_str("これで頼んだ作業は全部終わりました。");
    }
    text.push_str(
        "終わった作業の結果は、それぞれのタスクのコメントに書いてあります（add_comment で書き直さないでください）。\n",
    );
    if failed > 0 {
        text.push_str(
            "失敗した作業の続きは、その作業の session_id を渡して頼み直すと、止まったところから始まります。\n",
        );
    }
    let each = (MAX_TOOL_OUTPUT_CHARS / count.max(1))
        .saturating_sub(200)
        .max(300);
    for AgentDone {
        title,
        task,
        result,
    } in done
    {
        text.push_str(&format!("\n## {title}\ntask_id: {task}\n"));
        let result = match result {
            Ok(result) => result,
            Err(why) => {
                text.push_str(&format!("失敗: {why}\n"));
                continue;
            }
        };
        if let Some(session) = &result.session {
            text.push_str(&format!("session_id: {session}\n"));
        }
        if let Some(why) = &result.failed {
            text.push_str(&format!("失敗: {why}\n"));
        }
        if !result.pasted.is_empty() {
            text.push_str(&format!(
                "タスクの URL 欄に貼った URL: {}\n",
                result.pasted.join(" ")
            ));
        }
        text.push_str(&clip_tail(result.text.trim_end(), each));
        text.push('\n');
    }
    text
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;

    fn done(title: &str) -> AgentEvent {
        AgentEvent::Done(AgentDone {
            title: title.into(),
            task: "k3vd9wqa".into(),
            result: Ok(JobResult {
                text: "名前はまだ無い。".into(),
                session: Some("w5t2hx8b".into()),
                failed: None,
                pasted: Vec::new(),
            }),
        })
    }

    #[test]
    fn a_report_tells_what_ended_and_how_many_are_left() {
        let mut wait = AgentWait::new();
        wait.begin(vec![Task::ready(()), Task::ready(())]);
        let reports = wait.reports.clone();
        assert_eq!(reports.ready(None), None);
        reports.tell(done("吾輩は猫である。"));
        let report = reports.ready(None).unwrap();
        assert!(report.contains("## 吾輩は猫である。\ntask_id: k3vd9wqa\nsession_id: w5t2hx8b"));
        assert!(report.contains("残りの 1 件") && report.contains("名前はまだ無い。"));
        assert_eq!(wait.left(), 1);
        reports.tell(AgentEvent::Talk("m9z4q".into()));
        assert_eq!(reports.ready(None).as_deref(), Some("m9z4q"));
        assert_eq!(wait.left(), 0);
    }

    #[test]
    fn a_result_rings_the_bell_of_the_one_that_waits() {
        let wait = AgentWait::new();
        let rung = Arc::new(AtomicUsize::new(0));
        let heard = rung.clone();
        wait.reports.ring(move || {
            heard.fetch_add(1, Ordering::SeqCst);
        });
        wait.reports.tell(done("k9"));
        assert_eq!(rung.load(Ordering::SeqCst), 1);
    }
}
