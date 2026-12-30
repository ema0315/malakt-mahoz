use gpui_kit::*;
use malakt_core::settings::{CATCH_BROWSER, CATCH_OS};

use crate::{ai, catch, db, downloads, term};

pub fn init(cx: &mut App) {
    let db = db::shared(cx);
    let mut seen = db.read(cx).outside;
    cx.observe(&db, move |db, cx| {
        let db = db.read(cx);
        if db.unlocked && std::mem::replace(&mut seen, db.outside) != db.outside {
            follow(cx);
        }
    })
    .detach();
}

fn follow(cx: &mut App) {
    term::shared(cx).update(cx, |terms, cx| terms.follow_saved(cx));
    downloads::shared(cx).update(cx, |downloads, cx| downloads.follow_saved(cx));
    ai::shared(cx).update(cx, |session, cx| session.follow_saved(cx));
    let store = &db::shared(cx).read(cx).store;
    let os = CATCH_OS.read(store).unwrap_or(CATCH_OS.standard);
    let browser = CATCH_BROWSER.read(store).unwrap_or(CATCH_BROWSER.standard);
    catch::shared(cx).update(cx, |catcher, cx| {
        if catcher.os != os {
            catcher.act(catch::Cmd::SetOs { on: os }, cx);
        }
        if catcher.browser != browser {
            catcher.act(catch::Cmd::SetBrowser { on: browser }, cx);
        }
    });
}

#[cfg(test)]
mod tests {
    use malakt_core::{settings, Store};

    #[gpui_kit::test]
    fn settings_changed_by_another_process_reach_the_running_app(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("data.sqlite3");
        cx.update(|cx| crate::init(Store::open(&path).unwrap(), cx));
        cx.update(crate::db::watch);
        cx.run_until_parked();
        let mut outside = Store::open(&path).unwrap();
        outside
            .set_setting("browser.tab_beside", Some("1"))
            .unwrap();
        outside
            .set_setting("browser.download_rules", Some(r#"{"ask":true}"#))
            .unwrap();
        settings::ARRANGE
            .write(&mut outside, !settings::ARRANGE.standard)
            .unwrap();
        cx.executor()
            .advance_clock(std::time::Duration::from_secs(2));
        cx.run_until_parked();
        cx.update(|cx| {
            assert!(crate::term::shared(cx).read(cx).tabs_beside);
            assert!(crate::downloads::shared(cx).read(cx).rules.ask);
            assert_eq!(
                crate::ai::shared(cx).read(cx).arrange,
                !settings::ARRANGE.standard
            );
        });
    }
}
