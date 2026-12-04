use std::path::{Path, PathBuf};

fn vendor() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../vendor")
}

fn paths_in(build: &str) -> Vec<String> {
    let mut found = Vec::new();
    for line in build.lines() {
        let line = line.trim_start();
        if line.starts_with("//") || line.contains("println!") {
            continue;
        }
        let mut parts = line.split('"');
        parts.next();
        while let Some(text) = parts.next() {
            parts.next();
            let named = text.contains('/')
                || text
                    .rsplit_once('.')
                    .is_some_and(|(_, ext)| !ext.is_empty());
            let plain = text
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "/._-".contains(c));
            if named && plain && !text.is_empty() {
                found.push(text.to_string());
            }
        }
    }
    found
}

#[test]
fn vendored_crates_have_every_file_their_build_reads() {
    let mut missing = Vec::new();
    let mut checked = 0;
    for entry in std::fs::read_dir(vendor()).unwrap() {
        let root = entry.unwrap().path();
        let Ok(build) = std::fs::read_to_string(root.join("build.rs")) else {
            continue;
        };
        let names = paths_in(&build);
        for name in &names {
            let found = root.join(name).exists()
                || names.iter().any(|dir| root.join(dir).join(name).exists());
            checked += 1;
            if !found {
                missing.push(format!("{}: {name}", root.display()));
            }
        }
    }
    assert!(
        checked > 0,
        "build.rs からファイルの名前を 1 悪な種族であった"
    );
    assert!(
        missing.is_empty(),
        "vendor かりである吾輩は猫である名:\n{}",
        missing.join("\n")
    );
}

#[test]
fn gpui_has_its_windows_resources() {
    let dir = vendor().join("gpui-pre/resources/windows");
    for name in ["gpui.rc", "gpui.manifest.xml"] {
        assert!(
            dir.join(name).is_file(),
            "{name} が {} かりで",
            dir.display()
        );
    }
    let rc = std::fs::read_to_string(dir.join("gpui.rc")).unwrap();
    assert!(rc.contains("gpui.manifest.xml"));
}

struct Grip;

impl gpui_kit::Render for Grip {
    fn render(
        &mut self,
        _: &mut gpui_kit::Window,
        _: &mut gpui_kit::Context<Self>,
    ) -> impl gpui_kit::IntoElement {
        use gpui_kit::{InteractiveElement, Styled};
        gpui_kit::div()
            .id("grip")
            .size_full()
            .window_control_area(gpui_kit::WindowControlArea::Drag)
    }
}

struct Holder {
    grip: gpui_kit::Entity<Grip>,
    turn: usize,
}

impl gpui_kit::Render for Holder {
    fn render(
        &mut self,
        _: &mut gpui_kit::Window,
        _: &mut gpui_kit::Context<Self>,
    ) -> impl gpui_kit::IntoElement {
        use gpui_kit::{ParentElement, Styled};
        let mut style = gpui_kit::StyleRefinement::default();
        style.size.width = Some(gpui_kit::relative(1.).into());
        style.size.height = Some(gpui_kit::relative(1.).into());
        gpui_kit::div()
            .size_full()
            .child(self.turn.to_string())
            .child(gpui_kit::AnyView::from(self.grip.clone()).cached(style))
    }
}

#[gpui_kit::test]
fn a_reused_view_keeps_its_window_drag_area(cx: &mut gpui_kit::TestAppContext) {
    use gpui_kit::test::TestWindowExt;
    use gpui_kit::{AppContext, Modifiers, VisualTestContext, WindowControlArea};
    let (window, holder) = cx.update(|cx| {
        gpui_kit::open_window(Default::default(), cx, |_, cx| {
            let grip = cx.new(|_| Grip);
            cx.new(|_| Holder { grip, turn: 0 })
        })
        .unwrap()
    });
    cx.run_until_parked();
    let at = gpui_kit::point(gpui_kit::px(200.), gpui_kit::px(200.));
    let mut v = VisualTestContext::from_window(window, cx);
    v.simulate_mouse_move(at, None, Modifiers::default());
    v.update(|window, cx| window.render_frame(cx));
    assert_eq!(
        cx.window_control_under_mouse(window),
        Some(WindowControlArea::Drag)
    );
    for turn in 1..=2 {
        cx.update(|cx| {
            holder.update(cx, |holder, cx| {
                holder.turn = turn;
                cx.notify();
            })
        });
        cx.simulate_window_frame(window);
        assert_eq!(
            cx.window_control_under_mouse(window),
            Some(WindowControlArea::Drag)
        );
    }
}

#[test]
fn only_the_app_resource_embeds_the_windows_manifest() {
    let rc =
        std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/icon/icon.rc"))
            .unwrap();
    let manifests = rc
        .lines()
        .filter(|line| line.split_whitespace().nth(1) == Some("24"))
        .count();
    assert_eq!(manifests, 1);
    let manifest = std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/icon/app.manifest"),
    )
    .unwrap();
    assert!(manifest.contains("PerMonitorV2"));
    assert!(!manifest.contains("OID."));
    let build = std::fs::read_to_string(vendor().join("gpui-pre/build.rs")).unwrap();
    assert!(build.contains("not(feature = \"windows-manifest-provided-by-host\")"));
    for host in ["gpui-component", "gpui-base"] {
        let manifest = std::fs::read_to_string(vendor().join(host).join("Cargo.toml")).unwrap();
        let block: Vec<&str> = manifest
            .lines()
            .skip_while(|line| line.trim() != "[dependencies.gpui]")
            .take_while(|line| !line.trim().is_empty())
            .collect();
        assert!(block.contains(&"features = [\"windows-manifest-provided-by-host\"]"));
    }
}

