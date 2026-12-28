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
            let program = text.starts_with('/') || text.ends_with(".exe");
            if named && plain && !program && !text.is_empty() {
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
            let inside = div().mt(px(60.)).ml(px(60.)).size(px(4.)).bg(rgb(0x8e4ec6));
            div().size_full().child(card.child(inside)).child(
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

const STAR: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path d="M12 0C12.9 7.6 16.4 11.1 24 12C16.4 12.9 12.9 16.4 12 24C11.1 16.4 7.6 12.9 0 12C7.6 11.1 11.1 7.6 12 0Z" fill="currentColor"/></svg>"#;

struct Haloed;

impl gpui_kit::Render for Haloed {
    fn render(
        &mut self,
        _: &mut gpui_kit::Window,
        _: &mut gpui_kit::Context<Self>,
    ) -> impl gpui_kit::IntoElement {
        use gpui_kit::{
            div, point, px, rgb, svg, transparent_black, ParentElement, Styled,
            TimedTransformation, Transformation,
        };
        let star = |color: u32| {
            svg()
                .data(STAR)
                .size(px(24.))
                .flex_none()
                .text_color(rgb(color))
        };
        let moving = |color: u32| {
            svg()
                .data(STAR)
                .size(px(24.))
                .flex_none()
                .text_color(rgb(color))
                .with_timed_transformation(
                    TimedTransformation::new(std::time::Duration::from_secs(2))
                        .from(Transformation::translate(point(px(0.), px(0.))))
                        .to(Transformation::translate(point(px(0.), px(200.)))),
                )
        };
        div()
            .size_full()
            .relative()
            .child(
                div().absolute().inset_0().overflow_hidden().child(
                    div()
                        .absolute()
                        .top(px(10.))
                        .left(px(10.))
                        .text_halo(transparent_black())
                        .child(moving(0xd6409f)),
                ),
            )
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .text_halo(rgb(0xffffff))
                    .flex()
                    .gap_4()
                    .p(px(60.))
                    .child(star(0x3e63dd))
                    .child(div().text_halo(transparent_black()).child(star(0x30a46c)))
                    .child(div().bg(rgb(0xf76b15)).child(star(0x8e4ec6)))
                    .child(div().size(px(1.)).child(star(0x12a594)))
                    .child(moving(0x0090ff))
                    .child(
                        div()
                            .absolute()
                            .top(px(120.))
                            .left_0()
                            .h(px(40.))
                            .w(px(300.))
                            .bg(rgb(0xffd23f)),
                    ),
            )
    }
}

#[gpui_kit::test]
fn still_icons_inside_a_halo_get_one_under_them_and_moving_shapes_stay_under_what_follows(
    cx: &mut gpui_kit::TestAppContext,
) {
    use gpui_kit::test::TestWindowExt;
    use gpui_kit::{rgb, AppContext, Hsla, SpriteAnimationId, VisualTestContext};
    let (window, _) = cx.update(|cx| {
        gpui_kit::open_window(Default::default(), cx, |_, cx| cx.new(|_| Haloed)).unwrap()
    });
    cx.run_until_parked();
    for scale in [1., 1.25, 1.5, 1.75, 2.] {
        cx.simulate_window_scale(window, scale);
        cx.run_until_parked();
        let mut v = VisualTestContext::from_window(window, cx);
        let (sprites, quads) = v.update(|window, cx| {
            window.render_frame(cx);
            (window.painted_sprites(), window.painted_quads())
        });
        let white: Hsla = rgb(0xffffff).into();
        let of = |color: u32| {
            let color: Hsla = rgb(color).into();
            sprites
                .iter()
                .filter(|s| s.color == color)
                .collect::<Vec<_>>()
        };
        let halos = of(0xffffff);
        let haloed = |color: u32| {
            of(color).iter().all(|icon| {
                halos.iter().any(|halo| {
                    halo.order < icon.order
                        && halo.bounds.origin.x < icon.bounds.origin.x
                        && halo.bounds.origin.y < icon.bounds.origin.y
                        && halo.bounds.size.width > icon.bounds.size.width
                        && halo.bounds.size.height > icon.bounds.size.height
                        && halo.bounds.intersects(&icon.bounds)
                })
            }) && !of(color).is_empty()
        };
        assert!(haloed(0x3e63dd), "{scale}");
        assert!(haloed(0x12a594), "{scale}");
        assert!(!haloed(0x30a46c), "{scale}");
        assert!(!haloed(0x8e4ec6), "{scale}");
        assert!(haloed(0x0090ff), "{scale}");
        assert_eq!(halos.len(), 3, "{scale}");
        assert_eq!(
            halos
                .iter()
                .filter(|s| s.animation != SpriteAnimationId::NONE)
                .count(),
            1,
            "{scale}"
        );
        let moving = of(0xd6409f);
        assert_eq!(moving.len(), 1, "{scale}");
        assert_ne!(moving[0].animation, SpriteAnimationId::NONE);
        assert!(moving.iter().all(|s| s.color != white));
        let below = gpui_kit::Background::from(rgb(0xffd23f));
        let card = quads.iter().find(|q| q.background == below).unwrap();
        assert!(!card.bounds.intersects(&moving[0].bounds), "{scale}");
        assert!(moving[0].order < card.order, "{scale}");
    }
}

struct Star;

impl gpui_kit::Render for Star {
    fn render(
        &mut self,
        _: &mut gpui_kit::Window,
        _: &mut gpui_kit::Context<Self>,
    ) -> impl gpui_kit::IntoElement {
        use gpui_kit::{div, px, rgb, svg, ParentElement, Styled};
        div()
            .size_full()
            .p(px(40.))
            .child(svg().data(STAR).size(px(24.)).text_color(rgb(0x3e63dd)))
    }
}

struct StarHolder {
    star: gpui_kit::Entity<Star>,
    halo: Option<u32>,
}

impl gpui_kit::Render for StarHolder {
    fn render(
        &mut self,
        _: &mut gpui_kit::Window,
        _: &mut gpui_kit::Context<Self>,
    ) -> impl gpui_kit::IntoElement {
        use gpui_kit::{rgb, ParentElement, Styled};
        let mut style = gpui_kit::StyleRefinement::default();
        style.size.width = Some(gpui_kit::relative(1.).into());
        style.size.height = Some(gpui_kit::relative(1.).into());
        let holder = gpui_kit::div().size_full();
        let holder = match self.halo {
            Some(color) => holder.text_halo(rgb(color)),
            None => holder,
        };
        holder.child(gpui_kit::AnyView::from(self.star.clone()).cached(style))
    }
}

#[gpui_kit::test]
fn a_reused_view_follows_the_halo_around_it(cx: &mut gpui_kit::TestAppContext) {
    use gpui_kit::{rgb, AppContext, Hsla, VisualTestContext};
    let (window, holder) = cx.update(|cx| {
        gpui_kit::open_window(Default::default(), cx, |_, cx| {
            let star = cx.new(|_| Star);
            cx.new(|_| StarHolder { star, halo: None })
        })
        .unwrap()
    });
    cx.run_until_parked();
    let mut seen = Vec::new();
    for halo in [None, Some(0xffffff), Some(0x12a594), None] {
        cx.update(|cx| {
            holder.update(cx, |holder, cx| {
                holder.halo = halo;
                cx.notify();
            })
        });
        cx.simulate_window_frame(window);
        cx.run_until_parked();
        cx.simulate_window_frame(window);
        let mut v = VisualTestContext::from_window(window, cx);
        let colors: Vec<Hsla> = v.update(|window, _| {
            window
                .painted_sprites()
                .into_iter()
                .map(|sprite| sprite.color)
                .collect()
        });
        let star: Hsla = rgb(0x3e63dd).into();
        let expected: Vec<Hsla> = halo
            .map(|color| Hsla::from(rgb(color)))
            .into_iter()
            .chain([star])
            .collect();
        seen.push(colors == expected);
    }
    assert_eq!(seen, [true; 4]);
}

struct Tall {
    state: gpui_kit::ListState,
    width: gpui_kit::Pixels,
}

impl gpui_kit::Render for Tall {
    fn render(
        &mut self,
        _: &mut gpui_kit::Window,
        _: &mut gpui_kit::Context<Self>,
    ) -> impl gpui_kit::IntoElement {
        use gpui_kit::{div, list, px, IntoElement, ParentElement, Styled};
        div().w(self.width).h(px(100.)).child(
            list(self.state.clone(), |_, _, _| {
                div().h(px(40.)).into_any_element()
            })
            .size_full(),
        )
    }
}

#[gpui_kit::test]
fn a_list_counts_undrawn_items_by_their_heights(cx: &mut gpui_kit::TestAppContext) {
    use gpui_kit::{px, AppContext, ListAlignment, ListState};
    let state = ListState::new(0, ListAlignment::Top, px(0.));
    let hints = vec![Some(px(300.)); 20];
    state.reset_with_heights(&hints);
    assert_eq!(state.item_heights(), hints);
    let (_, tall) = cx.update(|cx| {
        let state = state.clone();
        gpui_kit::open_window(Default::default(), cx, |_, cx| {
            cx.new(|_| Tall {
                state,
                width: px(200.),
            })
        })
        .unwrap()
    });
    cx.run_until_parked();
    let heights = state.item_heights();
    assert_eq!(heights[0], Some(px(40.)));
    assert_eq!(heights[19], Some(px(300.)));
    assert_eq!(
        state.max_offset_for_scrollbar().y,
        px(40.) * 3. + px(300.) * 17. - px(100.)
    );
    cx.update(|cx| {
        tall.update(cx, |tall, cx| {
            tall.width = px(160.);
            cx.notify();
        })
    });
    cx.run_until_parked();
    assert_eq!(state.item_heights()[19], Some(px(300.)));
}

struct Kept;
struct Plain;
struct Ticker;

impl gpui_kit::Render for Kept {
    fn render(
        &mut self,
        _: &mut gpui_kit::Window,
        _: &mut gpui_kit::Context<Self>,
    ) -> impl gpui_kit::IntoElement {
        use gpui_kit::Styled;
        gpui_kit::div().size_full()
    }
}

impl gpui_kit::Render for Plain {
    fn render(
        &mut self,
        _: &mut gpui_kit::Window,
        _: &mut gpui_kit::Context<Self>,
    ) -> impl gpui_kit::IntoElement {
        use gpui_kit::Styled;
        gpui_kit::div().size_full()
    }
}

impl gpui_kit::Render for Ticker {
    fn render(
        &mut self,
        _: &mut gpui_kit::Window,
        _: &mut gpui_kit::Context<Self>,
    ) -> impl gpui_kit::IntoElement {
        use gpui_kit::Styled;
        gpui_kit::div().size_full()
    }
}

struct Middle {
    kept: gpui_kit::Entity<Kept>,
    plain: gpui_kit::Entity<Plain>,
    ticker: gpui_kit::Entity<Ticker>,
}

fn filled() -> gpui_kit::StyleRefinement {
    use gpui_kit::Styled;
    let mut fill = gpui_kit::div().w(gpui_kit::px(40.)).h(gpui_kit::px(40.));
    fill.style().clone()
}

impl gpui_kit::Render for Middle {
    fn render(
        &mut self,
        _: &mut gpui_kit::Window,
        _: &mut gpui_kit::Context<Self>,
    ) -> impl gpui_kit::IntoElement {
        use gpui_kit::ParentElement;
        gpui_kit::div()
            .child(self.kept.clone().cached(filled()).keep_when_outer_redraws())
            .child(self.plain.clone().cached(filled()))
            .child(self.ticker.clone().cached(filled()))
    }
}

struct Top {
    middle: gpui_kit::Entity<Middle>,
}

impl gpui_kit::Render for Top {
    fn render(
        &mut self,
        _: &mut gpui_kit::Window,
        _: &mut gpui_kit::Context<Self>,
    ) -> impl gpui_kit::IntoElement {
        use gpui_kit::{ParentElement, Styled};
        gpui_kit::div()
            .size_full()
            .child(self.middle.clone().cached(filled()))
    }
}

#[gpui_kit::test]
fn a_kept_view_keeps_its_frame_when_the_view_around_it_draws_again(
    cx: &mut gpui_kit::TestAppContext,
) {
    use gpui_kit::{AppContext, VisualTestContext};
    let (window, top) = cx.update(|cx| {
        gpui_kit::open_window(Default::default(), cx, |_, cx| {
            let middle = cx.new(|cx| Middle {
                kept: cx.new(|_| Kept),
                plain: cx.new(|_| Plain),
                ticker: cx.new(|_| Ticker),
            });
            cx.new(|_| Top { middle })
        })
        .unwrap()
    });
    cx.run_until_parked();
    let (middle, kept, ticker) = cx.update(|cx| {
        let middle = top.read(cx).middle.clone();
        let (kept, ticker) = {
            let m = middle.read(cx);
            (m.kept.clone(), m.ticker.clone())
        };
        (middle, kept, ticker)
    });
    let mut drawn = Vec::new();
    for _ in 0..3 {
        cx.update(|cx| ticker.update(cx, |_, cx| cx.notify()));
        cx.simulate_window_frame(window);
        let mut v = VisualTestContext::from_window(window, cx);
        drawn.push(v.update(|window, _| {
            let mut names: Vec<&str> = window
                .drawn_views()
                .into_iter()
                .map(|(_, name)| name.rsplit("::").next().unwrap_or(name))
                .collect();
            names.sort();
            names
        }));
    }
    assert_eq!(drawn[2], ["Middle", "Plain", "Root", "Ticker", "Top"]);
    let mut v = VisualTestContext::from_window(window, cx);
    let path = v.update(|window, _| window.view_path(kept.entity_id()));
    assert_eq!(
        path[..3],
        [kept.entity_id(), middle.entity_id(), top.entity_id()]
    );
}

#[derive(Clone)]
struct Carried;

struct Lifted;

impl gpui_kit::Render for Lifted {
    fn render(
        &mut self,
        _: &mut gpui_kit::Window,
        _: &mut gpui_kit::Context<Self>,
    ) -> impl gpui_kit::IntoElement {
        gpui_kit::div()
    }
}

struct Spot {
    drawn: usize,
}

impl gpui_kit::Render for Spot {
    fn render(
        &mut self,
        _: &mut gpui_kit::Window,
        _: &mut gpui_kit::Context<Self>,
    ) -> impl gpui_kit::IntoElement {
        use gpui_kit::{InteractiveElement, Styled};
        self.drawn += 1;
        gpui_kit::div()
            .id("spot")
            .size_full()
            .bg(gpui_kit::rgb(0x0000ff))
            .drag_over::<Carried>(|style, _, _, _| style.bg(gpui_kit::rgb(0xff0000)))
    }
}

struct Spots {
    spots: [gpui_kit::Entity<Spot>; 2],
}

impl gpui_kit::Render for Spots {
    fn render(
        &mut self,
        _: &mut gpui_kit::Window,
        _: &mut gpui_kit::Context<Self>,
    ) -> impl gpui_kit::IntoElement {
        use gpui_kit::{
            AppContext, InteractiveElement, ParentElement, StatefulInteractiveElement, Styled,
        };
        gpui_kit::div()
            .size_full()
            .flex()
            .child(
                gpui_kit::div()
                    .id("grip")
                    .w(gpui_kit::px(40.))
                    .h(gpui_kit::px(40.))
                    .on_drag(Carried, |_, _, _, cx| cx.new(|_| Lifted)),
            )
            .children(self.spots.iter().map(|spot| spot.clone().cached(filled())))
    }
}

#[gpui_kit::test]
fn a_still_drag_redraws_only_the_views_it_enters_and_leaves(cx: &mut gpui_kit::TestAppContext) {
    use gpui_kit::{point, px, AppContext, Modifiers, MouseButton, VisualTestContext};
    let (window, top) = cx.update(|cx| {
        gpui_kit::open_window(Default::default(), cx, |_, cx| {
            let spots = [cx.new(|_| Spot { drawn: 0 }), cx.new(|_| Spot { drawn: 0 })];
            cx.new(|_| Spots { spots })
        })
        .unwrap()
    });
    cx.run_until_parked();
    let spots = cx.update(|cx| top.read(cx).spots.clone());
    let drawn = |cx: &mut gpui_kit::TestAppContext| {
        cx.update(|cx| [spots[0].read(cx).drawn, spots[1].read(cx).drawn])
    };
    let red = gpui_kit::Background::from(gpui_kit::rgb(0xff0000));
    let lit = |cx: &mut gpui_kit::TestAppContext| {
        let mut v = VisualTestContext::from_window(window, cx);
        v.update(|window, _| {
            let mut xs: Vec<f32> = window
                .painted_quads()
                .into_iter()
                .filter(|q| q.background == red)
                .map(|q| q.bounds.origin.x.0 / window.scale_factor())
                .collect();
            xs.sort_by(f32::total_cmp);
            xs
        })
    };
    let first = point(px(60.), px(20.));
    let second = point(px(100.), px(20.));
    let mut v = VisualTestContext::from_window(window, cx);
    v.simulate_mouse_down(
        point(px(20.), px(20.)),
        MouseButton::Left,
        Modifiers::default(),
    );
    v.simulate_mouse_move(
        point(px(30.), px(30.)),
        MouseButton::Left,
        Modifiers::default(),
    );
    v.run_until_parked();
    v.update(|_, cx| cx.hold_drag_still());
    v.simulate_mouse_move(first, MouseButton::Left, Modifiers::default());
    v.run_until_parked();
    let entered = drawn(cx);
    assert_eq!(lit(cx), [40.]);

    let mut v = VisualTestContext::from_window(window, cx);
    for n in 1..=4 {
        v.simulate_mouse_move(
            first + point(px(n as f32), px(0.)),
            MouseButton::Left,
            Modifiers::default(),
        );
        v.run_until_parked();
    }
    assert_eq!(drawn(cx), entered);

    let mut v = VisualTestContext::from_window(window, cx);
    v.simulate_mouse_move(second, MouseButton::Left, Modifiers::default());
    v.run_until_parked();
    assert_eq!(drawn(cx), [entered[0] + 1, entered[1] + 1]);
    assert_eq!(lit(cx), [80.]);
}

struct Reached;

impl gpui_kit::Render for Reached {
    fn render(
        &mut self,
        _: &mut gpui_kit::Window,
        _: &mut gpui_kit::Context<Self>,
    ) -> impl gpui_kit::IntoElement {
        use gpui_kit::{div, px, rgb, svg, ParentElement, Styled, TextHalo};
        let haloed = |color: u32, solid: f32, blur: f32| {
            div()
                .text_halo(TextHalo {
                    color: rgb(color).into(),
                    solid,
                    blur,
                })
                .child(
                    svg()
                        .data(STAR)
                        .size(px(24.))
                        .flex_none()
                        .text_color(rgb(0x3e63dd)),
                )
        };
        div()
            .size_full()
            .flex()
            .gap_4()
            .p(px(60.))
            .child(haloed(0xffffff, 1., 0.))
            .child(haloed(0x000000, 3., 4.))
            .child(haloed(0xff0000, 1.5, 1.5))
            .child(haloed(0x00ff00, 1.5, 1.51))
    }
}

#[gpui_kit::test]
fn a_halo_reaches_as_far_as_its_solid_part_and_blur(cx: &mut gpui_kit::TestAppContext) {
    use gpui_kit::test::TestWindowExt;
    use gpui_kit::{rgb, AppContext, Hsla, VisualTestContext};
    let (window, _) = cx.update(|cx| {
        gpui_kit::open_window(Default::default(), cx, |_, cx| cx.new(|_| Reached)).unwrap()
    });
    cx.run_until_parked();
    for scale in [1., 1.25, 1.5, 1.75, 2.] {
        cx.simulate_window_scale(window, scale);
        cx.run_until_parked();
        let mut v = VisualTestContext::from_window(window, cx);
        let sprites = v.update(|window, cx| {
            window.render_frame(cx);
            window.painted_sprites()
        });
        let width = |color: u32| {
            let color: Hsla = rgb(color).into();
            sprites
                .iter()
                .find(|s| s.color == color)
                .map(|s| s.bounds.size.width.0 / scale)
                .unwrap_or_else(|| panic!("{scale} {color:?}"))
        };
        let icon = width(0x3e63dd);
        assert!((width(0xffffff) - icon - 2.).abs() <= 1., "{scale}");
        assert!((width(0x000000) - icon - 14.).abs() <= 1., "{scale}");
    }
}

#[gpui_kit::test]
fn halos_that_reach_almost_as_far_share_a_shape_and_sit_the_same_around_their_icons(
    cx: &mut gpui_kit::TestAppContext,
) {
    use gpui_kit::test::TestWindowExt;
    use gpui_kit::{rgb, AppContext, Hsla, VisualTestContext};
    let (window, _) = cx.update(|cx| {
        gpui_kit::open_window(Default::default(), cx, |_, cx| cx.new(|_| Reached)).unwrap()
    });
    cx.run_until_parked();
    for scale in [1., 1.25, 1.5, 1.75, 2.] {
        cx.simulate_window_scale(window, scale);
        cx.run_until_parked();
        let mut v = VisualTestContext::from_window(window, cx);
        let sprites = v.update(|window, cx| {
            window.render_frame(cx);
            window.painted_sprites()
        });
        let icons: Vec<_> = sprites
            .iter()
            .filter(|s| s.color == Hsla::from(rgb(0x3e63dd)))
            .collect();
        let offset = |color: u32, icon: &gpui_kit::MonochromeSprite| {
            let halo = sprites
                .iter()
                .find(|s| s.color == Hsla::from(rgb(color)))
                .unwrap_or_else(|| panic!("{scale} {color:x}"));
            (halo.bounds.origin - icon.bounds.origin, halo.bounds.size)
        };
        assert_eq!(
            offset(0xff0000, icons[2]),
            offset(0x00ff00, icons[3]),
            "{scale}"
        );
    }
}

struct Inked;

impl gpui_kit::Render for Inked {
    fn render(
        &mut self,
        _: &mut gpui_kit::Window,
        _: &mut gpui_kit::Context<Self>,
    ) -> impl gpui_kit::IntoElement {
        use gpui_kit::{div, px, rgb, svg, ParentElement, Styled};
        div()
            .size_full()
            .p(px(40.))
            .flex()
            .gap(px(8.))
            .child(svg().data(STAR).size(px(24.)).text_color(rgb(0x555555)))
            .child(svg().data(STAR).size(px(24.)).text_color(rgb(0xaaaaaa)))
            .child(svg().data(STAR).size(px(24.)).text_color(rgb(0x3e63dd)))
            .child(
                div()
                    .bg(rgb(0xffffff))
                    .child(svg().data(STAR).size(px(24.)).text_color(rgb(0x555555))),
            )
    }
}

struct InkHolder {
    inked: gpui_kit::Entity<Inked>,
    ink: Option<u32>,
}

impl gpui_kit::Render for InkHolder {
    fn render(
        &mut self,
        _: &mut gpui_kit::Window,
        _: &mut gpui_kit::Context<Self>,
    ) -> impl gpui_kit::IntoElement {
        use gpui_kit::{rgb, ParentElement, Styled, TextInk};
        let mut style = gpui_kit::StyleRefinement::default();
        style.size.width = Some(gpui_kit::relative(1.).into());
        style.size.height = Some(gpui_kit::relative(1.).into());
        let holder = gpui_kit::div().size_full();
        let holder = match self.ink {
            Some(color) => holder.text_ink(TextInk {
                color: rgb(color).into(),
                ground: rgb(0xffffff).into(),
                text: rgb(0x555555).into(),
            }),
            None => holder,
        };
        holder.child(gpui_kit::AnyView::from(self.inked.clone()).cached(style))
    }
}

#[gpui_kit::test]
fn an_ink_paints_the_gray_icons_around_a_reused_view_and_keeps_colored_and_covered_ones(
    cx: &mut gpui_kit::TestAppContext,
) {
    use gpui_kit::{rgb, AppContext, Hsla, VisualTestContext};
    let (window, holder) = cx.update(|cx| {
        gpui_kit::open_window(Default::default(), cx, |_, cx| {
            let inked = cx.new(|_| Inked);
            cx.new(|_| InkHolder { inked, ink: None })
        })
        .unwrap()
    });
    cx.run_until_parked();
    let color = |hex: u32| Hsla::from(rgb(hex));
    for ink in [None, Some(0xffffff), Some(0x000000), None] {
        cx.update(|cx| {
            holder.update(cx, |holder, cx| {
                holder.ink = ink;
                cx.notify();
            })
        });
        cx.simulate_window_frame(window);
        cx.run_until_parked();
        cx.simulate_window_frame(window);
        let mut v = VisualTestContext::from_window(window, cx);
        let colors: Vec<Hsla> = v.update(|window, _| {
            window
                .painted_sprites()
                .into_iter()
                .map(|sprite| sprite.color)
                .collect()
        });
        assert_eq!(colors.len(), 4, "{ink:?}");
        match ink {
            None => assert_eq!(
                colors,
                [0x555555, 0xaaaaaa, 0x3e63dd, 0x555555].map(color),
                "{ink:?}"
            ),
            Some(hex) => {
                assert_eq!(colors[0], color(hex), "{ink:?}");
                assert_eq!(colors[1].alpha(1.), color(hex), "{ink:?}");
                assert!(
                    colors[1].a > gpui_kit::TextInk::FAINT && colors[1].a < 1.,
                    "{ink:?} {}",
                    colors[1].a
                );
                assert_eq!(colors[2..], [0x3e63dd, 0x555555].map(color), "{ink:?}");
            }
        }
    }
}

struct Faces {
    turn: usize,
    menu: bool,
}

impl gpui_kit::Render for Faces {
    fn render(
        &mut self,
        _: &mut gpui_kit::Window,
        _: &mut gpui_kit::Context<Self>,
    ) -> impl gpui_kit::IntoElement {
        use gpui_kit::{canvas, div, point, px, rgb, size, Bounds, ParentElement, Styled};
        use gpui_kit::{Corners, Easing, RenderImage, TimedTransformation, Transformation};
        let face = |x: f32, y: f32| {
            let image = std::sync::Arc::new(RenderImage::new(vec![image::Frame::new(
                image::RgbaImage::from_pixel(8, 8, image::Rgba([40, 80, 120, 255])),
            )]));
            canvas(
                |_, _, _| {},
                move |_, _, window, _| {
                    let at = |y: f32| Transformation::translate(point(px(0.), px(y)));
                    let motion = TimedTransformation::new(std::time::Duration::from_millis(1400))
                        .from(at(4.))
                        .to(at(-4.))
                        .with_easing(Easing::Linear)
                        .alternate();
                    let bounds = Bounds::new(point(px(x), px(y)), size(px(32.), px(32.)));
                    window.with_image_motion(Some(motion), |window| {
                        window
                            .paint_image(bounds, bounds, Corners::default(), image, 0, false)
                            .unwrap()
                    });
                },
            )
            .absolute()
            .size_full()
        };
        div()
            .size_full()
            .child(self.turn.to_string())
            .child(face(40., 60.))
            .child(face(400., 300.))
            .children(self.menu.then(|| {
                div()
                    .absolute()
                    .left(px(30.))
                    .top(px(50.))
                    .size(px(120.))
                    .bg(rgb(0x3e63dd))
            }))
    }
}

fn holds(part: gpui_kit::Bounds<gpui_kit::DevicePixels>, sprite: [f32; 4]) -> bool {
    part.left().0 as f32 <= sprite[0]
        && part.top().0 as f32 <= sprite[1]
        && part.right().0 as f32 >= sprite[2]
        && part.bottom().0 as f32 >= sprite[3]
}

fn edges(bounds: gpui_kit::Bounds<gpui_kit::ScaledPixels>) -> [f32; 4] {
    [
        bounds.left().as_f32(),
        bounds.top().as_f32(),
        bounds.right().as_f32(),
        bounds.bottom().as_f32(),
    ]
}

#[gpui_kit::test]
fn moving_icons_redraw_where_they_were_and_are_at_every_scale(cx: &mut gpui_kit::TestAppContext) {
    use gpui_kit::{AppContext, Redraw, Shown, VisualTestContext};
    let (window, faces) = cx.update(|cx| {
        gpui_kit::open_window(Default::default(), cx, |_, cx| {
            cx.new(|_| Faces {
                turn: 0,
                menu: false,
            })
        })
        .unwrap()
    });
    cx.run_until_parked();
    let mut shown = Shown::default();
    for (scale, menu) in [(1., false), (1.25, false), (1.5, true), (2., true)] {
        cx.simulate_window_scale(window, scale);
        cx.update(|cx| {
            faces.update(cx, |faces, cx| {
                faces.menu = menu;
                cx.notify();
            })
        });
        cx.run_until_parked();
        cx.simulate_window_frame(window);
        let mut v = VisualTestContext::from_window(window, cx);
        let first = v.update(|window, _| window.redraw_over(&mut shown).0);
        assert_eq!(first, Redraw::All, "{scale}");
        let still = v.update(|window, _| window.redraw_over(&mut shown).0);
        assert_eq!(still, Redraw::Parts(Vec::new()), "{scale}");
        for step in 0..20 {
            let before = v.update(|window, _| window.animated_bounds());
            cx.executor()
                .advance_clock(std::time::Duration::from_millis(130));
            let (after, redraw) = v.update(|window, cx| {
                window.advance_animations(cx);
                (window.animated_bounds(), window.redraw_over(&mut shown).0)
            });
            let Redraw::Parts(parts) = redraw else {
                panic!("{scale} {step}: {redraw:?}");
            };
            assert_eq!(parts.len(), 2, "{scale} {step}: {parts:?}");
            for sprite in before.iter().chain(&after) {
                let sprite = edges(*sprite);
                assert!(
                    parts.iter().any(|part| holds(*part, sprite)),
                    "{scale} {step}: {sprite:?} {parts:?}"
                );
            }
            for part in &parts {
                let side = (48. * scale) as i32;
                assert!(
                    part.size.width.0 <= side && part.size.height.0 <= side,
                    "{scale} {step}: {part:?}"
                );
            }
        }
    }
}

#[gpui_kit::test]
fn a_drawn_or_resized_window_redraws_everything(cx: &mut gpui_kit::TestAppContext) {
    use gpui_kit::{px, redraw_counts, size, AppContext, Redraw, Shown, VisualTestContext};
    let before = redraw_counts();
    let (window, faces) = cx.update(|cx| {
        gpui_kit::open_window(Default::default(), cx, |_, cx| {
            cx.new(|_| Faces {
                turn: 0,
                menu: false,
            })
        })
        .unwrap()
    });
    cx.run_until_parked();
    let mut v = VisualTestContext::from_window(window, cx);
    let mut shown = Shown::default();
    let mut redraw = |v: &mut VisualTestContext| v.update(|w, _| w.redraw_over(&mut shown).0);
    assert_eq!(redraw(&mut v), Redraw::All);
    cx.update(|cx| {
        faces.update(cx, |faces, cx| {
            faces.turn += 1;
            cx.notify();
        })
    });
    cx.simulate_window_frame(window);
    assert_eq!(redraw(&mut v), Redraw::All);
    v.simulate_resize(size(px(700.), px(500.)));
    cx.simulate_window_frame(window);
    assert_eq!(redraw(&mut v), Redraw::All);
    assert_eq!(redraw(&mut v), Redraw::Parts(Vec::new()));
    shown.forget();
    assert_eq!(v.update(|w, _| w.redraw_over(&mut shown).0), Redraw::All);
    let counted = redraw_counts();
    assert!(counted.full - before.full >= 4);
    assert!(counted.partial - before.partial >= 1);
}

struct Crowd;

impl gpui_kit::Render for Crowd {
    fn render(
        &mut self,
        _: &mut gpui_kit::Window,
        _: &mut gpui_kit::Context<Self>,
    ) -> impl gpui_kit::IntoElement {
        use gpui_kit::{canvas, div, point, px, size, Bounds, ParentElement, Styled};
        use gpui_kit::{Corners, RenderImage, TimedTransformation, Transformation};
        let face = |x: f32, y: f32| {
            let image = std::sync::Arc::new(RenderImage::new(vec![image::Frame::new(
                image::RgbaImage::from_pixel(8, 8, image::Rgba([40, 80, 120, 255])),
            )]));
            canvas(
                |_, _, _| {},
                move |_, _, window, _| {
                    let at = |y: f32| Transformation::translate(point(px(0.), px(y)));
                    let motion = TimedTransformation::new(std::time::Duration::from_millis(1400))
                        .from(at(4.))
                        .to(at(-4.))
                        .alternate();
                    let bounds = Bounds::new(point(px(x), px(y)), size(px(16.), px(16.)));
                    window.with_image_motion(Some(motion), |window| {
                        window
                            .paint_image(bounds, bounds, Corners::default(), image, 0, false)
                            .unwrap()
                    });
                },
            )
            .absolute()
            .size_full()
        };
        div().size_full().children((0..6).flat_map(|n| {
            [
                face(20. + 40. * n as f32, 20.),
                face(20. + 40. * n as f32, 400.),
            ]
        }))
    }
}

#[gpui_kit::test]
fn many_moving_icons_apart_redraw_a_small_part_of_the_window(cx: &mut gpui_kit::TestAppContext) {
    use gpui_kit::{AppContext, Redraw, Shown, VisualTestContext};
    let (window, _) = cx.update(|cx| {
        gpui_kit::open_window(Default::default(), cx, |_, cx| cx.new(|_| Crowd)).unwrap()
    });
    cx.run_until_parked();
    cx.simulate_window_frame(window);
    let mut shown = Shown::default();
    let mut v = VisualTestContext::from_window(window, cx);
    v.update(|window, _| window.redraw_over(&mut shown).0);
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(300));
    let redraw = v.update(|window, cx| {
        window.advance_animations(cx);
        window.redraw_over(&mut shown).0
    });
    let Redraw::Parts(parts) = redraw else {
        panic!("{redraw:?}");
    };
    assert!(parts.len() <= 8, "{parts:?}");
    let scale = v.update(|window, _| window.scale_factor());
    let drawn: i32 = parts
        .iter()
        .map(|part| part.size.width.0 * part.size.height.0)
        .sum();
    assert!((drawn as f32) < 240. * 60. * scale * scale, "{parts:?}");
}
