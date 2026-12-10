# gpui-pre-macos（直したもの）

crates.io の `gpui-pre-macos` 0.3.14 をそのまま写し、次の 1 か所だけを直したものです。ワークスペースの `Cargo.toml` の `[patch.crates-io]` で、crates.io のものの代わりに使います。ライセンスは元のまま Apache-2.0（`LICENSE-APACHE`）です。

## 直したこと

ほかのアプリからドラッグした文字とリンクを、ドロップで受けます（`text-drop.patch`）。

- 元は、ウィンドウがファイル（`NSFilenamesPboardType`）のドラッグしか受けませんでした。
- リンク（`NSPasteboardTypeURL`）と文字（`NSPasteboardTypeString`）も受けます。ファイルがなければ、リンク、なければ文字を読み、`FileDropEvent::TextEntered` で送ります（`src/window.rs` の `external_text_from_event`）。
- 受け取る側は `vendor/gpui-pre` の `text-drop.patch` です。

## 版を上げるとき

1. 新しい版の `gpui-pre-macos` をこのフォルダーに写し直す（`Cargo.toml.orig`、`Cargo.lock`、`.cargo_vcs_info.json`、`.cargo-ok` は入れない）。`vendor/gpui-pre` と同じ版にする。
2. `text-drop.patch` を当てる（`patch -p1 -d vendor/gpui-pre-macos < vendor/gpui-pre-macos/text-drop.patch`）。当たらないところは、上の「直したこと」に合わせて手で直す。
3. 直した差分で `text-drop.patch` を作り直す。
4. 元の側で同じことができるようになったら、このフォルダーと `[patch.crates-io]` の行を消す。
