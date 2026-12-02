//! プロファイル。Chrome のプロファイルのように、プロファイルごとに別のデータベース（タスク・bot・
//! 設定・見た目のすべて）、キーチェーンの置き場、ブラウザのログイン、スタートアップの登録を持ち、
//! 別のプロセス（別のウィンドウ）で動く。プロファイルどうしで共有するのは、プロファイルの一覧だけ。
//!
//! - 最初のプロファイル（デフォルト）は名前がなく、今までどおりの場所（`…/malakt-mahoz/data.sqlite3`）を使う
//! - ほかのプロファイルは `…/malakt-mahoz/profiles/<ID>/` に、データベースとその隣のものを置く
//! - 一覧は `…/malakt-mahoz/profiles.json`。どのプロセスも、ロックしてから読み直して書く
//!   （ほかのプロセスが書いたものを、開いたときの古い一覧で上書きしない）
//! - プロセスは `--profile <ID>` で起動する。起動したら環境変数 [`ENV`] に入れ、アプリの中から開く
//!   シェルや MCP サーバーにも同じプロファイルを渡す
//! - 同じプロファイルがもう動いていれば、新しく起動せず、動いているほうのウィンドウを前に出す

use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde::{Deserialize, Serialize};

/// このプロセスのプロファイルの ID。空か、ないならデフォルト。
pub const ENV: &str = "MALAKT_MAHOZ_PROFILE";
/// データの置き場（すべてのプロファイルの親）を変える環境変数。
pub const ENV_DATA: &str = "MALAKT_MAHOZ_DATA";
/// プロファイルを選んで起動する引数。
pub const ARG: &str = "--profile";
/// 名前のないプロファイル（デフォルト）の呼び名。
pub const DEFAULT_LABEL: &str = "デフォルト";

const DATA_DIR: &str = "malakt-mahoz";
const LIST: &str = "profiles.json";
const DIR: &str = "profiles";
/// 動いているプロファイルに、ウィンドウを前に出してほしいと伝えるファイル。
const FRONT: &str = "front";

/// 1 つのプロファイル。
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Profile {
    /// 空ならデフォルト。
    #[serde(default)]
    pub id: String,
    /// 空なら名前なし（デフォルトだけ）。
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    /// 同梱の線画アイコンの名前。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    /// ワークスペースと同じ色の名前（`red` など）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
}

impl Profile {
    pub fn is_default(&self) -> bool {
        self.id.is_empty()
    }

    /// 画面に出す名前。
    pub fn label(&self) -> &str {
        if self.name.trim().is_empty() {
            DEFAULT_LABEL
        } else {
            &self.name
        }
    }

    /// アプリのアイコンに印（バッジ）を付けるか。
    pub fn badged(&self) -> bool {
        self.icon.is_some() || self.color.is_some()
    }
}

/// 一覧に書く形。
#[derive(Debug, Default, Serialize, Deserialize)]
struct File {
    #[serde(default)]
    profiles: Vec<Profile>,
}

/// プロファイルの ID として使える文字列か（フォルダーの名前にするので、英小文字と数字だけ）。
pub fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
}

/// このプロセスのプロファイルの ID。デフォルトなら空。
pub fn current_id() -> String {
    std::env::var(ENV)
        .ok()
        .filter(|id| valid_id(id))
        .unwrap_or_default()
}

/// 外のクライアント（MCP の設定など）に渡す、今のプロファイルを選ぶ環境変数。
/// デフォルトのプロファイルで、置き場も標準なら空。
pub fn export_env() -> Vec<(String, String)> {
    let mut env = Vec::new();
    if std::env::var_os(ENV_DATA).is_some_and(|d| !d.is_empty()) {
        env.push((
            ENV_DATA.to_owned(),
            base_dir().to_string_lossy().into_owned(),
        ));
    }
    let id = current_id();
    if !id.is_empty() {
        env.push((ENV.to_owned(), id));
    }
    env
}

