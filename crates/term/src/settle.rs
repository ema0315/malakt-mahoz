//! シェルが終わる直前の出力を落とさないための PTY の包み。
//!
//! alacritty は、PTY から読んだ分を、端末の画面のロックが取れてから解釈する。
//! ロックを待つ間にもう一度読み、シェルが閉じたあとの PTY が `EIO` を返すと、
//! 読み終えていた分を解釈しないまま捨てる。画面を描いている最中にシェルが終わると、
//! 最後の出力（`echo last-words; exit 3` の行）が出ないまま消える。
//! Linux では、閉じたあとの `EIO` を「もう読むものがない」（0 バイト）として返し、
//! 読み終えていた分をロックが取れてから解釈させる。
//!
//! 読んだ分は、別のプロセスの写し（[`crate::Terminal::watch`]）にもそのまま渡す。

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
            // 同じ PTY を指す 2 つ目の口。登録は元の口のまま、読むのはこちらで行う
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

/// 読んだ分を渡す先（別のプロセスの写し）。番号ごとに 1 つ。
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

/// PTY の読み口。Linux では、閉じたあとの `EIO` を読み終わり（0 バイト）として返す。
/// 読んだ分は [`Taps`] にも渡す。
pub struct Reader {
    #[cfg(target_os = "linux")]
    inner: std::fs::File,
    /// 包んでいる PTY の読み口。[`Pty::reader`] で毎回指し直す（`Pty` が動いても指す先がずれない）。
    #[cfg(not(target_os = "linux"))]
    inner: *mut <tty::Pty as EventedReadWrite>::Reader,
    taps: Arc<Taps>,
}

// SAFETY: 指す先は同じ `Pty` が持つ読み口で、`Pty` と一緒に同じスレッドへ移る
#[cfg(not(target_os = "linux"))]
unsafe impl Send for Reader {}

impl io::Read for Reader {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        #[cfg(target_os = "linux")]
        let read = match self.inner.read(buf) {
            Err(err) if err.raw_os_error() == Some(libc::EIO) => Ok(0),
            other => other,
        };
        // SAFETY: `Pty::reader` で、`Pty` が持つ読み口を指し直してから読む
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
        // SAFETY: 包んでいる PTY の約束をそのまま引き継ぐ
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