struct Corner {
    clipped: bool,
}

impl gpui_kit::Render for Corner {
    fn render(
        &mut self,
        _: &mut gpui_kit::Window,
        _: &mut gpui_kit::Context<Self>,
    ) -> impl gpui_kit::IntoElement {
        use gpui_kit::{canvas, div, fill, point, px, rgb, BoxShadow, ParentElement, Styled};
        let past = div()
            .absolute()
            .top(px(-3.))
            .left(px(-3.))
            .right(px(-3.))
            .bottom(px(-3.))
            .bg(rgb(0xd6409f));
        let near = div()
            .absolute()
            .top(px(0.6))
            .left(px(0.6))
            .size(px(40.))
            .bg(rgb(0x3e63dd));
        let lined = div()
            .absolute()
            .top(px(0.7))
            .right(px(0.7))
            .size(px(40.))
            .border_1()
            .border_color(rgb(0x30a46c));
        let shaded = div()
            .absolute()
            .bottom(px(2.))
            .left(px(2.))
            .size(px(20.))
            .shadow(vec![BoxShadow {
                color: gpui_kit::black(),
                offset: point(px(-2.), px(2.)),
                blur_radius: px(4.),
                spread_radius: px(2.),
                inset: false,
            }]);
        let drawn = canvas(
            |_, _, _| (),
            |bounds, _, window, _| {
                let corner = bounds.bottom_right();
                let mut path = gpui_kit::PathBuilder::fill();
                path.move_to(corner);
                path.line_to(point(corner.x - px(30.), corner.y));
                path.line_to(point(corner.x, corner.y - px(30.)));
                path.close();
                window.paint_path(path.build().unwrap(), rgb(0xf76b15));
                window.paint_quad(fill(
                    gpui_kit::Bounds::new(
                        point(corner.x - px(9.3), corner.y - px(9.3)),
                        gpui_kit::size(px(9.3), px(9.3)),
                    ),
                    rgb(0x12a594),
                ));
            },
        )
        .absolute()
        .size_full();
        let words = div()
            .absolute()
            .top(px(-6.))
            .left(px(-2.))
            .child("吾輩は猫である。");
        let card = div()
            .absolute()
            .top(px(7.3))
            .left(px(5.1))
            .w(px(300.7))
            .h(px(200.3))
            .rounded(px(16.))
            .border_1()
            .border_color(rgb(0x8e4ec6))
            .bg(rgb(0xffffff))
            .overflow_hidden();
        let content = [past, near, lined, shaded, words];
        if self.clipped {
            div().size_full().child(card.children(content).child(drawn))
        } else {
            div().size_full().child(card).child(
                div()
                    .absolute()
                    .top(px(8.3))
                    .left(px(6.1))
                    .w(px(298.7))
                    .h(px(198.3))
                    .children(content)
                    .child(drawn),
            )
        }
    }
}

struct Around {
    corner: gpui_kit::Entity<Corner>,
    turn: usize,
}

impl gpui_kit::Render for Around {
    fn render(
        &mut self,
        _: &mut gpui_kit::Window,
        _: &mut gpui_kit::Context<Self>,
    ) -> impl gpui_kit::IntoElement {
        use gpui_kit::{ParentElement, Styled};
        let mut style = gpui_kit::StyleRefinement::default();
        style.size.width = Some(gpui_kit::relative(1.).into());
        style.size.height = Some(gpui_kit::relative(1.).into());
        gpui_kit::div()
            .size_full()
            .child(gpui_kit::AnyView::from(self.corner.clone()).cached(style))
            .child(
                gpui_kit::div()
                    .absolute()
                    .bottom_0()
                    .right_0()
                    .child(self.turn.to_string()),
            )
    }
}

fn corner_leaks_at_every_scale(
    cx: &mut gpui_kit::TestAppContext,
    clipped: bool,
) -> Vec<(f32, bool, usize)> {
    use gpui_kit::test::TestWindowExt;
    use gpui_kit::{AppContext, VisualTestContext};
    let (window, around) = cx.update(|cx| {
        gpui_kit::open_window(Default::default(), cx, |_, cx| {
            let corner = cx.new(|_| Corner { clipped });
            cx.new(|_| Around { corner, turn: 0 })
        })
        .unwrap()
    });
    cx.run_until_parked();
    let mut seen = Vec::new();
    for scale in [1., 1.25, 1.5, 1.75, 2., 2.25, 3.] {
        cx.simulate_window_scale(window, scale);
        cx.run_until_parked();
        let mut v = VisualTestContext::from_window(window, cx);
        let leaks = v.update(|window, cx| {
            window.render_frame(cx);
            window.corner_leaks().len()
        });
        seen.push((scale, false, leaks));
        cx.update(|cx| {
            around.update(cx, |around, cx| {
                around.turn += 1;
                cx.notify();
            })
        });
        cx.simulate_window_frame(window);
        let leaks = v.update(|window, _| window.corner_leaks().len());
        seen.push((scale, true, leaks));
    }
    seen
}

#[gpui_kit::test]
fn a_round_card_cuts_every_kind_of_paint_at_every_scale(cx: &mut gpui_kit::TestAppContext) {
    let seen = corner_leaks_at_every_scale(cx, true);
    assert!(seen.iter().all(|(_, _, leaks)| *leaks == 0), "{seen:?}");
}

#[gpui_kit::test]
fn paint_over_a_round_corner_from_outside_the_card_is_found(cx: &mut gpui_kit::TestAppContext) {
    let seen = corner_leaks_at_every_scale(cx, false);
    assert!(seen.iter().all(|(_, _, leaks)| *leaks > 0), "{seen:?}");
}