/// 引数から [`ARG`] とその値を取り除いて返す。値が正しくなければエラー。
pub fn take_arg(args: &mut Vec<String>) -> Result<Option<String>, String> {
    let Some(at) = args.iter().position(|a| a == ARG) else {
        return Ok(None);
    };
    if at + 1 >= args.len() {
        return Err(format!("{ARG} のあとにプロファイルの ID がありません"));
    }
    let id = args.remove(at + 1);
    args.remove(at);
    if !id.is_empty() && !valid_id(&id) {
        return Err(format!("プロファイルの ID「{id}」が正しくありません"));
    }
    Ok(Some(id))
}

/// データの置き場（すべてのプロファイルの親）。
/// [`ENV_DATA`]、データベースの場所の環境変数（`MALAKT_MAHOZ_DB`）の親、OS のこの PC だけのデータの
/// 置き場の順に見る。
pub fn base_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os(ENV_DATA).filter(|d| !d.is_empty()) {
        return PathBuf::from(dir);
    }
    if let Some(db) = std::env::var_os("MALAKT_MAHOZ_DB").filter(|d| !d.is_empty()) {
        if let Some(parent) = Path::new(&db).parent() {
            return parent.to_owned();
        }
    }
    dirs::data_local_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join(DATA_DIR)
}

/// プロファイルのデータ（データベースと、その隣のもの）を置くフォルダー。
pub fn dir_in(base: &Path, id: &str) -> PathBuf {
    if id.is_empty() {
        base.to_owned()
    } else {
        base.join(DIR).join(id)
    }
}

/// プロファイルのデータベース。
pub fn database_in(base: &Path, id: &str) -> PathBuf {
    dir_in(base, id).join(crate::DATA_FILE)
}

/// OS がウィンドウや通知をこのプロファイルのものと見分ける名前。デフォルトは今までどおり。
pub fn app_id_of(id: &str) -> String {
    if id.is_empty() {
        crate::APP_ID.to_owned()
    } else {
        format!("{}.{id}", crate::APP_ID)
    }
}

/// OS のキーチェーンで使う名前。デフォルトは今までどおり。
pub fn key_service_of(id: &str) -> String {
    if id.is_empty() {
        "malakt-mahoz".to_owned()
    } else {
        format!("malakt-mahoz.{id}")
    }
}

/// 一時ファイルを置くフォルダーの名前に付ける印。デフォルトは今までどおり（空）。
pub fn suffix_of(id: &str) -> String {
    if id.is_empty() {
        String::new()
    } else {
        format!("-{id}")
    }
}

/// macOS のブラウザ（WKWebView）のデータの置き場の ID。プロファイルごとに決まった 16 バイト。
pub fn data_store_of(id: &str) -> [u8; 16] {
    let mut out = [0u8; 16];
    for (i, b) in format!("malakt-mahoz-profile-{id}").bytes().enumerate() {
        let slot = &mut out[i % 16];
        *slot = slot.wrapping_mul(31).wrapping_add(b);
    }
    // UUID の版（4）と種類の印を付ける
    out[6] = (out[6] & 0x0f) | 0x40;
    out[8] = (out[8] & 0x3f) | 0x80;
    out
}

fn list_path(base: &Path) -> PathBuf {
    base.join(LIST)
}

fn parse(text: &str) -> Result<Vec<Profile>, String> {
    let file: File = serde_json::from_str(text)
        .map_err(|e| format!("プロファイルの一覧（{LIST}）が読めません: {e}"))?;
    Ok(file.profiles)
}

/// デフォルトをいちばん上に 1 つだけ置き、正しくない ID と重なりを除く。
fn tidy(mut profiles: Vec<Profile>) -> Vec<Profile> {
    let default = profiles
        .iter()
        .find(|p| p.is_default())
        .cloned()
        .unwrap_or_default();
    let mut seen = std::collections::HashSet::new();
    profiles.retain(|p| valid_id(&p.id) && seen.insert(p.id.clone()));
    profiles.insert(0, default);
    profiles
}

