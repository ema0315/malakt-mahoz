use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use gpui_kit::test::TestWindowExt;
use gpui_kit::{AnyWindowHandle, Entity, TestAppContext};
use malakt_caldav::http::{Discovery, Found};
use malakt_core::Store;
use malakt_mahoz::caldav::{CalDav, MemorySecrets};
use malakt_mahoz::state::CustomizeSection;
use malakt_mahoz::{db, MainView};

mod common;
use common::{
    click, click_input, click_input_press, look, open_section, pick,
    round_corners_show_what_is_around, store, ui, visible, win,
};

const URL: &str = "https://v8ne3qjd.example/";

fn start(cx: &mut TestAppContext) -> Arc<AtomicUsize> {
    cx.update(|cx| malakt_mahoz::init(Store::open_in_memory().unwrap(), cx));
    let server = malakt_caldav::memory::Shared::new(malakt_caldav::memory::Memory::new());
    let asked = Arc::new(AtomicUsize::new(0));
    let count = asked.clone();
    let caldav = CalDav {
        secrets: Arc::new(MemorySecrets::default()),
        discover: Arc::new(move |_, _, _| {
            let n = count.fetch_add(1, Ordering::SeqCst);
            let mut calendars = vec![Found {
                href: "/dav/a/".into(),
                name: "h4xq7mzd".into(),
                read_only: false,
            }];
            if n > 0 {
                calendars.push(Found {
                    href: "/dav/b/".into(),
                    name: "t9wk2ncs".into(),
                    read_only: true,
                });
            }
            Ok(Discovery {
                base: format!("{URL}dav/"),
                addresses: Vec::new(),
                calendars,
                user: None,
            })
        }),
        connect: Arc::new(move |_, _, _| Box::new(server.clone())),
    };
    cx.update(|cx| malakt_mahoz::caldav::connect(caldav, cx));
    asked
}

fn open(cx: &mut TestAppContext) -> (AnyWindowHandle, Entity<MainView>) {
    let opened = common::open(cx, win(1280., 800.));
    cx.run_until_parked();
    opened
}

fn settle(cx: &mut TestAppContext, window: AnyWindowHandle) {
    std::thread::sleep(std::time::Duration::from_millis(200));
    look(cx, window, |_, _| {});
}

fn add(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    view: &Entity<MainView>,
    id: &'static str,
) {
    open_section(cx, window, view, CustomizeSection::Sync);
    click(cx, window, "caldav-add");
    click(cx, window, id);
}

fn fill(cx: &mut TestAppContext, window: AnyWindowHandle) {
    click_input(cx, window, "caldav-url", "v8ne3qjd.example/");
    click_input(cx, window, "caldav-user", "p2rf6yla");
    click_input_press(cx, window, "caldav-password", "g7bn4ksw", "enter");
}

fn add_other(cx: &mut TestAppContext, window: AnyWindowHandle, view: &Entity<MainView>) {
    add(cx, window, view, "caldav-pick-other");
    fill(cx, window);
}

fn is_adding(cx: &mut TestAppContext, view: &Entity<MainView>) -> bool {
    cx.update(|cx| view.read(cx).caldav_settings.read(cx).is_adding())
}

fn shown(cx: &mut TestAppContext, window: AnyWindowHandle, id: &'static str) -> String {
    let mut label = String::new();
    look(cx, window, |window, _| {
        label = window.find(id).label().unwrap().to_owned()
    });
    label
}

#[gpui_kit::test]
fn the_phone_catalog_contains_every_visible_desktop_setting(cx: &mut TestAppContext) {
    start(cx);
    let (_, view) = open(cx);
    let catalog = malakt_mobile::settings_catalog();
    let named = |list: &serde_json::Value, name: &str| {
        let list = list.as_array().unwrap();
        list.iter().find(|one| one["name"] == name).cloned()
    };
    for (page, section, name) in cx.update(|cx| view.read(cx).current_settings(cx)) {
        let page_there = named(&catalog, page).unwrap();
        let section_there = named(&page_there["sections"], section).unwrap();
        assert!(
            named(&section_there["rows"], name).is_some(),
            "{page} / {section} / {name}"
        );
    }
}

