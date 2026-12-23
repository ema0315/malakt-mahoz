use std::collections::HashMap;

use malakt_core::bots::AiBot;
use malakt_core::{glyph, icon, palette, Store};
use ratatui::style::{Color, Style};
use ratatui::text::{Line, Span};

type Rgb = [f32; 3];

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub enum Grain {
    Half,
    Quarter,
    Sixth,
}

impl Grain {
    pub const ALL: [Grain; 3] = [Grain::Half, Grain::Quarter, Grain::Sixth];

    pub fn split(self) -> (usize, usize) {
        match self {
            Grain::Half => (1, 2),
            Grain::Quarter => (2, 2),
            Grain::Sixth => (2, 3),
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Grain::Half => "1 文字に 1x2",
            Grain::Quarter => "1 文字に 2x2",
            Grain::Sixth => "1 文字に 2x3",
        }
    }

    pub fn of(code: &str) -> Option<Self> {
        match code {
            "none" => None,
            _ => Some(
                Self::ALL
                    .into_iter()
                    .find(|grain| grain.code() == code)
                    .unwrap_or(Grain::Sixth),
            ),
        }
    }

    pub fn code(self) -> &'static str {
        match self {
            Grain::Half => "1x2",
            Grain::Quarter => "2x2",
            Grain::Sixth => "2x3",
        }
    }

    fn letter(self, lit: usize) -> char {
        match self {
            Grain::Half => [' ', '▀', '▄', '█'][lit],
            Grain::Quarter => [
                ' ', '▘', '▝', '▀', '▖', '▌', '▞', '▛', '▗', '▚', '▐', '▜', '▄', '▙', '▟', '█',
            ][lit],
            Grain::Sixth => match lit {
                0 => ' ',
                21 => '▌',
                42 => '▐',
                63 => '█',
                _ => {
                    let skipped = usize::from(lit > 21) + usize::from(lit > 42) + 1;
                    char::from_u32(0x1fb00 + (lit - skipped) as u32).unwrap_or('█')
                }
            },
        }
    }
}

#[derive(Clone)]
pub struct Picture(image::RgbaImage);

impl Picture {
    pub fn of(store: &Store, name: &str, tint: &str) -> Option<Self> {
        let bytes = if icon::is_custom(name) {
            store.custom_icon(name).ok()??
        } else {
            let svg = String::from_utf8(glyph::drawing(name)?).ok()?;
            svg.replacen(
                "fill=\"none\"",
                &format!("fill=\"{tint}\" fill-opacity=\"0.35\""),
                1,
            )
            .replace("currentColor", tint)
            .replace("stroke-width=\"2\"", "stroke-width=\"2.5\"")
            .into_bytes()
        };
        let png = malakt_ai::picture::shrink_to(&bytes, 96).ok()?;
        let drawn = image::load_from_memory(&png).ok()?.into_rgba8();
        Some(Self(trimmed(&drawn)))
    }

    fn average(&self, x: [f32; 2], y: [f32; 2], ground: Rgb) -> Rgb {
        if x[1] <= 0. || y[1] <= 0. || x[0] >= 1. || y[0] >= 1. {
            return ground;
        }
        let (w, h) = (self.0.width() as f32, self.0.height() as f32);
        let mut sum = [0.; 3];
        let mut count = 0.;
        for py in (y[0] * h) as u32..((y[1] * h).ceil() as u32).min(self.0.height()) {
            for px in (x[0] * w) as u32..((x[1] * w).ceil() as u32).min(self.0.width()) {
                let dot = self.0.get_pixel(px, py).0;
                let alpha = f32::from(dot[3]) / 255.;
                for c in 0..3 {
                    sum[c] += f32::from(dot[c]) * alpha + ground[c] * (1. - alpha);
                }
                count += 1.;
            }
        }
        sum.map(|v| v / f32::max(count, 1.))
    }