/// プロファイルの一覧。いつもデフォルトが先頭にある。一覧のファイルがなければデフォルトだけ。
pub fn read(base: &Path) -> Result<Vec<Profile>, String> {
    match std::fs::read_to_string(list_path(base)) {
        Ok(text) => parse(&text).map(tidy),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(tidy(Vec::new())),
        Err(e) => Err(format!(
            "プロファイルの一覧（{}）を読めませんでした: {e}",
            list_path(base).display()
        )),
    }
}

/// 一覧をロックして読み直し、`change` で変えて書く。ほかのプロセスが同時に書いても、どちらの変更も残る。
/// `change` がエラーを返したら書かない。
fn update<R>(
    base: &Path,
    change: impl FnOnce(&mut Vec<Profile>) -> Result<R, String>,
) -> Result<R, String> {
    std::fs::create_dir_all(base)
        .map_err(|e| format!("{} を作れませんでした: {e}", base.display()))?;
    let lock_path = base.join(format!("{LIST}.lock"));
    let lock = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(&lock_path)
        .map_err(|e| format!("{} を開けませんでした: {e}", lock_path.display()))?;
    lock.lock()
        .map_err(|e| format!("プロファイルの一覧をロックできませんでした: {e}"))?;
    let mut profiles = read(base)?;
    let result = change(&mut profiles)?;
    let text = serde_json::to_string_pretty(&File {
        profiles: tidy(profiles),
    })
    .map_err(|e| format!("プロファイルの一覧を書けませんでした: {e}"))?
        + "\n";
    let path = list_path(base);
    let temporary = base.join(format!("{LIST}.tmp"));
    std::fs::write(&temporary, text)
        .and_then(|()| std::fs::rename(&temporary, &path))
        .map_err(|e| {
            // 書きかけは残さない。消せなくても、次に書くときに上書きする
            let _ = std::fs::remove_file(&temporary);
            format!(
                "プロファイルの一覧（{}）を保存できませんでした: {e}",
                path.display()
            )
        })?;
    Ok(result)
}

/// 色を選んでいない新しいプロファイルに付ける色。並んだプロファイルが見分けられるように順に回す。
const COLORS: [&str; 8] = [
    "blue", "green", "orange", "purple", "teal", "pink", "red", "yellow",
];
/// 新しいプロファイルのアイコン。
pub const DEFAULT_ICON: &str = "user";

/// 名前を付けて、新しいプロファイルを足す。データのフォルダーは、起動したときに作られる。
pub fn add(base: &Path, name: &str) -> Result<Profile, String> {
    let name = name.trim();
    if name.is_empty() {
        return Err("プロファイルの名前がありません".into());
    }
    update(base, |profiles| {
        let id = loop {
            let id = malakt_core::new_id().to_ascii_lowercase();
            // フォルダーが残っている ID（消しきれなかったもの）は使わない
            if !profiles.iter().any(|p| p.id == id) && !dir_in(base, &id).exists() {
                break id;
            }
        };
        let profile = Profile {
            id,
            name: name.to_owned(),
            icon: Some(DEFAULT_ICON.to_owned()),
            color: Some(COLORS[(profiles.len() - 1) % COLORS.len()].to_owned()),
        };
        profiles.push(profile.clone());
        Ok(profile)
    })
}

fn find<'a>(profiles: &'a mut [Profile], id: &str) -> Result<&'a mut Profile, String> {
    profiles
        .iter_mut()
        .find(|p| p.id == id)
        .ok_or_else(|| "プロファイルが見つかりません（ほかのウィンドウで削除されました）".into())
}

/// 名前を変える。デフォルトは空にもできる（名前なしに戻る）。
pub fn rename(base: &Path, id: &str, name: &str) -> Result<(), String> {
    let name = name.trim();
    if name.is_empty() && !id.is_empty() {
        return Err("プロファイルの名前がありません".into());
    }
    update(base, |profiles| {
        find(profiles, id)?.name = name.to_owned();
        Ok(())
    })
}

