use super::{Launch, Process, Spec, Started, Tree, Via, Way, WslJob, ENV_WSL_JOB};
use std::io::{BufRead, BufReader, PipeReader, PipeWriter, Write};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;

type Program = dyn Fn(Io) -> Option<i32> + Send + Sync;

#[derive(Default)]
struct Stop {
    stopped: Mutex<bool>,
    told: Condvar,
}

pub(crate) struct Io {
    pub round: usize,
    input: BufReader<PipeReader>,
    out: PipeWriter,
    err: PipeWriter,
    stop: Arc<Stop>,
}

impl Io {
    pub fn say(&mut self, line: &str) {
        let _ = writeln!(self.out, "{line}");
    }

    pub fn warn(&mut self, line: &str) {
        let _ = writeln!(self.err, "{line}");
    }

    pub fn says(&mut self, line: &str) -> bool {
        writeln!(self.out, "{line}").is_ok() && !*self.stop.stopped.lock().unwrap()
    }

    pub fn read(&mut self) -> String {
        let mut line = String::new();
        self.input.read_line(&mut line).unwrap();
        line.trim_end().to_owned()
    }

    pub fn read_all(&mut self) -> String {
        std::io::read_to_string(&mut self.input).unwrap()
    }

    pub fn wait_for_the_input_to_close(&mut self) {
        std::io::copy(&mut self.input, &mut std::io::sink()).unwrap();
    }

    pub fn wait_for_a_stop(&self) {
        let stopped = self.stop.stopped.lock().unwrap();
        drop(self.stop.told.wait_while(stopped, |stopped| !*stopped));
    }
}

struct Run {
    spec: Spec,
    way: Way,
    stop: Arc<Stop>,
}

pub(crate) struct Fake {
    program: Arc<Program>,
    runs: Mutex<Vec<Run>>,
    ended: Mutex<Vec<u32>>,
    wsl_ended: Mutex<usize>,
}

impl std::fmt::Debug for Fake {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Fake")
    }
}

impl Fake {
    pub fn new(program: impl Fn(Io) -> Option<i32> + Send + Sync + 'static) -> Arc<Self> {
        Arc::new(Self {
            program: Arc::new(program),
            runs: Mutex::default(),
            ended: Mutex::default(),
            wsl_ended: Mutex::default(),
        })
    }

    pub fn via(self: &Arc<Self>) -> Via {
        Via(self.clone())
    }

    pub fn started(&self) -> usize {
        self.runs.lock().unwrap().len()
    }

    pub fn ways(&self) -> Vec<Way> {
        self.runs.lock().unwrap().iter().map(|r| r.way).collect()
    }

    pub fn ended(&self) -> Vec<u32> {
        self.ended.lock().unwrap().clone()
    }

    pub fn wsl_ended(&self) -> usize {
        *self.wsl_ended.lock().unwrap()
    }

    fn stop(&self, wanted: impl Fn(u32, &Spec) -> bool) {
        for (pid, run) in (1..).zip(self.runs.lock().unwrap().iter()) {
            if wanted(pid, &run.spec) {
                *run.stop.stopped.lock().unwrap() = true;
                run.stop.told.notify_all();
            }
        }
    }
}

struct Playing {
    thread: Option<JoinHandle<Option<i32>>>,
    code: Option<i32>,
}

impl Process for Playing {
    fn wait(&mut self) -> std::io::Result<Option<i32>> {
        if let Some(thread) = self.thread.take() {
            self.code = thread.join().unwrap();
        }
        Ok(self.code)
    }

    fn try_wait(&mut self) -> std::io::Result<Option<Option<i32>>> {
        if self.thread.as_ref().is_some_and(|t| !t.is_finished()) {
            return Ok(None);
        }
        self.wait().map(Some)
    }
}

impl Launch for Fake {
    fn launch(&self, spec: &Spec, way: Way) -> std::io::Result<Started> {
        let (input, typed) = std::io::pipe()?;
        let (said, out) = std::io::pipe()?;
        let (warned, err) = std::io::pipe()?;
        let stop = Arc::new(Stop::default());
        let mut runs = self.runs.lock().unwrap();
        runs.push(Run {
            spec: spec.clone(),
            way,
            stop: stop.clone(),
        });
        let io = Io {
            round: runs.len(),
            input: BufReader::new(input),
            out,
            err,
            stop,
        };
        let program = self.program.clone();
        Ok(Started {
            input: way.input.then(|| Box::new(typed) as _),
            out: Some(Box::new(said)),
            err: Some(Box::new(warned)),
            process: Box::new(Playing {
                thread: Some(std::thread::spawn(move || program(io))),
                code: None,
            }),
            tree: Tree {
                pid: runs.len() as u32,
                #[cfg(windows)]
                job: None,
            },
        })
    }

    fn end(&self, tree: &Tree) -> std::io::Result<()> {
        self.ended.lock().unwrap().push(tree.pid);
        self.stop(|pid, _| pid == tree.pid);
        Ok(())
    }

    fn end_wsl(&self, job: &WslJob) -> std::io::Result<()> {
        *self.wsl_ended.lock().unwrap() += 1;
        let tag = (ENV_WSL_JOB.to_owned(), job.tag.clone());
        self.stop(|_, spec| spec.env.contains(&tag));
        Ok(())
    }
}
