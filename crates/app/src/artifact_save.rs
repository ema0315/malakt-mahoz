use malakt_words::say;
use std::path::{Path, PathBuf};

use gpui_kit::component::notification::Notification;
use gpui_kit::component::WindowExt;
use gpui_kit::{App, Window};
use malakt_core::artifact::{self as core, Artifact};

use crate::state::MainView;

pub const ICON: &str = "file-down";

pub fn label() -> &'static str {
    say!("ダウンロード"; "save")
}

pub type Files = core::Files;

pub fn file_name(artifact: &Artifact, files: &Files) -> String {
    let extension = if files.is_empty() {
        artifact.kind.extension()
    } else {
        "zip"
    };
    crate::downloads::file_name(&artifact.title, extension)
}

fn whole(artifact: &Artifact, cx: &App) -> Result<(Artifact, Files), String> {
    crate::db::shared(cx)
        .read(cx)
        .store
        .artifact_download(artifact)
        .map_err(|e| {
            say!(
                "アーティファクト「{title}」のファイルを読めませんでした: {e}",
                title = artifact.title,
                e
            )
        })
}

fn bundle(artifact: &Artifact, files: &Files) -> Result<Vec<u8>, String> {
    core::bundle(artifact, files).map_err(|e| {
        say!(
            "アーティファクト「{title}」を zip にできませんでした: {e}",
            title = artifact.title,
            e
        )
    })
}

pub fn read(id: &str, cx: &App) -> Result<Artifact, String> {
    crate::db::shared(cx)
        .read(cx)
        .store
        .artifact(id)
        .map_err(|e| say!("アーティファクトを読めませんでした: {e}", e))
}

pub fn write(artifact: &Artifact, files: &Files, path: &Path) -> Result<u64, String> {
    let bytes = if files.is_empty() {
        core::file_text(artifact).into_bytes()
    } else {
        bundle(artifact, files)?
    };
    write_bytes(&artifact.title, &bytes, path)
}

pub fn write_bytes(title: &str, bytes: &[u8], path: &Path) -> Result<u64, String> {
    let failed = |e: std::io::Error| {
        say!(
            "アーティファクト「{title}」を {path} に保存できませんでした: {e}",
            title,
            path = path.display(),
            e
        )
    };
    if let Some(dir) = path.parent().filter(|dir| !dir.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir).map_err(failed)?;
    }
    std::fs::write(path, bytes).map_err(failed)?;
    Ok(bytes.len() as u64)
}

pub fn saved_note(path: &Path) -> String {
    say!("{path} に保存しました。", path = path.display())
}

pub fn tell(result: Result<PathBuf, String>, window: &mut Window, cx: &mut App) {
    let main = window
        .root::<gpui_kit::base::Root>()
        .flatten()
        .and_then(|root| root.read(cx).view().clone().downcast::<MainView>().ok());
    let Some(main) = main else {
        let note = match result {
            Ok(path) => Notification::success(saved_note(&path)),
            Err(error) => Notification::error(error),
        };
        return window.push_notification(note, cx);
    };
    main.update(cx, |this, cx| {
        match result {
            Ok(path) => {
                this.error = None;
                this.show_notice(saved_note(&path).into());
            }
            Err(error) => this.error = Some(error.into()),
        }
        cx.notify();
    });
}

pub fn download(
    artifact: Artifact,
    window: &mut Window,
    cx: &mut App,
    done: impl FnOnce(Result<PathBuf, String>, &mut Window, &mut App) + 'static,
) {
    let (artifact, files) = match whole(&artifact, cx) {
        Ok(whole) => whole,
        Err(e) => return window.defer(cx, move |window, cx| done(Err(e), window, cx)),
    };
    let name = file_name(&artifact, &files);
    let url = core::url(&artifact.id);
    let title = artifact.title.clone();
    let write = move |path: &Path| write(&artifact, &files, path);
    deliver(title, url, name, write, window, cx, done)
}

