use malakt_words::{mark, say};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use windows::core::{Ref, HSTRING};
use windows::Foundation::{TypedEventHandler, Uri};
use windows::Management::Deployment::{PackageManager, RegisterPackageOptions};
use windows::Win32::Foundation::APPMODEL_ERROR_NO_PACKAGE;
use windows::Win32::Storage::Packaging::Appx::GetCurrentPackageFullName;
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CLSCTX_LOCAL_SERVER, COINIT_MULTITHREADED,
};
use windows::Win32::UI::Shell::{
    ApplicationActivationManager, IApplicationActivationManager, AO_NONE,
};
use windows::UI::Notifications::Management::{
    UserNotificationListener, UserNotificationListenerAccessStatus as Access,
};
use windows::UI::Notifications::{
    KnownNotificationBindings, NotificationKinds, UserNotification,
    UserNotificationChangedEventArgs, UserNotificationChangedKind,
};

use crate::helper::{self, WAIT};
use crate::msix::{self, APPLICATION, PUBLISHER};
use crate::{own as is_own, plain, Failure, Heard, Listener, Sink};

const POLL: Duration = Duration::from_secs(5);

fn os(error: windows::core::Error) -> Failure {
    Failure::Os(error.message())
}

pub fn has_identity() -> bool {
    let mut length = 0u32;
    let result = unsafe { GetCurrentPackageFullName(&mut length, None) };
    result != APPMODEL_ERROR_NO_PACKAGE
}