#[gpui_kit::test]
fn the_import_form_picks_its_mode_and_target_from_menus(cx: &mut TestAppContext) {
    start(cx);
    let (window, view) = open(cx);
    cx.update(|cx| {
        db::shared(cx).update(cx, |db, _| {
            let top = db.store.create_workspace(None, "k1dq8wmv").unwrap();
            let middle = db
                .store
                .create_workspace(Some(&top.id), "z6pt3hrc")
                .unwrap();
            db.store
                .create_workspace(Some(&middle.id), "n5yx2gje")
                .unwrap();
        })
    });
    add(cx, window, &view, "intake-pick-redmine");
    look(cx, window, |window, _| {
        assert!(window.try_find("intake-file").is_none());
        assert!(window.find("caldav-url").visible());
    });
    click(cx, window, "intake-mode");
    pick(cx, window, "ファイルから取り込む");
    click(cx, window, "intake-target");
    pick(cx, window, "k1dq8wmv / z6pt3hrc / n5yx2gje");
    assert_eq!(
        shown(cx, window, "intake-target"),
        "k1dq8wmv / z6pt3hrc / n5yx2gje"
    );

    click(cx, window, "intake-file");
    assert!(cx.did_prompt_for_paths());
    cx.simulate_path_prompt_response(|_| Some(vec![PathBuf::from("/q3vm9tkc/r8hw1zpe.csv")]));
    cx.run_until_parked();
    assert_eq!(shown(cx, window, "intake-file"), "r8hw1zpe.csv");

    click(cx, window, "intake-mode");
    pick(cx, window, "同期する");
    look(cx, window, |window, _| {
        assert!(window.try_find("intake-file").is_none());
        assert!(window.find("caldav-url").visible());
    });
    click(cx, window, "intake-mode");
    pick(cx, window, "ファイルから取り込む");
    look(cx, window, |window, _| {
        assert!(window.find("intake-file").visible());
        assert!(window.try_find("caldav-url").is_none());
    });

    click(cx, window, "intake-server");
    common::press(cx, window, "escape");
    assert!(is_adding(cx, &view));
    click(cx, window, "caldav-cancel");
    assert!(!is_adding(cx, &view));
}

fn press_outside(cx: &mut TestAppContext, window: AnyWindowHandle, view: &Entity<MainView>) {
    common::ui(cx, window, |window, cx| {
        view.update(cx, |v, cx| v.dismiss_outside(window, cx))
    });
}

#[gpui_kit::test]
fn an_untouched_add_dialog_closes_outside(cx: &mut TestAppContext) {
    start(cx);
    let (window, view) = open(cx);
    add(cx, window, &view, "intake-pick-clickup");
    press_outside(cx, window, &view);
    assert!(!is_adding(cx, &view));
}

#[gpui_kit::test]
fn a_typed_token_stays_outside_on_escape_and_across_modes(cx: &mut TestAppContext) {
    start(cx);
    let (window, view) = open(cx);
    add(cx, window, &view, "intake-pick-clickup");
    cx.update(|cx| view.update(cx, |v, _| v.motion = true));
    click_input_press(cx, window, "caldav-password", "g7bn4ksw", "escape");
    assert!(is_adding(cx, &view));
    assert!(cx.update(|cx| view.read(cx).dialog_refused.is_some()));
    cx.update(|cx| view.update(cx, |v, _| v.motion = false));
    press_outside(cx, window, &view);
    assert!(is_adding(cx, &view));

    click(cx, window, "intake-mode");
    pick(cx, window, "ファイルから取り込む");
    click(cx, window, "intake-mode");
    pick(cx, window, "同期する");
    click(cx, window, "caldav-connect");
    settle(cx, window);
    assert!(visible(cx, window, "caldav-finish"));
    press_outside(cx, window, &view);
    assert!(is_adding(cx, &view));
    common::ui(cx, window, |window, cx| {
        window.within("dialog").click("dialog-close", cx)
    });
    assert!(!is_adding(cx, &view));
}

#[gpui_kit::test]
fn the_slack_import_picks_its_kind_and_cancel_closes_it(cx: &mut TestAppContext) {
    start(cx);
    let (window, view) = open(cx);
    add(cx, window, &view, "intake-pick-slack");
    click(cx, window, "intake-mode");
    pick(cx, window, "取り込む");
    look(cx, window, |window, _| {
        assert!(window.try_find("intake-list").is_none())
    });
    click(cx, window, "intake-slack-kind");
    pick(cx, window, "Slack リスト");
    assert!(visible(cx, window, "intake-list"));
    assert!(is_adding(cx, &view));
    click(cx, window, "caldav-cancel");
    assert!(!is_adding(cx, &view));
}

