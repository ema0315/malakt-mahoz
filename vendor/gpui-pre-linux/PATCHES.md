# gpui-pre-linux（直したもの）

crates.io の `gpui-pre-linux` 0.3.14 をそのまま写し、次の 2 か所だけを直したものです。ワークスペースの `Cargo.toml` の `[patch.crates-io]` で、crates.io のものの代わりに使います。ライセンスは元のまま Apache-2.0（`LICENSE-APACHE`）です。

## 直したこと

ほかのアプリからドラッグした文字とリンクを、ドロップで受けます（`text-drop.patch`）。

- 元の X11 は、ドラッグの種類の中で最初に見つけた文字の種類を読み、どれもファイルとして解いていました。ブラウザのリンクや文字は、空のファイルのドロップになっていました。
- 種類に `text/uri-list` があればそれを選びます。全部がファイルの URI ならファイル、そうでなければ URI を改行でつないだ文字、文字の種類なら読んだ文字を `FileDropEvent::TextEntered` で送ります（`src/linux/x11/client.rs`）。
- Wayland は元のままです。
- 受け取る側は `vendor/gpui-pre` の `text-drop.patch` です。

Wayland のトラックパッドのスクロールに、指を置いた開始と離した終了を付けます（`wayland-scroll-phase.patch`）。

- 元の Wayland は、すべてのスクロールを `TouchPhase::Moved` で送っていました。指を離したことが分からず、通知の左スワイプの削除が動きませんでした。
- 指のスクロール（`axis_source` が `finger`）の最初を `Started`、動いていた全部の軸の `axis_stop` を受けたら移動量 0 の `Ended` で送ります（`src/linux/wayland/client.rs`）。
- X11 は指を離したことを受け取れないので元のままです。

## 版を上げるとき

1. 新しい版の `gpui-pre-linux` をこのフォルダーに写し直す（`Cargo.toml.orig`、`Cargo.lock`、`.cargo_vcs_info.json`、`.cargo-ok` は入れない）。`vendor/gpui-pre` と同じ版にする。
2. `text-drop.patch` と `wayland-scroll-phase.patch` を当てる（`patch -p1 -d vendor/gpui-pre-linux < vendor/gpui-pre-linux/<名前>.patch`）。当たらないところは、上の「直したこと」に合わせて手で直す。
3. 直した差分で patch を作り直す。
4. 元の側で同じことができるようになったら、このフォルダーと `[patch.crates-io]` の行を消す。
