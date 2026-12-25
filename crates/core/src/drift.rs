use crate::bots::{Effect, Tuning};

pub struct Strength {
    pub tint: f32,
    pub fade: f32,
    pub lines_base: f32,
    pub lines: f32,
    pub veil: f32,
}

pub const PLAIN: Strength = Strength {
    tint: 0.09,
    fade: 0.22,
    lines_base: 0.05,
    lines: 0.14,
    veil: 0.62,
};

pub const VIVID: Strength = Strength {
    tint: 0.35,
    fade: 0.6,
    lines_base: 0.2,
    lines: 0.4,
    veil: 0.3,
};

pub const LINE_WIDTH: f32 = 1.5;
pub const LINE_GAP: f32 = 10.;
pub const DOWN: f32 = 180.;

const STAR: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path d="M12 0C12.9 7.6 16.4 11.1 24 12C16.4 12.9 12.9 16.4 12 24C11.1 16.4 7.6 12.9 0 12C7.6 11.1 11.1 7.6 12 0Z" fill="currentColor"/></svg>"#;
const DOT: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><circle cx="12" cy="12" r="12" fill="currentColor"/></svg>"#;
const RAYS: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="-50 -50 100 100"><g fill="currentColor"><path d="M0 0L-4.2 -50H4.2Z"/><path d="M0 0L-4.2 -50H4.2Z" transform="rotate(30)"/><path d="M0 0L-4.2 -50H4.2Z" transform="rotate(60)"/><path d="M0 0L-4.2 -50H4.2Z" transform="rotate(90)"/><path d="M0 0L-4.2 -50H4.2Z" transform="rotate(120)"/><path d="M0 0L-4.2 -50H4.2Z" transform="rotate(150)"/><path d="M0 0L-4.2 -50H4.2Z" transform="rotate(180)"/><path d="M0 0L-4.2 -50H4.2Z" transform="rotate(210)"/><path d="M0 0L-4.2 -50H4.2Z" transform="rotate(240)"/><path d="M0 0L-4.2 -50H4.2Z" transform="rotate(270)"/><path d="M0 0L-4.2 -50H4.2Z" transform="rotate(300)"/><path d="M0 0L-4.2 -50H4.2Z" transform="rotate(330)"/></g></svg>"#;

pub fn svg(name: &str) -> Option<&'static str> {
    match name {
        "star" => Some(STAR),
        "dot" => Some(DOT),
        "rays" => Some(RAYS),
        _ => None,
    }
}

pub fn strength(vivid: bool) -> &'static Strength {
    if vivid {
        &VIVID
    } else {
        &PLAIN
    }
}

pub fn toward(angle: f32) -> (f32, f32) {
    let turn = angle.to_radians();
    (turn.sin(), -turn.cos())
}

pub struct Defaults {
    count: u32,
    size: (f32, f32),
    alpha: f32,
    pub shape: &'static str,
    period: (f32, f32),
}