/// アイコンと色を変える。
pub fn set_look(
    base: &Path,
    id: &str,
    icon: Option<&str>,
    color: Option<&str>,
) -> Result<(), String> {
    update(base, |profiles| {
        let profile = find(profiles, id)?;
        profile.icon = icon.map(str::to_owned);
        profile.color = color.map(str::to_owned);
        Ok(())
    })
}

/// このプロファイルのアプリが動いているか。ロックを確かめられないときは、動いていないものとして扱う
/// （起動できなくなるより、二重に開くほうがよい）。
pub fn running(base: &Path, id: &str) -> bool {
    held(&database_in(base, id))
}

/// データベース `db` を使うアプリが動いているか（[`running`] と同じ確かめ方）。
pub fn held(db: &Path) -> bool {
    let Ok(file) = std::fs::File::open(crate::mcp::running_file(db)) else {
        return false;
    };
    matches!(
        file.try_lock_shared(),
        Err(std::fs::TryLockError::WouldBlock)
    )
}

/// プロファイルを一覧から外し、データ（データベース、添付、ブラウザのログインなど）を消す。
/// デフォルトと、動いているプロファイルは消せない。
pub fn remove(base: &Path, id: &str) -> Result<(), String> {
    if id.is_empty() {
        return Err("デフォルトのプロファイルは削除できません".into());
    }
    if !valid_id(id) {
        return Err(format!("プロファイルの ID「{id}」が正しくありません"));
    }
    update(base, |profiles| {
        let label = find(profiles, id)?.label().to_owned();
        if running(base, id) {
            return Err(format!(
                "「{label}」は開いているので削除できません。そのウィンドウを閉じてから、もう一度削除してください。"
            ));
        }
        let dir = dir_in(base, id);
        match std::fs::remove_dir_all(&dir) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => {
                return Err(format!(
                    "「{label}」のデータ（{}）を削除できませんでした: {e}",
                    dir.display()
                ))
            }
        }
        profiles.retain(|p| p.id != id);
        Ok(())
    })
}

fn front_file(base: &Path, id: &str) -> PathBuf {
    dir_in(base, id).join(FRONT)
}

/// 動いているプロファイルに、ウィンドウを前に出してほしいと伝える。
pub fn ask_front(base: &Path, id: &str) -> Result<(), String> {
    allow_foreground();
    let path = front_file(base, id);
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    std::fs::write(&path, now.to_string()).map_err(|e| {
        format!(
            "開いているウィンドウを前に出せませんでした（{}）: {e}",
            path.display()
        )
    })
}

/// [`ask_front`] で書かれた時刻。見張る側は、変わったら前に出る。
pub fn front_mark(base: &Path, id: &str) -> Option<std::time::SystemTime> {
    std::fs::metadata(front_file(base, id))
        .and_then(|m| m.modified())
        .ok()
}

/// 一覧のファイルが変わった時刻。ほかのプロセスが変えたら、名前やアイコンを読み直す。
pub fn list_mark(base: &Path) -> Option<std::time::SystemTime> {
    std::fs::metadata(list_path(base))
        .and_then(|m| m.modified())
        .ok()
}

/// Windows では、前にいるプロセスだけがほかのプロセスのウィンドウを前に出させられる。
/// 起動する・伝える側（前にいる）から、許しておく。
fn allow_foreground() {
    #[cfg(windows)]
    // SAFETY: 引数のない許可を出すだけで、失敗しても前に出ないだけ
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{AllowSetForegroundWindow, ASFW_ANY};
        // 失敗しても、ウィンドウが前に出ないだけ（タスクバーで光る）
        let _ = AllowSetForegroundWindow(ASFW_ANY);
    }
}

