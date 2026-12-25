use std::sync::LazyLock;

use crate::Manifest;

pub static PACK: LazyLock<Manifest> = LazyLock::new(|| {
    Manifest::parse(include_str!("../../app/plugins/studio/plugin.toml")).expect("標準の素材")
});

macro_rules! clips {
    ($($name:literal)*) => {
        pub fn clip(file: &str) -> Option<&'static [u8]> {
            Some(match file {
                $($name => include_bytes!(concat!("../../app/plugins/studio/", $name)),)*
                _ => return None,
            })
        }
    };
}

clips! {
    "beep.wav" "bell.wav" "bird.wav" "bubble.wav" "camera.wav" "coin.wav" "cork.wav" "drop.wav"
    "glass.wav" "gong.wav" "keys.wav" "knock.wav" "page.wav" "pop.wav" "porcelain.wav" "rain.wav"
    "shimmer.wav" "sweep.wav" "triangle.wav" "wood.wav"
}
