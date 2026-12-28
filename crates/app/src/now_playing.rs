use malakt_words::say;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::sync::Arc;
use std::time::Duration;

use gpui_kit::{App, AppContext, Context, Entity, Global, Image, ImageFormat, SharedString};
use malakt_media::{Failure, NowPlaying};

pub const EVERY: Duration = Duration::from_secs(2);

#[derive(Clone)]
pub struct NowPlayingReader(pub Arc<dyn Fn() -> Result<Option<NowPlaying>, Failure> + Send + Sync>);

impl Global for NowPlayingReader {}

#[derive(Clone, Copy)]
pub struct TrackReading(pub bool);

impl Global for TrackReading {}

#[derive(Clone, PartialEq)]
pub struct Track {
    pub title: SharedString,
    pub artist: SharedString,
    pub album: SharedString,
    pub playing: bool,
    pub artwork: Option<Arc<Image>>,
}

#[derive(Default)]
pub struct Music {
    pub track: Option<Track>,
    pub error: Option<SharedString>,
    artwork: Option<(u64, Arc<Image>)>,
    asked: u64,
    shown: u64,
}

struct Shared(Entity<Music>);

impl Global for Shared {}

pub fn init(cx: &mut App) {
    let entity = cx.new(|_| Music::default());
    cx.set_global(Shared(entity));
    if !cx.has_global::<NowPlayingReader>() {
        cx.set_global(NowPlayingReader(Arc::new(malakt_media::now_playing)));
    }
    if !cx.has_global::<TrackReading>() {
        cx.set_global(TrackReading(!cfg!(target_os = "macos")));
    }
}

pub fn shared(cx: &App) -> Entity<Music> {
    cx.global::<Shared>().0.clone()
}

fn image(bytes: Vec<u8>) -> Option<Image> {
    let format = match malakt_media::artwork_format(&bytes)? {
        "png" => ImageFormat::Png,
        "jpeg" => ImageFormat::Jpeg,
        "gif" => ImageFormat::Gif,
        "webp" => ImageFormat::Webp,
        "bmp" => ImageFormat::Bmp,
        _ => return None,
    };
    Some(Image::from_bytes(format, bytes))
}

impl Music {
    pub fn read(&mut self, cx: &mut Context<Self>) {
        self.asked += 1;
        let ticket = self.asked;
        let reader = cx.global::<NowPlayingReader>().clone();
        let task = cx.background_executor().spawn(async move { (reader.0)() });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| this.apply(ticket, result, cx));
        })
        .detach();
    }

    pub fn read_soon(&mut self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(400))
                .await;
            let _ = this.update(cx, |this, cx| this.read(cx));
        })
        .detach();
    }

    fn apply(
        &mut self,
        ticket: u64,
        result: Result<Option<NowPlaying>, Failure>,
        cx: &mut Context<Self>,
    ) {
        if ticket < self.shown {
            return;
        }
        self.shown = ticket;
        let (track, error) = match result {
            Ok(Some(playing)) => (Some(self.track(playing)), None),
            Ok(None) | Err(Failure::NoPlayer | Failure::Unsupported) => (None, None),
            Err(e) => (
                None,
                Some(SharedString::from(say!(
                    "再生中の曲を読めませんでした: {e}",
                    e
                ))),
            ),
        };
        if track != self.track || error != self.error {
            self.track = track;
            self.error = error;
            cx.notify();
        }
    }

    fn track(&mut self, playing: NowPlaying) -> Track {
        let artwork = playing.artwork.and_then(|bytes| {
            let mut hasher = DefaultHasher::new();
            bytes.hash(&mut hasher);
            let key = hasher.finish();
            match &self.artwork {
                Some((old, image)) if *old == key => Some(image.clone()),
                _ => {
                    let image = Arc::new(image(bytes)?);
                    self.artwork = Some((key, image.clone()));
                    Some(image)
                }
            }
        });
        Track {
            title: playing.title.into(),
            artist: playing.artist.into(),
            album: playing.album.into(),
            playing: playing.playing,
            artwork,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[gpui_kit::test]
    fn 遅れて届いた古い答えは出さない(cx: &mut gpui_kit::TestAppContext) {
        let music = cx.new(|_| Music::default());
        let song = |title: &str| {
            Ok(Some(NowPlaying {
                title: title.into(),
                playing: true,
                ..Default::default()
            }))
        };
        music.update(cx, |m, cx| {
            m.apply(2, song("間中で一"), cx);
            m.apply(1, song("とで聞"), cx);
            assert_eq!(m.track.as_ref().unwrap().title, "間中で一");
            m.apply(3, Err(Failure::Os("という".into())), cx);
            assert!(m.track.is_none());
            assert!(m.error.as_ref().unwrap().contains("という"));
            m.apply(4, Err(Failure::NoPlayer), cx);
            assert!(m.track.is_none() && m.error.is_none());
        });
    }
}