/// プロファイルを開く。動いていればそのウィンドウを前に出し、動いていなければ別のプロセスで起動する。
/// 今のプロセスや、ほかのプロファイルの bot と実行は止めない。
pub fn launch(base: &Path, id: &str) -> Result<(), String> {
    if running(base, id) {
        return ask_front(base, id);
    }
    let exe = std::env::current_exe().map_err(|e| {
        format!("アプリの場所がわからないので、プロファイルを開けませんでした: {e}")
    })?;
    let mut command = std::process::Command::new(&exe);
    command.args(launch_args(id));
    command
        .env(ENV_DATA, base)
        .env_remove(ENV)
        .env_remove(crate::mcp::ENV_DB)
        .env_remove(crate::mcp::ENV_KEY)
        .env_remove(crate::mcp::ENV_BOT)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        // このプロセスのターミナルの Ctrl+C や終了で、一緒に止まらないようにする
        command.process_group(0);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // CREATE_NEW_PROCESS_GROUP: このプロセスの Ctrl+C で一緒に止まらないようにする
        command.creation_flags(0x0000_0200);
    }
    allow_foreground();
    let mut child = command
        .spawn()
        .map_err(|e| format!("プロファイルを開けませんでした（{}）: {e}", exe.display()))?;
    // 終わったプロセスを片付ける（待たないと、Unix では終わったあとも残る）
    std::thread::spawn(move || {
        // 終わり方は、開いたプロファイルの側の問題なので、ここでは見ない
        let _ = child.wait();
    });
    Ok(())
}

/// プロファイルを起動する引数。
pub fn launch_args(id: &str) -> Vec<String> {
    if id.is_empty() {
        Vec::new()
    } else {
        vec![ARG.to_owned(), id.to_owned()]
    }
}

/// プロファイルを開く関数。テストでは差し替える。
pub type Launch = Arc<dyn Fn(&Path, &str) -> Result<(), String> + Send + Sync>;

/// 画面から使うプロファイルの情報。
#[derive(Clone)]
pub struct Profiles {
    /// データの置き場（すべてのプロファイルの親）。
    pub base: PathBuf,
    /// このプロセスのプロファイル。
    pub current: String,
    pub launch: Launch,
    /// このプロセスのプロファイル（名前と見た目）。一覧が変わったら読み直す。
    pub profile: Profile,
    /// 最後に見た一覧の時刻と、前に出す印の時刻。
    pub seen: (Option<std::time::SystemTime>, Option<std::time::SystemTime>),
}

impl gpui_kit::Global for Profiles {}

impl Profiles {
    /// このプロセスのプロファイル。
    pub fn system() -> Self {
        let base = base_dir();
        let current = current_id();
        Self::at(base, current, Arc::new(launch))
    }

    /// `base` の、プロファイル `current` として使う。
    pub fn at(base: PathBuf, current: String, launch: Launch) -> Self {
        let seen = (list_mark(&base), front_mark(&base, &current));
        let mut profiles = Self {
            base,
            current,
            launch,
            profile: Profile::default(),
            seen,
        };
        profiles.profile = profiles.current_profile();
        profiles
    }

    /// 一覧。読めなければ、デフォルトと今のプロファイルだけ（理由は 2 つ目）。
    pub fn list(&self) -> (Vec<Profile>, Option<String>) {
        match read(&self.base) {
            Ok(list) => (list, None),
            Err(error) => {
                let mut list = tidy(Vec::new());
                if !self.current.is_empty() {
                    list.push(Profile {
                        id: self.current.clone(),
                        ..Profile::default()
                    });
                }
                (list, Some(error))
            }
        }
    }

    /// 今のプロファイル。一覧が読めない・見つからなければ、名前のないもの。
    pub fn current_profile(&self) -> Profile {
        self.list()
            .0
            .into_iter()
            .find(|p| p.id == self.current)
            .unwrap_or_else(|| Profile {
                id: self.current.clone(),
                ..Profile::default()
            })
    }
}

pub fn init(cx: &mut gpui_kit::App) {
    if !cx.has_global::<Profiles>() {
        cx.set_global(Profiles::system());
    }
}

/// 画面のプロファイルの情報。
pub fn global(cx: &gpui_kit::App) -> &Profiles {
    cx.global::<Profiles>()
}

// ---- アイコン ----