#[gpui_kit::test]
fn sync_now_reads_the_calendars_again(cx: &mut TestAppContext) {
    let asked = start(cx);
    let (window, view) = open(cx);
    add_other(cx, window, &view);
    click(cx, window, "caldav-finish");
    settle(cx, window);
    assert_eq!(asked.load(Ordering::SeqCst), 1);
    let calendars = |cx: &mut TestAppContext| {
        store(cx, |s| {
            let account = s.caldav_accounts().unwrap().remove(0);
            let mut found: Vec<_> = s
                .caldav_calendars(&account.id)
                .unwrap()
                .into_iter()
                .map(|c| (c.name, c.read_only))
                .collect();
            found.sort();
            found
        })
    };
    assert_eq!(calendars(cx), [("h4xq7mzd".to_owned(), false)]);

    ui(cx, window, |window, cx| {
        window.click("caldav-sync", cx);
        window.render_frame(cx);
        assert_eq!(window.find("caldav-sync").disabled(), Some(true));
    });
    settle(cx, window);
    look(cx, window, |window, _| {
        assert_eq!(window.find("caldav-sync").disabled(), None);
    });
    assert_eq!(asked.load(Ordering::SeqCst), 2);
    assert_eq!(
        calendars(cx),
        [
            ("h4xq7mzd".to_owned(), false),
            ("t9wk2ncs".to_owned(), true)
        ]
    );
    assert!(visible(cx, window, ("caldav-calendar", 1usize)));
}

#[gpui_kit::test]
fn cancel_on_the_calendar_list_adds_nothing(cx: &mut TestAppContext) {
    let asked = start(cx);
    asked.fetch_add(1, Ordering::SeqCst);
    let (window, view) = open(cx);
    add_other(cx, window, &view);
    look(cx, window, |window, _| {
        for (at, name) in ["h4xq7mzd", "t9wk2ncs"].into_iter().enumerate() {
            assert_eq!(window.find(("caldav-new-on", at)).label(), Some(name));
        }
        assert!(window.try_find(("caldav-new-locked", 0usize)).is_none());
        assert!(window.find(("caldav-new-locked", 1usize)).visible());
    });
    click(cx, window, "caldav-cancel");
    settle(cx, window);
    look(cx, window, |window, _| {
        assert!(window.try_find(("caldav-new-on", 0usize)).is_none())
    });
    assert!(store(cx, |s| s.caldav_accounts().unwrap().is_empty()));
}

#[gpui_kit::test]
fn the_same_account_is_not_added_twice(cx: &mut TestAppContext) {
    start(cx);
    let (window, view) = open(cx);
    add_other(cx, window, &view);
    click(cx, window, "caldav-finish");
    settle(cx, window);
    click(cx, window, "caldav-add");
    click(cx, window, "caldav-pick-other");
    fill(cx, window);
    assert_eq!(
        shown(cx, window, "caldav-add-error"),
        "このアカウントは、もう追加しています"
    );
    assert_eq!(store(cx, |s| s.caldav_accounts().unwrap().len()), 1);
}

fn serving(cx: &mut TestAppContext) -> malakt_caldav::memory::Shared {
    cx.update(|cx| malakt_mahoz::init(Store::open_in_memory().unwrap(), cx));
    let server = malakt_caldav::memory::Shared::new(malakt_caldav::memory::Memory::new());
    let shared = server.clone();
    let caldav = CalDav {
        secrets: Arc::new(MemorySecrets::default()),
        discover: Arc::new(|_, _, _| {
            Ok(Discovery {
                base: format!("{URL}dav/"),
                addresses: Vec::new(),
                calendars: vec![Found {
                    href: "/dav/a/".into(),
                    name: "h4xq7mzd".into(),
                    read_only: false,
                }],
                user: None,
            })
        }),
        connect: Arc::new(move |_, _, _| Box::new(shared.clone())),
    };
    cx.update(|cx| malakt_mahoz::caldav::connect(caldav, cx));
    server
}

fn ics(uid: &str, title: &str) -> String {
    format!(
        "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//Other//EN\r\nBEGIN:VTODO\r\nUID:{uid}\r\n\
         SUMMARY:{title}\r\nSTATUS:NEEDS-ACTION\r\nEND:VTODO\r\nEND:VCALENDAR\r\n"
    )
}

