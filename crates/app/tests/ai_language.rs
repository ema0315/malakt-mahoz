mod common;
use common::*;

use gpui_kit::{px, size, TestAppContext};
use malakt_core::Store;
use serde_json::json;

#[gpui_kit::test]
fn the_parts_of_the_screen_take_the_language_the_ai_chooses(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    cx.update(|cx| {
        malakt_mahoz::init(Store::open_in_memory().unwrap(), cx);
        wait_for_rooms(cx);
    });
    let (window, view) = common::open(cx, size(px(2000.), px(1125.)));
    let choose = |cx: &mut TestAppContext, language: &str| {
        ui(cx, window, |window, cx| {
            view.update(cx, |v, cx| {
                v.run_ai_tool(
                    "set_app_options",
                    &json!({"language": language}),
                    window,
                    cx,
                )
            })
            .unwrap();
        });
    };
    choose(cx, "en");
    assert_eq!(&*gpui_kit::component::locale(), "en");
    choose(cx, "ja");
    assert_eq!(&*gpui_kit::component::locale(), "ja");
}