pub fn defaults(effect: Effect, vivid: bool) -> Defaults {
    match effect {
        Effect::Sparkle => Defaults {
            count: 14,
            size: (12., 24.),
            alpha: 0.95,
            shape: "star",
            period: (1.5, 2.9),
        },
        Effect::Float => Defaults {
            count: 5,
            size: (140., 240.),
            alpha: if vivid { 0.3 } else { 0.14 },
            shape: "dot",
            period: (7., 11.),
        },
        Effect::Spin => Defaults {
            count: 1,
            size: (900., 900.),
            alpha: if vivid { 0.22 } else { 0.08 },
            shape: "rays",
            period: (60., 60.),
        },
        Effect::Fall => Defaults {
            count: 40,
            size: (6., 14.),
            alpha: if vivid { 0.8 } else { 0.4 },
            shape: "dot",
            period: (5., 9.),
        },
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Mote {
    pub x: f32,
    pub y: f32,
    pub size: f32,
    pub period: f32,
    pub alpha: f32,
    pub turn: f32,
    pub dx: f32,
    pub dy: f32,
}

impl Mote {
    pub fn is_still(&self) -> bool {
        self.period == 0.
    }
}

fn unit(seed: u32, index: u32, salt: u32) -> f32 {
    let mut z = ((seed as u64) << 40) ^ ((index as u64) << 8) ^ salt as u64;
    z = z.wrapping_add(0x9e37_79b9_7f4a_7c15);
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^= z >> 31;
    (z >> 40) as f32 / (1u64 << 24) as f32
}

fn entry((dx, dy): (f32, f32), along: f32) -> (f32, f32) {
    if dy.abs() >= dx.abs() {
        (along, if dy >= 0. { 0. } else { 1. })
    } else {
        (if dx >= 0. { 0. } else { 1. }, along)
    }
}

pub fn motes(effect: Effect, tuning: &Tuning, vivid: bool, layer: u32) -> Vec<Mote> {
    let d = defaults(effect, vivid);
    let seed = tuning.seed.unwrap_or(layer);
    let speed = tuning.speed.unwrap_or(1.);
    let flow = {
        let (dx, dy) = toward(tuning.angle.unwrap_or(DOWN));
        if speed < 0. {
            (-dx, -dy)
        } else {
            (dx, dy)
        }
    };
    (0..tuning.count.unwrap_or(d.count))
        .map(|i| {
            let r = |salt| unit(seed, i, salt);
            let (low, high) = tuning.size.unwrap_or(d.size);
            let (x, y) = match (effect, tuning.count) {
                (Effect::Spin, None) => (0.5, 0.35),
                (Effect::Fall, _) => entry(flow, r(1)),
                _ => (r(1), r(2)),
            };
            let (dx, dy) = match effect {
                Effect::Float => {
                    let (dx, dy) = toward(tuning.angle.unwrap_or(if i.is_multiple_of(2) {
                        45.
                    } else {
                        315.
                    }));
                    let reach = 40. + 30. * r(4);
                    (dx * reach, dy * reach)
                }
                Effect::Fall => flow,
                Effect::Sparkle | Effect::Spin => (0., 0.),
            };
            Mote {
                x,
                y,
                size: (low + (high - low) * r(0)).max(0.),
                period: if speed == 0. {
                    0.
                } else {
                    (d.period.0 + (d.period.1 - d.period.0) * r(3)) / speed
                },
                alpha: tuning.alpha.unwrap_or(d.alpha),
                turn: tuning.angle.unwrap_or(0.).to_radians(),
                dx,
                dy,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_moving_shape_is_an_svg() {
        for name in crate::bots::BUILT_IN_SHAPES {
            let svg = svg(name).unwrap();
            assert!(svg.starts_with("<svg") && svg.ends_with("</svg>"), "{name}");
        }
    }

    #[test]
    fn effects_scatter_the_same_shapes_every_time() {
        let plain = Tuning::default();
        for effect in Effect::ALL {
            let made = motes(effect, &plain, false, 0);
            assert_eq!(made.len() as u32, defaults(effect, false).count);
            assert_eq!(made, motes(effect, &plain, false, 0));
            assert!(made.iter().all(|m| m.period > 0. && m.size > 0.));
        }
        let fall = motes(Effect::Fall, &plain, false, 0);
        assert!(fall.iter().all(|m| m.y == 0. && m.dy > 0.99));
        let spin = motes(Effect::Spin, &plain, true, 0)[0];
        assert_eq!((spin.x, spin.y, spin.alpha), (0.5, 0.35, 0.22));
        let still = Tuning {
            speed: Some(0.),
            count: Some(3),
            ..Tuning::default()
        };
        let still = motes(Effect::Float, &still, false, 0);
        assert_eq!(still.len(), 3);
        assert!(still.iter().all(Mote::is_still));
    }

    #[test]
    fn the_seeded_scatter_is_fixed() {
        assert_eq!(unit(0, 0, 0), 14_819_496. / 16_777_216.);
        assert_eq!(unit(1, 2, 3), 16_136_577. / 16_777_216.);
    }

    #[test]
    fn stopped_falling_shapes_still_enter_from_the_top() {
        let still = Tuning {
            speed: Some(0.),
            ..Tuning::default()
        };
        let fall = motes(Effect::Fall, &still, false, 0);
        assert!(fall.iter().all(|m| m.y == 0.));
    }
}