fn task_id(cx: &mut TestAppContext, title: &str) -> String {
    store(cx, |s| {
        s.tasks(malakt_core::Scope::All, &malakt_core::TaskFilter::default())
            .unwrap()
            .into_iter()
            .find(|t| t.title == title)
            .map(|t| t.id)
            .expect(title)
    })
}

fn has_title(cx: &mut TestAppContext, title: &str) -> bool {
    store(cx, |s| {
        s.tasks(malakt_core::Scope::All, &malakt_core::TaskFilter::default())
            .unwrap()
            .iter()
            .any(|t| t.title == title)
    })
}

#[gpui_kit::test]
fn a_synced_task_edited_here_is_sent_back_and_stays_after_the_account_is_removed(
    cx: &mut TestAppContext,
) {
    let server = serving(cx);
    server
        .lock()
        .edit("/dav/a/r7kq2vxm.ics", &ics("r7kq2vxm", "名前はまだ無い"));
    let (window, view) = open(cx);
    add_other(cx, window, &view);
    click(cx, window, "caldav-finish");
    settle(cx, window);
    assert!(has_title(cx, "名前はまだ無い"));

    let first = task_id(cx, "名前はまだ無い");
    assert!(store(cx, |s| s.sync_label_of_task(&first).unwrap()).is_some());
    cx.update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            let task = db.store.task(&first).unwrap();
            let mut draft = malakt_core::TaskDraft::from(&task);
            draft.title = "どこで生れたかとんと見当がつかぬ".into();
            db.store.update_task(&first, &draft).unwrap();
            cx.notify();
        })
    });
    click(cx, window, "caldav-sync");
    assert!(server
        .lock()
        .ics("/dav/a/r7kq2vxm.ics")
        .unwrap()
        .contains("SUMMARY:どこで生れたかとんと見当がつかぬ"));

    server.lock().edit(
        "/dav/a/r3tn8yjw.ics",
        &ics("r3tn8yjw", "ニャーニャー泣いていた"),
    );
    click(cx, window, "caldav-sync");
    assert!(has_title(cx, "どこで生れたかとんと見当がつかぬ"));
    assert!(has_title(cx, "ニャーニャー泣いていた"));
    assert_eq!(server.lock().objects.len(), 2);
    let second = task_id(cx, "ニャーニャー泣いていた");
    assert!(store(cx, |s| s.sync_label_of_task(&second).unwrap()).is_some());

    click(cx, window, ("caldav-remove", 0usize));
    click(cx, window, "account-remove-yes");
    assert!(store(cx, |s| s.caldav_accounts().unwrap().is_empty()));
    assert!(store(cx, |s| s.sync_label_of_task(&first).unwrap()).is_none());
    assert!(store(cx, |s| s.sync_label_of_task(&second).unwrap()).is_none());
    assert!(has_title(cx, "どこで生れたかとんと見当がつかぬ"));
    assert!(has_title(cx, "ニャーニャー泣いていた"));
    assert_eq!(server.lock().objects.len(), 2);
}

fn puts(server: &malakt_caldav::memory::Shared) -> usize {
    let calls = &server.lock().calls;
    calls.iter().filter(|call| call.starts_with("put ")).count()
}

fn pass(cx: &mut TestAppContext, seconds: u64) {
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(seconds));
    cx.run_until_parked();
}

#[gpui_kit::test]
fn the_notice_of_a_failure_does_not_send_the_same_tasks_again(cx: &mut TestAppContext) {
    let server = two_calendars(cx);
    let (window, view) = open(cx);
    add(cx, window, &view, "caldav-pick-other");
    fill(cx, window);
    click(cx, window, "caldav-finish");
    settle(cx, window);
    let workspace = store(cx, |s| s.workspaces().unwrap())
        .into_iter()
        .find(|w| w.name == "h4xq7mzd")
        .unwrap()
        .id;
    server.lock().read_only = true;
    cx.update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            db.store
                .add_task_in(Some(&workspace), "名前はまだ無い")
                .unwrap();
            cx.notify();
        })
    });

    pass(cx, 2);
    assert_eq!(puts(&server), 1);
    assert_eq!(faults(cx, &view), 1);
    pass(cx, 2);
    pass(cx, 2);
    assert_eq!(puts(&server), 1);
}

