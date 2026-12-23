use windows::core::{factory, HSTRING};
use windows::Security::Credentials::UI::{
    UserConsentVerificationResult as Outcome, UserConsentVerifier,
};
use windows::Win32::Foundation::HWND;
use windows::Win32::System::WinRT::{
    IUserConsentVerifierInterop, RoInitialize, RO_INIT_MULTITHREADED,
};
use windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow;
use windows_future::IAsyncOperation;

use crate::{Failure, Request};

pub fn verify(request: &Request) -> Result<(), Failure> {
    let _ = unsafe { RoInitialize(RO_INIT_MULTITHREADED) };
    let message = HSTRING::from(format!("{}: {}", request.app, request.action));
    let over_window = request
        .window
        .and_then(|window| ask_over(window, &message).ok());
    let outcome = match over_window {
        Some(outcome) => outcome,
        None => UserConsentVerifier::RequestVerificationAsync(&message)
            .and_then(|asked| asked.join())
            .map_err(os)?,
    };
    match outcome {
        Outcome::Verified => Ok(()),
        Outcome::DeviceNotPresent | Outcome::NotConfiguredForUser | Outcome::DisabledByPolicy => {
            Err(Failure::Unavailable)
        }
        _ => Err(Failure::Denied),
    }
}

fn ask_over(window: isize, message: &HSTRING) -> windows::core::Result<Outcome> {
    let interop = factory::<UserConsentVerifier, IUserConsentVerifierInterop>()?;
    let asked: IAsyncOperation<Outcome> =
        unsafe { interop.RequestVerificationForWindowAsync(HWND(window as _), message)? };
    asked.join()
}

pub fn front_window() -> Option<isize> {
    let window = unsafe { GetForegroundWindow() };
    (!window.is_invalid()).then_some(window.0 as isize)
}

fn os(error: windows::core::Error) -> Failure {
    Failure::Os(error.message())
}