    pub fn lines(
        &self,
        cols: usize,
        rows: usize,
        grain: Grain,
        ground: Color,
        tall: f32,
    ) -> Vec<Line<'static>> {
        let Color::Rgb(r, g, b) = ground else {
            return Vec::new();
        };
        let ground = [r, g, b].map(f32::from);
        let (across, down) = grain.split();
        let side = (cols as f32).min(rows as f32 * tall);
        let wide = (side * across as f32).round().max(1.);
        let high = (side * down as f32 / tall).round().max(1.);
        let left = (((cols * across) as f32 - wide) / 2.).floor();
        let top = (((rows * down) as f32 - high) / 2.).floor();
        (0..rows)
            .map(|row| {
                (0..cols)
                    .map(|col| {
                        let dots: Vec<Rgb> = (0..across * down)
                            .map(|n| {
                                let x = (col * across + n % across) as f32 - left;
                                let y = (row * down + n / across) as f32 - top;
                                self.average(
                                    [x / wide, (x + 1.) / wide],
                                    [y / high, (y + 1.) / high],
                                    ground,
                                )
                            })
                            .collect();
                        let (lit, front, back) = two_colors(&dots);
                        Span::styled(
                            grain.letter(lit).to_string(),
                            Style::new().fg(color(front)).bg(color(back)),
                        )
                    })
                    .collect::<Vec<_>>()
                    .into()
            })
            .collect()
    }
}

fn trimmed(image: &image::RgbaImage) -> image::RgbaImage {
    let seen: Vec<(u32, u32)> = image
        .enumerate_pixels()
        .filter(|(_, _, p)| p.0[3] > 24)
        .map(|(x, y, _)| (x, y))
        .collect();
    let ends = |v: &dyn Fn(&(u32, u32)) -> u32| {
        let low = seen.iter().map(v).min()?;
        Some((low, seen.iter().map(v).max()? + 1))
    };
    let (Some((left, right)), Some((top, bottom))) = (ends(&|p| p.0), ends(&|p| p.1)) else {
        return image.clone();
    };
    let side = (right - left).max(bottom - top);
    let mut out = image::RgbaImage::new(side, side);
    let part = image::imageops::crop_imm(image, left, top, right - left, bottom - top).to_image();
    image::imageops::overlay(
        &mut out,
        &part,
        i64::from((side - (right - left)) / 2),
        i64::from((side - (bottom - top)) / 2),
    );
    out
}

fn color(rgb: Rgb) -> Color {
    let [r, g, b] = rgb.map(|v| v.round() as u8);
    Color::Rgb(r, g, b)
}

fn two_colors(dots: &[Rgb]) -> (usize, Rgb, Rgb) {
    let side = |lit: usize, want: bool| {
        let chosen: Vec<&Rgb> = dots
            .iter()
            .enumerate()
            .filter(|(n, _)| (lit >> n & 1 == 1) == want)
            .map(|(_, dot)| dot)
            .collect();
        let count = chosen.len().max(1) as f32;
        let mean = [0, 1, 2].map(|c| chosen.iter().map(|d| d[c]).sum::<f32>() / count);
        let off: f32 = chosen
            .iter()
            .flat_map(|d| (0..3).map(move |c| (d[c] - mean[c]).powi(2)))
            .sum();
        (mean, off)
    };
    let mut best = (f32::MAX, 0, [0.; 3], [0.; 3]);
    for lit in 0..1 << (dots.len() - 1) {
        let ((front, a), (back, b)) = (side(lit, true), side(lit, false));
        if a + b < best.0 - 0.01 {
            best = (a + b, lit, front, back);
        }
    }
    (best.1, best.2, best.3)
}

pub fn tint(bot: &AiBot) -> &'static str {
    bot.color
        .as_deref()
        .and_then(palette::tint)
        .unwrap_or("#efc25c")
}