pub fn deliver(
    title: String,
    url: String,
    name: String,
    write: impl Fn(&Path) -> Result<u64, String> + 'static,
    window: &mut Window,
    cx: &mut App,
    done: impl FnOnce(Result<PathBuf, String>, &mut Window, &mut App) + 'static,
) {
    let dir = match crate::downloads::download_dir(cx) {
        Ok(dir) => dir,
        Err(e) => {
            let failed = say!(
                "アーティファクト「{title}」を保存できませんでした: {e}",
                title = title,
                e
            );
            return window.defer(cx, move |window, cx| done(Err(failed), window, cx));
        }
    };
    let path = dir.join(&name);
    let ask = crate::downloads::shared(cx).read(cx).rules.ask;
    if !ask && !path.exists() {
        let result = save_to(url, &write, path, cx);
        return window.defer(cx, move |window, cx| done(result, window, cx));
    }
    let shown = if dir.is_dir() {
        dir
    } else {
        crate::downloads::root_dir(cx)
    };
    let chosen = cx.prompt_for_new_path(&shown, Some(&name));
    window
        .spawn(cx, async move |cx| {
            let chosen = match chosen.await {
                Ok(Ok(Some(path))) => Ok(path),
                Ok(Ok(None)) => return,
                Ok(Err(e)) => Err(say!(
                    "アーティファクト「{title}」の保存先を選べませんでした: {e}",
                    title = title,
                    e
                )),
                Err(_) => Err(say!(
                    "アーティファクト「{title}」の保存先を選ぶ画面が閉じられました",
                    title = title
                )),
            };
            let finished = cx.update(|window, cx| {
                let result = chosen.and_then(|path| save_to(url, &write, path, cx));
                done(result, window, cx)
            });
            if let Err(e) = finished {
                eprintln!("アーティファクトを保存したウィンドウが閉じられました: {e}");
            }
        })
        .detach();
}

fn save_to(
    url: String,
    write: &impl Fn(&Path) -> Result<u64, String>,
    path: PathBuf,
    cx: &mut App,
) -> Result<PathBuf, String> {
    let result = write(&path);
    let recorded = path.clone();
    let kept = result.clone();
    crate::downloads::shared(cx)
        .update(cx, |downloads, cx| downloads.saved(url, recorded, kept, cx));
    result.map(|_| path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use malakt_core::artifact::Kind;

    fn artifact(title: &str, kind: Kind, body: &str) -> Artifact {
        Artifact {
            id: "01q7xk2mvp".into(),
            task_id: None,
            title: title.into(),
            kind,
            body: body.into(),
            created_at: 0,
            updated_at: 0,
        }
    }

    #[test]
    fn files_are_named_after_the_title_with_the_kind() {
        assert_eq!(
            file_name(&artifact("かっ", Kind::Html, ""), &Vec::new()),
            "かっ.html"
        );
        assert_eq!(
            file_name(&artifact("生とい/段恐ろ", Kind::Markdown, ""), &Vec::new()),
            "生とい_段恐ろ.md"
        );
        assert_eq!(
            file_name(&artifact("かっ.html", Kind::Html, ""), &Vec::new()),
            "かっ.html"
        );
    }

    #[test]
    fn writing_makes_the_folder_and_the_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("q7xk2mvp").join("かっ.md");
        let made = artifact("かっ", Kind::Markdown, "# 生とい\n");
        assert_eq!(
            write(&made, &Vec::new(), &path),
            Ok("# 生とい\n".len() as u64)
        );
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "# 生とい\n");
        let page = artifact("かっ", Kind::Html, "<h1>かっ</h1>");
        let html = dir.path().join("かっ.html");
        write(&page, &Vec::new(), &html).unwrap();
        assert_eq!(
            std::fs::read_to_string(&html).unwrap(),
            core::file_text(&page)
        );
    }

    #[test]
    fn pages_with_files_save_as_one_zip() {
        use std::io::Read;
        let page = artifact("かっ", Kind::Html, "<script src=\"app.js\"></script>");
        let files: Files = vec![
            ("app.js".into(), b"let a = 1;".to_vec()),
            ("img/cat.png".into(), vec![0x89, b'P', b'N', b'G']),
        ];
        assert_eq!(file_name(&page, &files), "かっ.zip");
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("かっ.zip");
        let size = write(&page, &files, &path).unwrap();
        assert_eq!(size, std::fs::metadata(&path).unwrap().len());
        let mut zip = zip::ZipArchive::new(std::fs::File::open(&path).unwrap()).unwrap();
        let mut read = |name: &str| {
            let mut out = Vec::new();
            zip.by_name(name).unwrap().read_to_end(&mut out).unwrap();
            out
        };
        assert_eq!(read("index.html"), core::file_text(&page).into_bytes());
        assert_eq!(read("app.js"), b"let a = 1;");
        assert_eq!(read("img/cat.png"), vec![0x89, b'P', b'N', b'G']);
    }
}