/// アプリのアイコンに、プロファイルの色とアイコンの印（右下の丸）を重ねた画像。
/// 印がないプロファイル（何も選んでいないデフォルト）は `None`（アプリのアイコンのまま）。
pub fn icon_image(profile: &Profile, size: u32) -> Option<image::RgbaImage> {
    if !profile.badged() {
        return None;
    }
    use resvg::{tiny_skia, usvg};
    let base = image::load_from_memory_with_format(
        include_bytes!("../assets/icon/icon.png"),
        image::ImageFormat::Png,
    )
    .ok()?
    .resize_exact(size, size, image::imageops::FilterType::Lanczos3)
    .into_rgba8();
    let mut pixmap = tiny_skia::Pixmap::new(size, size)?;
    // 画像（RGBA）を、色を透明度で掛けた形にして写す
    for (dst, src) in pixmap.pixels_mut().iter_mut().zip(base.pixels()) {
        let [r, g, b, a] = src.0;
        let color = tiny_skia::ColorU8::from_rgba(r, g, b, a);
        *dst = color.premultiply();
    }
    let s = size as f32;
    let radius = s * 0.3;
    let (cx, cy) = (s - radius - s * 0.02, s - radius - s * 0.02);
    let (r, g, b) = color_rgb(profile.color.as_deref());
    let mut paint = tiny_skia::Paint {
        anti_alias: true,
        ..Default::default()
    };
    // 縁取り（どの背景でも丸が見えるように）
    paint.set_color_rgba8(255, 255, 255, 255);
    let ring = tiny_skia::PathBuilder::from_circle(cx, cy, radius + s * 0.025)?;
    pixmap.fill_path(
        &ring,
        &paint,
        tiny_skia::FillRule::Winding,
        tiny_skia::Transform::identity(),
        None,
    );
    paint.set_color_rgba8(r, g, b, 255);
    let circle = tiny_skia::PathBuilder::from_circle(cx, cy, radius)?;
    pixmap.fill_path(
        &circle,
        &paint,
        tiny_skia::FillRule::Winding,
        tiny_skia::Transform::identity(),
        None,
    );
    let icon = profile.icon.as_deref().unwrap_or(DEFAULT_ICON);
    if let Some(svg) = crate::state::icon_svg(icon) {
        let svg = String::from_utf8_lossy(svg)
            .replace("currentColor", "#ffffff")
            .replace("stroke-width=\"2\"", "stroke-width=\"2.5\"");
        if let Ok(tree) = usvg::Tree::from_data(svg.as_bytes(), &usvg::Options::default()) {
            let glyph = radius * 1.2;
            let scale = glyph / tree.size().width().max(tree.size().height());
            resvg::render(
                &tree,
                tiny_skia::Transform::from_scale(scale, scale)
                    .post_translate(cx - glyph / 2., cy - glyph / 2.),
                &mut pixmap.as_mut(),
            );
        }
    }
    let mut out = image::RgbaImage::new(size, size);
    for (dst, src) in out.pixels_mut().zip(pixmap.pixels()) {
        let c = src.demultiply();
        dst.0 = [c.red(), c.green(), c.blue(), c.alpha()];
    }
    Some(out)
}

