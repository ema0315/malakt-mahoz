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
