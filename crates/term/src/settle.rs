use std::io;
use std::sync::{Arc, Mutex};

use alacritty_terminal::event::{OnResize, WindowSize};
use alacritty_terminal::tty::{self, ChildEvent, EventedPty, EventedReadWrite};
use polling::{Event, PollMode, Poller};

pub struct Pty {
    inner: tty::Pty,
    reader: Reader,
}

impl Pty {
    pub fn new(inner: tty::Pty, taps: Arc<Taps>) -> io::Result<Self> {
        #[cfg(target_os = "linux")]
        {
            let mut inner = inner;
            let reader = Reader {
                inner: inner.reader().try_clone()?,
                taps,
            };
            Ok(Self { inner, reader })
        }
        #[cfg(not(target_os = "linux"))]
        Ok(Self {
            inner,
            reader: Reader {
                inner: std::ptr::null_mut(),
                taps,
            },
        })
    }
}

#[derive(Default)]
pub struct Taps(Mutex<Vec<(u64, Tap)>>);

pub type Tap = Box<dyn Fn(crate::Feed<'_>) + Send + Sync>;

impl Taps {
    pub fn send(&self, feed: crate::Feed<'_>) {
        for (_, tap) in self.0.lock().unwrap().iter() {
            tap(feed);
        }
    }

    pub fn add(&self, id: u64, tap: Tap) {
        let mut taps = self.0.lock().unwrap();
        taps.retain(|(at, _)| *at != id);
        taps.push((id, tap));
    }

    pub fn remove(&self, id: u64) {
        self.0.lock().unwrap().retain(|(at, _)| *at != id);
    }
}

pub struct Reader {
    #[cfg(target_os = "linux")]
    inner: std::fs::File,
    #[cfg(not(target_os = "linux"))]
    inner: *mut <tty::Pty as EventedReadWrite>::Reader,
    taps: Arc<Taps>,
}

#[cfg(not(target_os = "linux"))]
unsafe impl Send for Reader {}

impl io::Read for Reader {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        #[cfg(target_os = "linux")]
        let read = match self.inner.read(buf) {
            Err(err) if err.raw_os_error() == Some(libc::EIO) => Ok(0),
            other => other,
        };
        #[cfg(not(target_os = "linux"))]
        let read = unsafe { (*self.inner).read(buf) };
        let read = read?;
        if read > 0 {
            self.taps.send(crate::Feed::Bytes(&buf[..read]));
        }
        Ok(read)
    }
}

impl EventedReadWrite for Pty {
    type Reader = Reader;
    type Writer = <tty::Pty as EventedReadWrite>::Writer;

    unsafe fn register(
        &mut self,
        poll: &Arc<Poller>,
        event: Event,
        mode: PollMode,
    ) -> io::Result<()> {
        unsafe { self.inner.register(poll, event, mode) }
    }

    fn reregister(&mut self, poll: &Arc<Poller>, event: Event, mode: PollMode) -> io::Result<()> {
        self.inner.reregister(poll, event, mode)
    }

    fn deregister(&mut self, poll: &Arc<Poller>) -> io::Result<()> {
        self.inner.deregister(poll)
    }

    fn reader(&mut self) -> &mut Self::Reader {
        #[cfg(not(target_os = "linux"))]
        {
            self.reader.inner = self.inner.reader();
        }
        &mut self.reader
    }

    fn writer(&mut self) -> &mut Self::Writer {
        self.inner.writer()
    }
}

impl EventedPty for Pty {
    fn next_child_event(&mut self) -> Option<ChildEvent> {
        self.inner.next_child_event()
    }
}

impl OnResize for Pty {
    fn on_resize(&mut self, size: WindowSize) {
        self.inner.on_resize(size);
    }
}
