use std::collections::HashSet;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use windows::core::{Ref, HSTRING};
use windows::Foundation::{TypedEventHandler, Uri};
use windows::Management::Deployment::{AddPackageOptions, PackageManager};
use windows::Win32::Foundation::APPMODEL_ERROR_NO_PACKAGE;
use windows::Win32::Storage::Packaging::Appx::GetCurrentPackageFullName;
use windows::UI::Notifications::Management::{
    UserNotificationListener, UserNotificationListenerAccessStatus as Access,
};
use windows::UI::Notifications::{
    KnownNotificationBindings, NotificationKinds, UserNotification,
    UserNotificationChangedEventArgs, UserNotificationChangedKind,
};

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

fn file_uri(path: &Path) -> Result<Uri, Failure> {
    let text = path.display().to_string().replace('\\', "/");
    Uri::CreateUri(&HSTRING::from(format!("file:///{text}"))).map_err(os)
}

pub fn register(exe: &Path, folder: &Path, logo: &[u8]) -> Result<(), Failure> {
    let name = exe
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| Failure::Os(format!("プログラムの名前を読めません: {}", exe.display())))?;
    let dir = exe.parent().ok_or_else(|| {
        Failure::Os(format!(
            "プログラムのフォルダを読めません: {}",
            exe.display()
        ))
    })?;
    let bytes = crate::msix::package(name, "Malakt Mahoz", logo).map_err(Failure::Os)?;
    std::fs::create_dir_all(folder)
        .map_err(|e| Failure::Os(format!("{} を作れませんでした: {e}", folder.display())))?;
    let path = folder.join("malakt-mahoz-catch.msix");
    std::fs::write(&path, bytes)
        .map_err(|e| Failure::Os(format!("{} に書けませんでした: {e}", path.display())))?;
    let options = AddPackageOptions::new().map_err(os)?;
    options
        .SetExternalLocationUri(&file_uri(dir)?)
        .map_err(os)?;
    options.SetAllowUnsigned(true).map_err(os)?;
    let result = PackageManager::new()
        .map_err(os)?
        .AddPackageByUriAsync(&file_uri(&path)?, &options)
        .map_err(os)?
        .join();
    match result {
        Ok(_) => Ok(()),
        Err(error) => Err(os(error)),
    }
}

pub fn request_access(done: Box<dyn FnOnce(Result<(), Failure>) + Send>) {
    let asked = UserNotificationListener::Current().and_then(|l| l.RequestAccessAsync());
    match asked {
        Err(error) => done(Err(os(error))),
        Ok(operation) => {
            let spawned = std::thread::Builder::new()
                .name("malakt-catch-access".into())
                .spawn(move || {
                    done(match operation.join() {
                        Ok(Access::Allowed) => Ok(()),
                        Ok(Access::Denied) => Err(Failure::Denied),
                        Ok(_) => Err(Failure::NeedsAccess),
                        Err(error) => Err(os(error)),
                    })
                });
            if let Err(error) = spawned {
                eprintln!("通知へのアクセスの答えを待てませんでした: {error}");
            }
        }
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
    if !has_identity() {
        return Err(Failure::NeedsPackage);
    }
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
                sink(heard);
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
