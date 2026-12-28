# gpui-pre-windows（直したもの）

crates.io の `gpui-pre-windows` 0.3.14 をそのまま写し、次の 3 か所だけを直したものです。ワークスペースの `Cargo.toml` の `[patch.crates-io]` で、crates.io のものの代わりに使います。ライセンスは元のまま Apache-2.0（`LICENSE-APACHE`）です。

## 直したこと

ほかのアプリからドラッグした文字とリンクを、ドロップで受けます（`text-drop.patch`）。

- 元は、ドロップのデータにファイル（`CF_HDROP`）がなければ受けませんでした。
- ファイルがなければ、リンク（`UniformResourceLocatorW`）、なければ文字（`CF_UNICODETEXT`）を読み、`FileDropEvent::TextEntered` で送ります（`src/clipboard.rs` の `dragged_text`）。
- 受けなかったドラッグは、ポインターを動かしても受けない印（`DROPEFFECT_NONE`）のままにします。元は、動かすと受ける印に変わっていました。
- 受け取る側は `vendor/gpui-pre` の `text-drop.patch` です。

IME の変換の窓の位置は、描いている途中ではなく、ウィンドウのメッセージの処理の中で IME に伝えます（`ime-position-later.patch`）。

- 元の `update_ime_position` は、`Window::invalidate_character_coordinates` から、アプリがコマを描いている途中に `ImmSetCompositionWindow` と `ImmSetCandidateWindow` を呼んでいました。IME がその中で変換中の文字（`WM_IME_COMPOSITION`）を送ると、アプリはコマの途中なので受け取れず、文字が入力欄に届きませんでした。
- `update_ime_position` は位置を `WM_GPUI_IME_POSITION_CHANGED` でウィンドウに送り、ウィンドウはそれを受けてから IME に伝えます。カーソルの形を変えるときと同じ形です。
- 送る位置の詰め方と読み方は、`src/events.rs` の `the_posted_ime_position_reads_back_the_same` が確かめます。入力欄に届くことは `vendor/gpui-pre` の `ime-keeps-input.patch` のテストが確かめます。

## 版を上げるとき

1. 新しい版の `gpui-pre-windows` をこのフォルダーに写し直す（`Cargo.toml.orig`、`Cargo.lock`、`.cargo_vcs_info.json`、`.cargo-ok` は入れない）。`vendor/gpui-pre` と同じ版にする。
2. `text-drop.patch`、`ime-position-later.patch` の順に当てる（`patch -p1 -d vendor/gpui-pre-windows < vendor/gpui-pre-windows/text-drop.patch`、ほかも同じ）。当たらないところは、上の「直したこと」に合わせて手で直す。
3. 直した差分で、2 つの `.patch` を作り直す。
4. 元の側で同じことができるようになったら、このフォルダーと `[patch.crates-io]` の行を消す。

動く面だけが変わるコマは、その範囲だけを描いて画面に出します（`partial-redraw.patch`。`vendor/gpui-pre` の同じ名前の直しを使う）。

- 範囲ごとに切り抜き（scissor）を付けてその範囲を消して描き、`Present1` に範囲を渡します。残りは DXGI が前のコマから引き継ぎます。
- パスがない場面では、GPU へ送り直すのは画像と文字の面だけです。
- ウィンドウの大きさ・背景の変更、デバイスの作り直し、描画の失敗のあとは、全部を描き直します。
