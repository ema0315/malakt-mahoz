use malakt_media::{artwork_format, file_url_path, shown, targets, Command, Failure, Status};

fn players(list: &[(&str, Status)]) -> Vec<(String, Status)> {
    list.iter().map(|(n, s)| (n.to_string(), *s)).collect()
}

#[test]
fn commands_are_labelled_for_the_menu() {
    assert_eq!(Command::Play.label(), "再生");
    assert_eq!(Command::Pause.label(), "一時停止");
    assert_eq!(Command::Toggle.label(), "再生 / 一時停止");
    assert_eq!(Command::Next.label(), "次の曲");
    assert_eq!(Command::Previous.label(), "前の曲");
}

#[test]
fn failures_read_as_what_went_wrong() {
    let none = Failure::NoPlayer.to_string();
    let unsupported = Failure::Unsupported.to_string();
    let os = Failure::Os("q7xk2mvp".into()).to_string();
    assert!(!none.is_empty() && !unsupported.is_empty());
    assert!(none != unsupported && none != os && unsupported != os);
    assert!(os.ends_with("q7xk2mvp"), "{os}");
}

#[test]
fn the_three_desktop_oses_are_supported() {
    assert_eq!(
        malakt_media::supported(),
        cfg!(any(windows, target_os = "macos", target_os = "linux"))
    );
}

#[test]
fn artwork_formats_are_told_by_their_first_bytes() {
    assert_eq!(artwork_format(b"GIF87a...."), Some("gif"));
    assert_eq!(artwork_format(b"GIF89a...."), Some("gif"));
    assert_eq!(artwork_format(b"BM\0\0\0\0"), Some("bmp"));
    assert_eq!(artwork_format(b"\x89PNG\r\n\x1a\n"), Some("png"));
    assert_eq!(artwork_format(&[0xff, 0xd8, 0xff, 0xdb]), Some("jpeg"));
    assert_eq!(artwork_format(b"RIFF\x10\0\0\0WEBPVP8L"), Some("webp"));
}

#[test]
fn file_urls_become_paths() {
    assert_eq!(
        file_url_path("file:///q7xk/r4tn.png"),
        Some("/q7xk/r4tn.png".into())
    );
    assert_eq!(
        file_url_path("file:///q7xk/%E3%83%8B%E3%83%A3%E3%83%BC%E3%83%8B.jpg"),
        Some("/q7xk/ニャーニ.jpg".into())
    );
}

#[test]
fn toggling_pauses_what_is_playing() {
    use Status::*;
    let list = players(&[("a1", Playing), ("b2", Paused), ("c3", Playing)]);
    assert_eq!(
        targets(Command::Toggle, &list, None),
        [("a1", Command::Pause), ("c3", Command::Pause)]
    );
}

#[test]
fn toggling_with_nothing_playing_plays_the_last_paused_player() {
    use Status::*;
    let list = players(&[("a1", Paused), ("b2", Paused)]);
    assert_eq!(
        targets(Command::Toggle, &list, Some("b2")),
        [("b2", Command::Play)]
    );
    assert_eq!(
        targets(Command::Toggle, &list, None),
        [("a1", Command::Play)]
    );
}

#[test]
fn previous_goes_to_the_playing_player_or_the_one_to_resume() {
    use Status::*;
    let list = players(&[("a1", Paused), ("b2", Playing)]);
    assert_eq!(
        targets(Command::Previous, &list, None),
        [("b2", Command::Previous)]
    );
    let list = players(&[("a1", Stopped), ("b2", Paused)]);
    assert_eq!(
        targets(Command::Previous, &list, None),
        [("b2", Command::Previous)]
    );
    assert_eq!(
        targets(Command::Next, &list, Some("a1")),
        [("a1", Command::Next)]
    );
}

#[test]
fn the_shown_player_is_the_one_playing_then_the_last_one_used() {
    use Status::*;
    let list = players(&[("a1", Paused), ("b2", Playing)]);
    assert_eq!(shown(&list, Some("a1")), Some("b2"));
    let list = players(&[("a1", Paused), ("b2", Stopped)]);
    assert_eq!(shown(&list, Some("b2")), Some("b2"));
}
