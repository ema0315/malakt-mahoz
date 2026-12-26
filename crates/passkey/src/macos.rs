use malakt_words::say;
use std::sync::mpsc;

use block2::RcBlock;
use objc2::runtime::Bool;
use objc2_foundation::{NSError, NSString};
use objc2_local_authentication::{LAContext, LAPolicy};

use crate::{Failure, Request};

pub fn verify(request: &Request) -> Result<(), Failure> {
    let policy = LAPolicy::DeviceOwnerAuthentication;
    let context = unsafe { LAContext::new() };
    if unsafe { context.canEvaluatePolicy_error(policy) }.is_err() {
        return Err(Failure::Unavailable);
    }
    let (sender, receiver) = mpsc::channel();
    let reply = RcBlock::new(move |ok: Bool, _error: *mut NSError| {
        let _ = sender.send(ok.as_bool());
    });
    let reason = NSString::from_str(&request.action);
    unsafe { context.evaluatePolicy_localizedReason_reply(policy, &reason, &reply) };
    match receiver.recv() {
        Ok(true) => Ok(()),
        Ok(false) => Err(Failure::Denied),
        Err(_) => Err(Failure::Os(say!("macOS から答えが返りませんでした").into())),
    }
}
