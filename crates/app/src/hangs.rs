use gpui_kit::profiler::journal::{ForegroundEvent, ForegroundJournalEntry};
use gpui_kit::App;
use malakt_words::say;
use std::collections::HashMap;
use std::io::Write;
use std::time::{Duration, Instant};

const LONG: Duration = Duration::from_millis(4);

pub fn start(cx: &mut App) {
    let Some(mut path) = std::env::var_os("MALAKT_HANGS") else {
        return;
    };
    if std::env::var_os(crate::ipc::host::ENV).is_some() {
        path.push(format!(".{}", std::process::id()));
    }
    let mut file = match std::fs::File::create(&path) {
        Ok(file) => std::io::BufWriter::new(file),
        Err(e) => {
            eprintln!(
                "{}",
                say!("MALAKT_HANGS のファイルを作れませんでした: {e}", e)
            );
            return;
        }
    };
    let mut collector = cx.foreground_journal().collector();
    let origin = Instant::now();
    let mut seen = gpui_kit::redraw_counts();
    let spawned = std::thread::Builder::new()
        .name("malakt-hangs".into())
        .spawn(move || loop {
            std::thread::sleep(Duration::from_secs(1));
            let drained = collector.collect_unseen();
            let mut summary = summarize(&drained.entries, origin, drained.lost, &mut file);
            let now = gpui_kit::redraw_counts();
            if cfg!(target_os = "windows") {
                summary["redraws"] = serde_json::json!({
                    "full": now.full - seen.full,
                    "partial": now.partial - seen.partial,
                    "partial_pixels": now.partial_pixels - seen.partial_pixels,
                    "ops": now.ops - seen.ops,
                });
            }
            seen = now;
            if writeln!(file, "{summary}")
                .and_then(|()| file.flush())
                .is_err()
            {
                return;
            }
        });
    if let Err(e) = spawned {
        eprintln!(
            "{}",
            say!("メインスレッドを測るスレッドを起こせませんでした: {e}", e)
        );
    }
}

fn ms(d: Duration) -> f64 {
    (d.as_micros() as f64) / 1000.0
}

fn summarize(
    entries: &[ForegroundJournalEntry],
    origin: Instant,
    lost: u64,
    out: &mut impl Write,
) -> serde_json::Value {
    let mut spans: Vec<(Instant, Instant)> = Vec::new();
    let mut draws: HashMap<u64, (u32, f64, f64)> = HashMap::new();
    let mut tasks: HashMap<String, (u32, f64, f64)> = HashMap::new();
    let mut views: HashMap<&'static str, f64> = HashMap::new();
    let mut inputs = (0u32, 0.0f64, 0.0f64);
    let mut presents = (0u32, 0.0f64, 0.0f64);
    let mut small = 0.0f64;
    let mut longest = 0.0f64;
    let at = |i: Instant| ms(i.saturating_duration_since(origin));
    for entry in entries {
        let ForegroundJournalEntry::Event(event) = entry else {
            continue;
        };
        let took = ms(event.duration());
        match event {
            ForegroundEvent::View(view) => {
                *views.entry(view.name).or_default() += ms(view.self_duration);
                continue;
            }
            ForegroundEvent::SmallPolls(flush) => {
                small += ms(flush.summary.total);
                continue;
            }
            ForegroundEvent::TaskPoll(task) => {
                let key = format!("{}:{}", task.location.file(), task.location.line());
                let slot = tasks.entry(key.clone()).or_default();
                slot.0 += 1;
                slot.1 += took;
                slot.2 = slot.2.max(took);
                if event.duration() >= LONG {
                    let _ = writeln!(
                        out,
                        "{}",
                        serde_json::json!({"long": "task", "at": at(task.start), "ms": took, "where": key})
                    );
                }
            }
            ForegroundEvent::Draw(frame) => {
                let id = frame.window_id.as_u64();
                let slot = draws.entry(id).or_default();
                slot.0 += 1;
                slot.1 += took;
                slot.2 = slot.2.max(took);
                if event.duration() >= LONG {
                    let _ = writeln!(
                        out,
                        "{}",
                        serde_json::json!({
                            "long": "draw", "at": at(frame.draw_start), "ms": took, "window": id,
                            "layout": ms(frame.phases.request_layout),
                            "prepaint": ms(frame.phases.prepaint),
                            "paint": ms(frame.phases.paint),
                        })
                    );
                }
            }
            ForegroundEvent::Input(input) => {
                inputs.0 += 1;
                inputs.1 += took;
                inputs.2 = inputs.2.max(took);
                if event.duration() >= LONG {
                    let _ = writeln!(
                        out,
                        "{}",
                        serde_json::json!({"long": "input", "at": at(input.start), "ms": took, "kind": input.kind})
                    );
                }
            }
            ForegroundEvent::Present(_) => {
                presents.0 += 1;
                presents.1 += took;
                presents.2 = presents.2.max(took);
            }
            ForegroundEvent::Action(action) => {
                if event.duration() >= LONG {
                    let _ = writeln!(
                        out,
                        "{}",
                        serde_json::json!({"long": "action", "at": at(action.start), "ms": took, "name": action.name})
                    );
                }
            }
        }
        longest = longest.max(took);
        spans.push((event.start_time(), event.end_time()));
    }
    spans.sort();
    let mut busy = Duration::ZERO;
    let mut open: Option<(Instant, Instant)> = None;
    for (start, end) in spans {
        match &mut open {
            Some((_, e)) if start <= *e => *e = (*e).max(end),
            _ => {
                if let Some((s, e)) = open.take() {
                    busy += e.duration_since(s);
                }
                open = Some((start, end));
            }
        }
    }
    if let Some((s, e)) = open {
        busy += e.duration_since(s);
    }
    let mut top_tasks: Vec<_> = tasks.into_iter().collect();
    top_tasks.sort_by(|a, b| b.1 .1.total_cmp(&a.1 .1));
    top_tasks.truncate(6);
    let mut top_views: Vec<_> = views.into_iter().collect();
    top_views.sort_by(|a, b| b.1.total_cmp(&a.1));
    top_views.truncate(6);
    let round = |v: f64| (v * 100.0).round() / 100.0;
    serde_json::json!({
        "sec": round(ms(origin.elapsed()) / 1000.0),
        "busy_ms": round(ms(busy) + small),
        "longest_ms": round(longest),
        "small_polls_ms": round(small),
        "draws": draws.iter().map(|(w, (n, total, max))| serde_json::json!({"window": w, "n": n, "ms": round(*total), "max": round(*max)})).collect::<Vec<_>>(),
        "inputs": {"n": inputs.0, "ms": round(inputs.1), "max": round(inputs.2)},
        "presents": {"n": presents.0, "ms": round(presents.1), "max": round(presents.2)},
        "tasks": top_tasks.iter().map(|(k, (n, total, max))| serde_json::json!({"where": k, "n": n, "ms": round(*total), "max": round(*max)})).collect::<Vec<_>>(),
        "views": top_views.iter().map(|(k, v)| serde_json::json!({"view": k, "self_ms": round(*v)})).collect::<Vec<_>>(),
        "lost": lost,
    })
}