fn faults(cx: &mut TestAppContext, view: &Entity<MainView>) -> usize {
    cx.update(|cx| view.read(cx).shown_faults().len())
}

#[gpui_kit::test]
fn an_unreachable_server_raises_no_card_and_a_card_leaves_after_a_sync_succeeds(
    cx: &mut TestAppContext,
) {
    let server = serving(cx);
    let (window, view) = open(cx);
    add_other(cx, window, &view);
    click(cx, window, "caldav-finish");
    settle(cx, window);

    server.lock().offline = true;
    click(cx, window, "caldav-sync");
    assert_eq!(faults(cx, &view), 0);
    look(cx, window, |window, _| {
        assert!(window.try_find(("caldav-error", 0usize)).is_none())
    });

    server.lock().offline = false;
    let account = store(cx, |s| s.caldav_accounts().unwrap().remove(0).id);
    cx.update(|cx| {
        let secrets = cx.global::<CalDav>().secrets.clone();
        secrets.delete(&account).unwrap();
    });
    click(cx, window, "caldav-sync");
    assert_eq!(faults(cx, &view), 1);

    cx.update(|cx| {
        let secrets = cx.global::<CalDav>().secrets.clone();
        secrets.set(&account, "g7bn4ksw").unwrap();
    });
    click(cx, window, "caldav-sync");
    assert_eq!(faults(cx, &view), 0);
}

fn two_calendars(cx: &mut TestAppContext) -> malakt_caldav::memory::Shared {
    cx.update(|cx| malakt_mahoz::init(Store::open_in_memory().unwrap(), cx));
    let server = malakt_caldav::memory::Shared::new(malakt_caldav::memory::Memory::new());
    let shared = server.clone();
    let caldav = CalDav {
        secrets: Arc::new(MemorySecrets::default()),
        discover: Arc::new(|_, _, _| {
            Ok(Discovery {
                base: format!("{URL}dav/"),
                addresses: Vec::new(),
                calendars: vec![
                    Found {
                        href: "/dav/a/".into(),
                        name: "h4xq7mzd".into(),
                        read_only: false,
                    },
                    Found {
                        href: "/dav/b/".into(),
                        name: "t9wk2ncs".into(),
                        read_only: false,
                    },
                ],
                user: None,
            })
        }),
        connect: Arc::new(move |_, _, _| Box::new(shared.clone())),
    };
    cx.update(|cx| malakt_mahoz::caldav::connect(caldav, cx));
    server
}

#[gpui_kit::test]
fn a_calendar_turned_on_and_off_brings_and_keeps_its_own_tasks(cx: &mut TestAppContext) {
    let server = two_calendars(cx);
    server
        .lock()
        .edit("/dav/a/r7kq2vxm.ics", &ics("r7kq2vxm", "名前はまだ無い"));
    server.lock().edit(
        "/dav/b/k3wz8qtp.ics",
        &ics("k3wz8qtp", "ニャーニャー泣いていた"),
    );
    let (window, view) = open(cx);
    add(cx, window, &view, "caldav-pick-other");
    fill(cx, window);
    click(cx, window, ("caldav-new-on", 1usize));
    click(cx, window, "caldav-finish");
    settle(cx, window);
    assert!(has_title(cx, "名前はまだ無い"));
    assert!(!has_title(cx, "ニャーニャー泣いていた"));

    click(cx, window, ("caldav-on", 1usize));
    click(cx, window, "caldav-sync");
    settle(cx, window);
    assert!(has_title(cx, "名前はまだ無い"));
    assert!(has_title(cx, "ニャーニャー泣いていた"));
    let kept = task_id(cx, "ニャーニャー泣いていた");
    assert!(store(cx, |s| s.sync_label_of_task(&kept).unwrap()).is_some());

    click(cx, window, ("caldav-on", 0usize));
    click(cx, window, "caldav-sync");
    settle(cx, window);
    assert!(has_title(cx, "名前はまだ無い"));
    assert!(has_title(cx, "ニャーニャー泣いていた"));
    assert_eq!(server.lock().objects.len(), 2);
}