fn plain_path(path: &Path) -> String {
    let text = path.display().to_string();
    match text.strip_prefix(r"\\?\UNC\") {
        Some(rest) => format!(r"\\{rest}"),
        None => text.strip_prefix(r"\\?\").unwrap_or(&text).to_owned(),
    }
}

fn file_uri(path: &Path) -> Result<Uri, Failure> {
    let text = plain_path(path).replace('\\', "/");
    Uri::CreateUri(&HSTRING::from(format!("file:///{text}"))).map_err(os)
}

fn program() -> Result<(PathBuf, PathBuf), Failure> {
    let exe = std::env::current_exe()
        .and_then(|e| e.canonicalize())
        .map_err(|e| Failure::Os(say!("プログラムの場所を読めません: {e}", e)))?;
    let dir = exe
        .parent()
        .ok_or_else(|| {
            Failure::Os(say!(
                "プログラムのフォルダを読めません: {path}",
                path = exe.display()
            ))
        })?
        .to_path_buf();
    Ok((exe, dir))
}

fn installed(dir: &Path) -> Result<Option<String>, Failure> {
    let name = msix::package_name(&plain_path(dir));
    let found = PackageManager::new()
        .map_err(os)?
        .FindPackagesByUserSecurityIdNamePublisher(
            &HSTRING::new(),
            &HSTRING::from(name),
            &HSTRING::from(PUBLISHER),
        )
        .map_err(os)?;
    match found.into_iter().next() {
        Some(package) => {
            let family = package.Id().and_then(|id| id.FamilyName()).map_err(os)?;
            Ok(Some(format!("{family}!{APPLICATION}")))
        }
        None => Ok(None),
    }
}

fn activate(aumid: &str, args: &[String]) -> Result<(), Failure> {
    unsafe {
        let joined = CoInitializeEx(None, COINIT_MULTITHREADED);
        if joined.is_err() && joined != windows::Win32::Foundation::RPC_E_CHANGED_MODE {
            return Err(Failure::Os(windows::core::Error::from(joined).message()));
        }
        let manager: IApplicationActivationManager =
            CoCreateInstance(&ApplicationActivationManager, None, CLSCTX_LOCAL_SERVER)
                .map_err(os)?;
        manager
            .ActivateApplication(
                &HSTRING::from(aumid),
                &HSTRING::from(args.join(" ")),
                AO_NONE,
            )
            .map_err(os)?;
    }
    Ok(())
}

fn packaged() -> Result<String, Failure> {
    let (_, dir) = program()?;
    installed(&dir)?.ok_or(Failure::NeedsPackage)
}

const NO_DEVELOPER_MODE: windows::core::HRESULT = windows::core::HRESULT(0x80073CFF_u32 as i32);

pub fn register(exe: &Path, folder: &Path, logo: &[u8]) -> Result<(), Failure> {
    let name = exe.file_name().and_then(|n| n.to_str()).ok_or_else(|| {
        Failure::Os(say!(
            "プログラムの名前を読めません: {path}",
            path = exe.display()
        ))
    })?;
    let dir = exe.parent().ok_or_else(|| {
        Failure::Os(say!(
            "プログラムのフォルダを読めません: {path}",
            path = exe.display()
        ))
    })?;
    if installed(dir)?.is_some() {
        return Ok(());
    }
    let package = msix::package_name(&plain_path(dir));
    let layout = folder.join(&package);
    std::fs::create_dir_all(&layout).map_err(|e| {
        Failure::Os(say!(
            "{path} を作れませんでした: {e}",
            path = layout.display(),
            e
        ))
    })?;
    let manifest = layout.join(msix::MANIFEST);
    for (path, bytes) in [
        (
            manifest.clone(),
            msix::manifest(&package, name, "Malakt Mahoz").into_bytes(),
        ),
        (layout.join(msix::LOGO), logo.to_vec()),
    ] {
        std::fs::write(&path, bytes).map_err(|e| {
            Failure::Os(say!(
                "{path} に書けませんでした: {e}",
                path = path.display(),
                e
            ))
        })?;
    }
    let options = RegisterPackageOptions::new().map_err(os)?;
    options
        .SetExternalLocationUri(&file_uri(dir)?)
        .map_err(os)?;
    options.SetDeveloperMode(true).map_err(os)?;
    let done = PackageManager::new()
        .map_err(os)?
        .RegisterPackageByUriAsync(&file_uri(&manifest)?, &options)
        .map_err(os)?
        .join();
    let code = match &done {
        Ok(result) => result.ExtendedErrorCode().map_err(os)?,
        Err(error) => error.code(),
    };
    if code == NO_DEVELOPER_MODE {
        return Err(Failure::NeedsDeveloperMode);
    }
    let result = done.map_err(os)?;
    if code.is_err() {
        let text = result.ErrorText().map_err(os)?.to_string();
        return Err(Failure::Os(if text.is_empty() {
            windows::core::Error::from(code).message()
        } else {
            text
        }));
    }
    Ok(())
}

fn not_packaged() -> Failure {
    Failure::Os(
        mark!("通知を読むプロセスが Windows のパッケージとして起動しませんでした").to_owned(),
    )
}

pub fn access_here() -> Result<(), Failure> {
    if !has_identity() {
        return Err(not_packaged());
    }
    match UserNotificationListener::Current()
        .and_then(|l| l.RequestAccessAsync())
        .and_then(|operation| operation.join())
    {
        Ok(Access::Allowed) => Ok(()),
        Ok(Access::Denied) => Err(Failure::Denied),
        Ok(_) => Err(Failure::NeedsAccess),
        Err(error) => Err(os(error)),
    }
}

pub fn request_access(done: Box<dyn FnOnce(Result<(), Failure>) + Send>) {
    let spawned = std::thread::Builder::new()
        .name("malakt-catch-access".into())
        .spawn(move || {
            done(if has_identity() {
                access_here()
            } else {
                packaged()
                    .and_then(|aumid| helper::access_through(|args| activate(&aumid, args), WAIT))
            })
        });
    if let Err(error) = spawned {
        eprintln!("通知へのアクセスの答えを待てませんでした: {error}");
    }
}

fn heard(n: &UserNotification) -> Option<Heard> {
    let app = n
        .AppInfo()
        .and_then(|a| a.DisplayInfo())
        .and_then(|d| d.DisplayName())
        .map(|s| s.to_string())
        .unwrap_or_default();
    let binding = n
        .Notification()
        .and_then(|n| n.Visual())
        .and_then(|v| v.GetBinding(&KnownNotificationBindings::ToastGeneric()?))
        .ok()?;
    let texts: Vec<String> = binding
        .GetTextElements()
        .ok()?
        .into_iter()
        .filter_map(|t| t.Text().ok().map(|s| plain(&s.to_string())))
        .collect();
    let mut texts = texts.into_iter();
    Some(Heard {
        app,
        title: texts.next().unwrap_or_default(),
        body: texts.collect::<Vec<_>>().join("\n"),
    })
}

fn current(listener: &UserNotificationListener) -> Result<Vec<UserNotification>, Failure> {
    Ok(listener
        .GetNotificationsAsync(NotificationKinds::Toast)
        .map_err(os)?
        .join()
        .map_err(os)?
        .into_iter()
        .collect())
}

pub fn listen(own: Vec<String>, sink: Sink) -> Result<Listener, Failure> {
    if has_identity() {
        return listen_with(own, sink);
    }
    let aumid = packaged()?;
    helper::listen_through(|args| activate(&aumid, args), own, sink, WAIT)
}

pub fn listen_here(sink: Sink) -> Result<Listener, Failure> {
    if !has_identity() {
        return Err(not_packaged());
    }
    listen_with(Vec::new(), sink)
}

fn listen_with(own: Vec<String>, sink: Sink) -> Result<Listener, Failure> {
    let listener = UserNotificationListener::Current().map_err(os)?;
    match listener.GetAccessStatus().map_err(os)? {
        Access::Allowed => {}
        Access::Denied => return Err(Failure::Denied),
        _ => return Err(Failure::NeedsAccess),
    }
    let stopped = Arc::new(AtomicBool::new(false));
    let sink = Arc::new(sink);
    let send = {
        let (own, sink, stopped) = (own.clone(), sink.clone(), stopped.clone());
        move |n: &UserNotification| {
            if stopped.load(Ordering::Acquire) {
                return;
            }
            if let Some(heard) = heard(n).filter(|h| !is_own(&h.app, &own)) {
                sink(Ok(heard));
            }
        }
    };
    let handler = TypedEventHandler::new({
        let send = send.clone();
        move |listener: Ref<UserNotificationListener>,
              args: Ref<UserNotificationChangedEventArgs>| {
            let (Some(listener), Some(args)) = (listener.as_ref(), args.as_ref()) else {
                return Ok(());
            };
            if args.ChangeKind()? == UserNotificationChangedKind::Added {
                if let Ok(n) = listener.GetNotification(args.UserNotificationId()?) {
                    send(&n);
                }
            }
            Ok(())
        }
    });
    if let Ok(token) = listener.NotificationChanged(&handler) {
        return Ok(Listener::new(move || {
            stopped.store(true, Ordering::Release);
            if let Err(error) = listener.RemoveNotificationChanged(token) {
                eprintln!("通知の受け取りを止められませんでした: {}", error.message());
            }
        }));
    }
    let mut seen: HashSet<u32> = current(&listener)?
        .iter()
        .filter_map(|n| n.Id().ok())
        .collect();
    let polling = stopped.clone();
    std::thread::Builder::new()
        .name("malakt-catch".into())
        .spawn(move || {
            while !polling.load(Ordering::Acquire) {
                std::thread::sleep(POLL);
                let Ok(now) = current(&listener) else {
                    continue;
                };
                let mut ids = HashSet::new();
                for n in &now {
                    let Ok(id) = n.Id() else {
                        continue;
                    };
                    ids.insert(id);
                    if !seen.contains(&id) {
                        send(n);
                    }
                }
                seen = ids;
            }
        })
        .map_err(|e| Failure::Os(e.to_string()))?;
    Ok(Listener::new(move || {
        stopped.store(true, Ordering::Release)
    }))
}
