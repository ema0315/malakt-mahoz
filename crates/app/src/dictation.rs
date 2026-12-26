use malakt_words::say;

pub fn available() -> bool {
    cfg!(any(target_os = "macos", target_os = "windows"))
}

#[cfg(target_os = "macos")]
pub fn start() -> Result<(), String> {
    use objc2::runtime::{AnyClass, AnyObject, Sel};
    use objc2::{msg_send, sel};
    let Some(class) = AnyClass::get(c"NSApplication") else {
        return Err(say!("音声入力を始められませんでした（NSApplication がありません）").into());
    };
    let nothing: *mut AnyObject = std::ptr::null_mut();
    let action: Sel = sel!(startDictation:);
    let sent: bool = unsafe {
        let app: *mut AnyObject = msg_send![class, sharedApplication];
        msg_send![app, sendAction: action, to: nothing, from: nothing]
    };
    if sent {
        Ok(())
    } else {
        Err(say!("音声入力を始められませんでした。システム設定の「キーボード」で音声入力をオンにしてください").into())
    }
}

#[cfg(target_os = "windows")]
pub fn start() -> Result<(), String> {
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYBD_EVENT_FLAGS, KEYEVENTF_KEYUP,
        VIRTUAL_KEY, VK_LWIN,
    };
    let key = |vk: VIRTUAL_KEY, flags: KEYBD_EVENT_FLAGS| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: vk,
                wScan: 0,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    };
    let h = VIRTUAL_KEY(u16::from(b'H'));
    let none = KEYBD_EVENT_FLAGS(0);
    let inputs = [
        key(VK_LWIN, none),
        key(h, none),
        key(h, KEYEVENTF_KEYUP),
        key(VK_LWIN, KEYEVENTF_KEYUP),
    ];
    let sent = unsafe { SendInput(&inputs, std::mem::size_of::<INPUT>() as i32) };
    if sent as usize == inputs.len() {
        Ok(())
    } else {
        Err(say!(
            "音声入力を始められませんでした（{error}）",
            error = windows::core::Error::from_thread()
        ))
    }
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
pub fn start() -> Result<(), String> {
    Err(say!("この OS では音声入力を始められません").into())
}
