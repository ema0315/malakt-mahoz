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