#[gpui_kit::test]
fn synced_calendars_come_first_and_a_row_opens_its_workspace(cx: &mut TestAppContext) {
    two_calendars(cx);
    let (window, view) = open(cx);
    add(cx, window, &view, "caldav-pick-other");
    fill(cx, window);
    click(cx, window, ("caldav-new-on", 0usize));
    click(cx, window, "caldav-finish");
    settle(cx, window);
    look(cx, window, |window, _| {
        let off = window.find(("caldav-calendar", 0usize)).bounds();
        let on = window.find(("caldav-calendar", 1usize)).bounds();
        assert!(on.bottom() <= off.top(), "{on:?} {off:?}");
        assert!(window.find(("caldav-parted", 0usize)).visible());
        assert!(window.try_find(("caldav-link", 1usize)).is_none());
    });
    click(cx, window, ("caldav-calendar", 0usize));
    look(cx, window, |window, _| {
        assert!(window.try_find(("caldav-link", 0usize)).is_none());
    });
    click(cx, window, ("caldav-calendar", 1usize));
    assert!(visible(cx, window, ("caldav-link", 1usize)));
    click(cx, window, ("caldav-calendar", 1usize));
    look(cx, window, |window, _| {
        assert!(window.try_find(("caldav-link", 1usize)).is_none());
    });
}

#[gpui_kit::test]
fn an_account_of_read_only_calendars_shows_one_lock(cx: &mut TestAppContext) {
    cx.update(|cx| malakt_mahoz::init(Store::open_in_memory().unwrap(), cx));
    cx.update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            db.store
                .add_caldav_account(
                    URL,
                    "p2rf6yla",
                    "",
                    &[],
                    &[
                        Found {
                            href: "/dav/a/".into(),
                            name: "h4xq7mzd".into(),
                            read_only: true,
                        },
                        Found {
                            href: "/dav/b/".into(),
                            name: "t9wk2ncs".into(),
                            read_only: true,
                        },
                    ],
                )
                .unwrap();
            cx.notify();
        })
    });
    let (window, view) = open(cx);
    open_section(cx, window, &view, CustomizeSection::Sync);
    look(cx, window, |window, _| {
        assert!(window.find(("caldav-account-lock", 0usize)).visible());
        assert!(window.try_find(("caldav-lock", 0usize)).is_none());
        assert!(window.try_find(("caldav-lock", 1usize)).is_none());
        assert!(window.try_find(("caldav-parted", 0usize)).is_none());
    });
}

#[gpui_kit::test]
fn a_narrow_calendar_list_stays_inside_the_round_corners(cx: &mut TestAppContext) {
    use malakt_mahoz::theme::{self, Choice};
    cx.update(|cx| malakt_mahoz::init(Store::open_in_memory().unwrap(), cx));
    cx.update(|cx| {
        db::shared(cx).update(cx, |db, cx| {
            db.store
                .add_caldav_account(
                    URL,
                    "p2rf6yla",
                    "",
                    &[],
                    &[Found {
                        href: "/dav/a/".into(),
                        name: "h4xq7mzd".repeat(8),
                        read_only: false,
                    }],
                )
                .unwrap();
            cx.notify();
        })
    });
    let (window, view) = common::open(cx, win(800., 800.));
    cx.run_until_parked();
    open_section(cx, window, &view, CustomizeSection::Sync);
    click(cx, window, ("caldav-calendar", 0usize));
    for choice in [Choice::Light, Choice::Dark] {
        ui(cx, window, |window, cx| {
            theme::set(choice, window, cx).unwrap()
        });
        round_corners_show_what_is_around(cx, window, &format!("narrow-caldav {choice:?}"));
    }
}

#[gpui_kit::test]
fn the_sync_mark_of_an_account_turns_then_checks_then_rests(cx: &mut TestAppContext) {
    start(cx);
    let (window, view) = open(cx);
    add_other(cx, window, &view);
    click(cx, window, "caldav-finish");
    settle(cx, window);
    let reaches = |cx: &mut TestAppContext, face: &'static str| {
        for _ in 0..20 {
            let mut shown = false;
            look(cx, window, |window, _| {
                shown = window.try_find(face).is_some()
            });
            if shown {
                return true;
            }
            cx.executor()
                .advance_clock(std::time::Duration::from_millis(500));
            cx.run_until_parked();
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        false
    };
    assert!(reaches(cx, "sync-face-arrows"));
    ui(cx, window, |window, cx| {
        window.click("caldav-sync", cx);
        window.render_frame(cx);
        assert!(window.try_find("sync-face-turning").is_some());
    });
    assert!(reaches(cx, "sync-face-check"));
    assert!(reaches(cx, "sync-face-arrows"));
}
