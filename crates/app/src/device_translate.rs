use std::cell::Cell;

pub type Done = Box<dyn FnOnce(Result<Vec<String>, String>) + Send>;
pub type Translator = fn(Vec<String>, &str, Done);

thread_local! {
    static INJECTED: Cell<Option<Translator>> = const { Cell::new(None) };
}

pub fn use_translator(translator: Translator) {
    INJECTED.set(Some(translator));
}

pub fn translator() -> Option<Translator> {
    INJECTED.get().or_else(system::translator)
}

#[cfg(not(target_os = "macos"))]
mod system {
    pub(super) fn translator() -> Option<super::Translator> {
        None
    }
}

#[cfg(target_os = "macos")]
mod system {
    use std::ffi::{c_char, c_void, CStr, CString};

    use super::{Done, Translator};

    type Answered = extern "C" fn(*mut c_void, *const c_char);

    extern "C" {
        fn malakt_translate_available() -> bool;
        fn malakt_translate(request: *const c_char, context: *mut c_void, done: Answered);
    }

    pub(super) fn translator() -> Option<Translator> {
        unsafe { malakt_translate_available() }.then_some(translate as Translator)
    }

    fn translate(texts: Vec<String>, to: &str, done: Done) {
        let request = serde_json::json!({"texts": texts, "to": to}).to_string();
        let request = match CString::new(request) {
            Ok(request) => request,
            Err(error) => return done(Err(error.to_string())),
        };
        let context = Box::into_raw(Box::new(done)).cast::<c_void>();
        unsafe { malakt_translate(request.as_ptr(), context, answered) }
    }

    extern "C" fn answered(context: *mut c_void, answer: *const c_char) {
        let done = unsafe { Box::from_raw(context.cast::<Done>()) };
        let answer = unsafe { CStr::from_ptr(answer) }.to_string_lossy();
        done(super::texts_of(&answer));
    }
}

#[cfg(any(test, target_os = "macos"))]
fn texts_of(answer: &str) -> Result<Vec<String>, String> {
    #[derive(serde::Deserialize)]
    struct Answer {
        texts: Option<Vec<String>>,
        error: Option<String>,
    }
    let answer: Answer = serde_json::from_str(answer).map_err(|error| error.to_string())?;
    answer.texts.ok_or_else(|| answer.error.unwrap_or_default())
}

#[cfg(test)]
mod tests {
    use super::texts_of;

    #[test]
    fn the_answer_of_the_device_is_the_translations_or_the_reason_it_failed() {
        assert_eq!(
            texts_of(r#"{"texts":["q7xk2mvp"]}"#),
            Ok(vec!["q7xk2mvp".to_owned()])
        );
        assert_eq!(texts_of(r#"{"error":"r5mt28"}"#), Err("r5mt28".to_owned()));
    }
}
