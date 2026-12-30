use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use gpui_kit::*;

const TICK: Duration = Duration::from_millis(50);

#[derive(Default)]
struct Playing(Option<(PathBuf, Arc<AtomicBool>)>);

impl Global for Playing {}

pub fn plays(path: &Path) -> bool {
    path.extension().is_some_and(|ext| ext == "mp3")
}

pub fn is_playing(path: &Path, cx: &App) -> bool {
    cx.try_global::<Playing>()
        .and_then(|playing| playing.0.as_ref())
        .is_some_and(|(now, _)| now == path)
}

fn sound(path: &Path, stop: &AtomicBool) -> Result<(), String> {
    let file = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let source = rodio::Decoder::try_from(file).map_err(|e| e.to_string())?;
    let mut stream =
        rodio::OutputStreamBuilder::open_default_stream().map_err(|e| e.to_string())?;
    stream.log_on_drop(false);
    let sink = rodio::Sink::connect_new(stream.mixer());
    sink.append(source);
    while !sink.empty() && !stop.load(Ordering::Relaxed) {
        std::thread::sleep(TICK);
    }
    Ok(())
}

pub fn toggle(path: PathBuf, cx: &mut App, failed: impl FnOnce(String, &mut App) + 'static) {
    let playing = cx.default_global::<Playing>();
    let before = playing.0.take();
    if let Some((_, stop)) = &before {
        stop.store(true, Ordering::Relaxed);
    }
    if before.is_some_and(|(now, _)| now == path) {
        cx.refresh_windows();
        return;
    }
    let stop = Arc::new(AtomicBool::new(false));
    playing.0 = Some((path.clone(), stop.clone()));
    cx.refresh_windows();
    let held = stop.clone();
    let done = cx
        .background_executor()
        .spawn(async move { sound(&path, &held) });
    cx.spawn(async move |cx| {
        let done = done.await;
        cx.update(|cx| {
            let playing = cx.default_global::<Playing>();
            if playing
                .0
                .as_ref()
                .is_some_and(|(_, now)| Arc::ptr_eq(now, &stop))
            {
                playing.0 = None;
                cx.refresh_windows();
            }
            if let Err(why) = done {
                failed(why, cx);
            }
        });
    })
    .detach();
}
