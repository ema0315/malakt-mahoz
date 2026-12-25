#![cfg(unix)]

use malakt_core::view::format_chat_time;

#[test]
fn chat_times_are_in_the_local_time_zone() {
    const ZONE: &str = "MALAKT_CHAT_TIME_ZONE";
    let at = chrono::DateTime::parse_from_rfc3339("2026-11-29T05:10:00Z")
        .unwrap()
        .timestamp_millis();
    let now = at + 50 * 60 * 1000;
    if let Ok(zone) = std::env::var(ZONE) {
        let expected = match zone.as_str() {
            "JST-9" => "今日 14:10",
            _ => "今日 5:10",
        };
        assert_eq!(format_chat_time(at, now), expected, "{zone}");
        return;
    }
    for zone in ["JST-9", "UTC0"] {
        let run = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "chat_times_are_in_the_local_time_zone",
                "--test-threads=1",
            ])
            .env("TZ", zone)
            .env(ZONE, zone)
            .output()
            .unwrap();
        assert!(
            run.status.success(),
            "{zone}: {}",
            String::from_utf8_lossy(&run.stdout)
        );
        assert!(
            String::from_utf8_lossy(&run.stdout).contains("1 passed"),
            "{zone}"
        );
    }
}