/// 色の名前の RGB。選んでいなければ灰色。
pub fn color_rgb(color: Option<&str>) -> (u8, u8, u8) {
    let hex: u32 = match color {
        Some("red") => 0xe5484d,
        Some("orange") => 0xf76b15,
        Some("yellow") => 0xd99a00,
        Some("green") => 0x30a46c,
        Some("teal") => 0x12a594,
        Some("blue") => 0x3e63dd,
        Some("purple") => 0x8e4ec6,
        Some("pink") => 0xd6409f,
        _ => 0x6b7280,
    };
    ((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_profile_keeps_the_old_places() {
        let base = Path::new("/data/malakt-mahoz");
        assert_eq!(database_in(base, ""), base.join("data.sqlite3"));
        assert_eq!(
            database_in(base, "abc"),
            base.join("profiles").join("abc").join("data.sqlite3")
        );
        assert_eq!(app_id_of(""), crate::APP_ID);
        assert_ne!(app_id_of("abc"), crate::APP_ID);
        assert_eq!(key_service_of(""), "malakt-mahoz");
        assert_ne!(key_service_of("abc"), key_service_of("abd"));
        assert_eq!(suffix_of(""), "");
        assert_ne!(data_store_of("a"), data_store_of("b"));
        assert_eq!(data_store_of("a"), data_store_of("a"));
    }

    #[test]
    fn ids_that_could_leave_the_folder_are_refused() {
        for bad in ["", "../x", "a/b", "A", "a b", "a\\b", "."] {
            assert!(!valid_id(bad), "{bad}");
        }
        assert!(valid_id("01jabc"));
        let mut args = vec!["--profile".to_owned(), "../x".to_owned()];
        assert!(take_arg(&mut args).is_err());
        let mut args = vec!["--profile".to_owned()];
        assert!(take_arg(&mut args).is_err());
    }

    #[test]
    fn the_profile_argument_is_taken_out() {
        let mut args: Vec<String> = ["--profile", "abc", "mcp"].map(String::from).into();
        assert_eq!(take_arg(&mut args), Ok(Some("abc".to_owned())));
        assert_eq!(args, ["mcp"]);
        let mut args: Vec<String> = ["tasks"].map(String::from).into();
        assert_eq!(take_arg(&mut args), Ok(None));
        assert_eq!(args, ["tasks"]);
        assert_eq!(launch_args(""), Vec::<String>::new());
        assert_eq!(launch_args("abc"), ["--profile", "abc"]);
    }

    #[test]
    fn profiles_round_trip_and_the_default_stays_first() {
        let root = tempfile::tempdir().unwrap();
        let base = root.path();
        // 一覧がなければデフォルトだけ
        let list = read(base).unwrap();
        assert_eq!(list.len(), 1);
        assert!(list[0].is_default());
        assert_eq!(list[0].label(), DEFAULT_LABEL);

        let work = add(base, "  仕事 ").unwrap();
        let home = add(base, "家").unwrap();
        assert_eq!(work.name, "仕事");
        assert!(valid_id(&work.id));
        assert_ne!(work.id, home.id);
        // 色は順に変わる
        assert_ne!(work.color, home.color);
        assert!(add(base, "  ").is_err());

        set_look(base, &work.id, Some("star"), Some("red")).unwrap();
        rename(base, &home.id, "互の").unwrap();
        assert!(rename(base, &home.id, " ").is_err());
        // デフォルトにも名前と見た目を付けられる
        set_look(base, "", Some("house"), None).unwrap();
        rename(base, "", " メイン ").unwrap();

        let list = read(base).unwrap();
        let ids: Vec<&str> = list.iter().map(|p| p.id.as_str()).collect();
        assert_eq!(ids, ["", work.id.as_str(), home.id.as_str()]);
        assert_eq!(list[1].icon.as_deref(), Some("star"));
        assert_eq!(list[1].color.as_deref(), Some("red"));
        assert_eq!(list[2].label(), "互の");
        assert_eq!(list[0].icon.as_deref(), Some("house"));
        assert_eq!(list[0].label(), "メイン");
        // 読むだけでは何も変わらない
        let before = std::fs::read(base.join(LIST)).unwrap();
        let _ = read(base).unwrap();
        assert_eq!(std::fs::read(base.join(LIST)).unwrap(), before);
        // ほかのプロファイルを変えても、デフォルトの名前は残る
        rename(base, &work.id, "恒久").unwrap();
        assert_eq!(read(base).unwrap()[0].label(), "メイン");
        // 空にすると、名前なしに戻る
        rename(base, "", " ").unwrap();
        assert_eq!(read(base).unwrap()[0].label(), DEFAULT_LABEL);
    }

    #[test]
    fn a_change_from_another_process_is_not_overwritten() {
        let root = tempfile::tempdir().unwrap();
        let base = root.path();
        let a = add(base, "A").unwrap();
        // 画面が開いたときに読んだ一覧（古い）
        let stale = read(base).unwrap();
        // ほかのプロセスが足して、名前を変える
        let b = add(base, "B").unwrap();
        rename(base, &a.id, "A2").unwrap();
        // 古い一覧を持っている側が、アイコンを変える
        assert_eq!(stale.len(), 2);
        set_look(base, &a.id, Some("star"), None).unwrap();
        let list = read(base).unwrap();
        assert_eq!(list.len(), 3);
        assert_eq!(list[1].name, "A2");
        assert_eq!(list[1].icon.as_deref(), Some("star"));
        assert_eq!(list[2].id, b.id);
    }

    #[test]
    fn a_broken_list_is_reported_and_left_as_it_is() {
        let root = tempfile::tempdir().unwrap();
        let base = root.path();
        std::fs::write(base.join(LIST), "{ not json").unwrap();
        assert!(read(base).unwrap_err().contains(LIST));
        assert!(add(base, "A").is_err());
        assert_eq!(
            std::fs::read_to_string(base.join(LIST)).unwrap(),
            "{ not json"
        );
    }

    #[test]
    fn removing_deletes_only_that_profile() {
        let root = tempfile::tempdir().unwrap();
        let base = root.path();
        let a = add(base, "A").unwrap();
        let b = add(base, "B").unwrap();
        for id in ["", a.id.as_str(), b.id.as_str()] {
            std::fs::create_dir_all(dir_in(base, id)).unwrap();
            std::fs::write(database_in(base, id), id).unwrap();
        }
        assert!(remove(base, "").is_err());
        remove(base, &a.id).unwrap();
        assert!(!dir_in(base, &a.id).exists());
        // ほかのプロファイルのデータは残る
        assert_eq!(std::fs::read_to_string(database_in(base, "")).unwrap(), "");
        assert_eq!(
            std::fs::read_to_string(database_in(base, &b.id)).unwrap(),
            b.id
        );
        let ids: Vec<String> = read(base).unwrap().into_iter().map(|p| p.id).collect();
        assert_eq!(ids, ["".to_owned(), b.id.clone()]);
        // もうないものは、見つからないと出る
        assert!(remove(base, &a.id).is_err());
    }

    #[test]
    fn a_running_profile_is_not_removed() {
        let root = tempfile::tempdir().unwrap();
        let base = root.path();
        let a = add(base, "A").unwrap();
        std::fs::create_dir_all(dir_in(base, &a.id)).unwrap();
        assert!(!running(base, &a.id));
        let held = crate::mcp::mark_running(&database_in(base, &a.id)).unwrap();
        assert!(running(base, &a.id));
        // ほかのプロファイルは動いていない
        assert!(!running(base, ""));
        let error = remove(base, &a.id).unwrap_err();
        assert!(error.contains("「A」"), "{error}");
        assert!(dir_in(base, &a.id).exists());
        drop(held);
        assert!(!running(base, &a.id));
        remove(base, &a.id).unwrap();
    }

    #[test]
    fn asking_to_come_to_the_front_moves_the_mark() {
        let root = tempfile::tempdir().unwrap();
        let base = root.path();
        assert_eq!(front_mark(base, ""), None);
        ask_front(base, "").unwrap();
        assert!(front_mark(base, "").is_some());
        // ほかのプロファイルの印は動かない
        std::fs::create_dir_all(dir_in(base, "abc")).unwrap();
        assert_eq!(front_mark(base, "abc"), None);
    }

    #[test]
    fn the_badge_is_drawn_only_when_chosen() {
        assert!(icon_image(&Profile::default(), 64).is_none());
        let profile = Profile {
            id: "abc".into(),
            name: "A".into(),
            icon: Some("star".into()),
            color: Some("red".into()),
        };
        let image = icon_image(&profile, 64).unwrap();
        assert_eq!(image.dimensions(), (64, 64));
        // 右下の丸の縁は、選んだ色（赤）
        let edge = image.get_pixel(64 - 6, 64 - 20).0;
        assert_eq!(&edge[..3], &[0xe5, 0x48, 0x4d], "{edge:?}");
    }
}
