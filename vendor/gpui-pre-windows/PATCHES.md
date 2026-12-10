# gpui-pre-windows（直したもの）

crates.io の `gpui-pre-windows` 0.3.14 をそのまま写し、次の 1 か所だけを直したものです。ワークスペースの `Cargo.toml` の `[patch.crates-io]` で、crates.io のものの代わりに使います。ライセンスは元のまま Apache-2.0（`LICENSE-APACHE`）です。

## 直したこと

ほかのアプリからドラッグした文字とリンクを、ドロップで受けます（`text-drop.patch`）。

- 元は、ドロップのデータにファイル（`CF_HDROP`）がなければ受けませんでした。
- ファイルがなければ、リンク（`UniformResourceLocatorW`）、なければ文字（`CF_UNICODETEXT`）を読み、`FileDropEvent::TextEntered` で送ります（`src/clipboard.rs` の `dragged_text`）。
- 受けなかったドラッグは、ポインターを動かしても受けない印（`DROPEFFECT_NONE`）のままにします。元は、動かすと受ける印に変わっていました。
- 受け取る側は `vendor/gpui-pre` の `text-drop.patch` です。

## 版を上げるとき

1. 新しい版の `gpui-pre-windows` をこのフォルダーに写し直す（`Cargo.toml.orig`、`Cargo.lock`、`.cargo_vcs_info.json`、`.cargo-ok` は入れない）。`vendor/gpui-pre` と同じ版にする。
2. `text-drop.patch` を当てる（`patch -p1 -d vendor/gpui-pre-windows < vendor/gpui-pre-windows/text-drop.patch`）。当たらないところは、上の「直したこと」に合わせて手で直す。
3. 直した差分で `text-drop.patch` を作り直す。
4. 元の側で同じことができるようになったら、このフォルダーと `[patch.crates-io]` の行を消す。
