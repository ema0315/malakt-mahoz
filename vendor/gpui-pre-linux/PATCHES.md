# gpui-pre-linux（直したもの）

crates.io の `gpui-pre-linux` 0.3.14 をそのまま写し、次の 1 か所だけを直したものです。ワークスペースの `Cargo.toml` の `[patch.crates-io]` で、crates.io のものの代わりに使います。ライセンスは元のまま Apache-2.0（`LICENSE-APACHE`）です。

## 直したこと

ほかのアプリからドラッグした文字とリンクを、ドロップで受けます（`text-drop.patch`）。

- 元の X11 は、ドラッグの種類の中で最初に見つけた文字の種類を読み、どれもファイルとして解いていました。ブラウザのリンクや文字は、空のファイルのドロップになっていました。
- 種類に `text/uri-list` があればそれを選びます。全部がファイルの URI ならファイル、そうでなければ URI を改行でつないだ文字、文字の種類なら読んだ文字を `FileDropEvent::TextEntered` で送ります（`src/linux/x11/client.rs`）。
- Wayland は元のままです。
- 受け取る側は `vendor/gpui-pre` の `text-drop.patch` です。

## 版を上げるとき

1. 新しい版の `gpui-pre-linux` をこのフォルダーに写し直す（`Cargo.toml.orig`、`Cargo.lock`、`.cargo_vcs_info.json`、`.cargo-ok` は入れない）。`vendor/gpui-pre` と同じ版にする。
2. `text-drop.patch` を当てる（`patch -p1 -d vendor/gpui-pre-linux < vendor/gpui-pre-linux/text-drop.patch`）。当たらないところは、上の「直したこと」に合わせて手で直す。
3. 直した差分で `text-drop.patch` を作り直す。
4. 元の側で同じことができるようになったら、このフォルダーと `[patch.crates-io]` の行を消す。