#[derive(Default)]
pub struct Album(HashMap<(String, &'static str), Option<Picture>>);

impl Album {
    pub fn load(&mut self, store: &Store, bots: &[AiBot]) {
        for bot in bots {
            let key = (bot.icon_name().to_owned(), tint(bot));
            self.0
                .entry(key)
                .or_insert_with_key(|(name, tint)| Picture::of(store, name, tint));
        }
    }

    pub fn get(&self, bot: &AiBot) -> Option<&Picture> {
        self.0
            .get(&(bot.icon_name().to_owned(), tint(bot)))?
            .as_ref()
    }
}

pub fn compare(store: &Store, names: &[String]) {
    let ground = Color::Rgb(0x1b, 0x1a, 0x1d);
    let tall = crate::wire::cell_tall();
    let sizes = [(4, 2), (6, 3), (8, 4), (12, 6)];
    let show = |line: &Line| {
        for span in &line.spans {
            if let (Some(Color::Rgb(r, g, b)), Some(Color::Rgb(x, y, z))) =
                (span.style.fg, span.style.bg)
            {
                print!("\x1b[38;2;{r};{g};{b};48;2;{x};{y};{z}m{}", span.content);
            }
        }
        print!("\x1b[0m");
    };
    for (cols, rows) in sizes {
        let wide = names.len() * (cols + 2);
        for grain in Grain::ALL {
            let head = format!("{cols}x{rows}  {}", grain.label());
            let used = Line::raw(head.as_str()).width();
            print!(" {head}{}", " ".repeat((wide + 4).saturating_sub(used)));
        }
        println!();
        let drawn = Grain::ALL.map(|grain| {
            names
                .iter()
                .filter_map(|name| {
                    let (name, tint) = name.split_once(':').unwrap_or((name, ""));
                    let tint = palette::tint(tint).unwrap_or("#efc25c");
                    Some(Picture::of(store, name, tint)?.lines(cols, rows, grain, ground, tall))
                })
                .collect::<Vec<_>>()
        });
        for row in 0..rows {
            for pictures in &drawn {
                print!(" ");
                for lines in pictures {
                    show(&lines[row]);
                    print!("  ");
                }
                print!("    ");
            }
            println!();
        }
        println!();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sixth_letter_lights_the_dots_it_was_asked_for() {
        assert_eq!(Grain::Sixth.letter(1), '\u{1fb00}');
        assert_eq!(Grain::Sixth.letter(20), '\u{1fb13}');
        assert_eq!(Grain::Sixth.letter(22), '\u{1fb14}');
        assert_eq!(Grain::Sixth.letter(41), '\u{1fb27}');
        assert_eq!(Grain::Sixth.letter(43), '\u{1fb28}');
        assert_eq!(Grain::Sixth.letter(62), '\u{1fb3b}');
    }

    #[test]
    fn a_letter_keeps_the_two_colors_under_it() {
        let (ink, page) = ([240., 200., 90.], [20., 20., 30.]);
        let (lit, front, back) = two_colors(&[ink, page, ink, page]);
        assert_eq!(lit, 0b0101);
        assert_eq!((front, back), (ink, page));
    }

    #[test]
    fn a_picture_stays_square_in_tall_letters() {
        let store = Store::open_in_memory().unwrap();
        let picture = Picture::of(&store, "square", "#3e63dd").unwrap();
        let page = Color::Rgb(0, 0, 0);
        let lines = picture.lines(4, 4, Grain::Half, page, 2.);
        let blank = |line: &Line| line.spans.iter().all(|s| s.content == " ");
        assert!(blank(&lines[0]) && blank(&lines[3]));
        assert!(!blank(&lines[1]) && !blank(&lines[2]));
    }

    #[test]
    fn a_picture_fills_the_letters_it_is_given() {
        let store = Store::open_in_memory().unwrap();
        let picture = Picture::of(&store, "bot", "#3e63dd").unwrap();
        let lines = picture.lines(4, 2, Grain::Sixth, Color::Rgb(0, 0, 0), 2.);
        assert_eq!(lines.len(), 2);
        assert!(lines.iter().all(|line| line.width() == 4));
    }
}
