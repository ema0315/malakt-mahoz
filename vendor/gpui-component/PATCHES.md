# gpui-component（直したもの）

crates.io の `gpui-component` 0.11.0 をそのまま写し、次の 8 か所だけを直したものです。ワークスペースの `Cargo.toml` の `[patch.crates-io]` で、crates.io のものの代わりに使います。ライセンスは元のまま Apache-2.0（`LICENSE-APACHE`）です。

## 直したこと

ボタン（`Button`）のホバーと押している間の背景を、すぐに切り替えず 180ms でふわっと移します。

- GPUI の `hover` / `active` の指定は 1 コマで切り替わるので、背景の色はそこから外し、ボタンの背景と中身の間に敷く 1 枚の絵（`src/button/fade.rs` の `layer`）で描きます。文字と枠の色は今までどおり `hover` / `active` で切り替えます。
- 動いている間だけ次のコマを頼むので、止まっている画面は描き直しません。動きを減らす設定（`reduce_motion`）のときは、すぐに切り替えます。
- 選んでいる・押せない・読み込み中のボタンには敷きません。
- 濃さの動き（`Fade`、`FADE`）は公開していて、アプリの `crates/app/src/feel.rs` も同じものを使います。

回る印（`Spinner`）は、画面を作り直さずに、描いた絵だけを回します（`spinner-turn.patch`）。

- 元は `with_animation` の繰り返しで回していて、回っている間じゅう、毎コマ画面全体を作り直していました（AI が考えている間、アプリの画面が 1 秒に 60 回作り直されていた）。
- アイコン（`Icon`）に `timed_transform` を足し、GPUI の `TimedTransformation` で回します。ウィンドウが毎コマ、描いた絵の向きだけを変えます。
- 回り方の指定（`ease`）は、関数ではなく `Easing` を受け取ります。
- 回すだけで画面に出し直すのは、1 秒に 60 回までです。

自分で色を決めるボタン（`ButtonCustomVariant`）に、ポインターが乗っている間と押している間の文字の色（`pointed_foreground`）と枠の色（`pointed_border`）を足します（`custom-pointed.patch`）。

- 元は文字と枠の色がいつも同じで、ホバーで背景を濃い色に塗ると文字が読めなくなっていました。
- 指定しなければ、今までどおりの色のままです。

文字の表示（`TextView`）に、gpui-base の `follow_text_color` をそのまま渡す `follow_text_color` を足します（`follow-text-color.patch`）。gpui-base 側の `follow-text-color.patch` と一緒に使います。

書き換えられる入力欄（`Input`）が、ほかのアプリからドロップした文字（`ExternalText`）を受けます（`drop-text.patch`）。

- 入力欄にフォーカスを移し、選んでいる所に入れます。ドラッグが上にある間は、枠を `ring` の色にします。
- `Input::on_drop_text` を付けた入力欄は、入れる代わりにその処理を呼びます。アプリ内ブラウザの URL の欄が、ドロップしたものを開くのに使います。

メニュー（`PopupMenu`）の項目に、右クリックで横に開くメニューを付けられます（`item-menu.patch`）。

- `PopupMenu::item_with_menu` で項目と一緒にメニューを渡します。右クリックで、サブメニューと同じ位置に開きます。
- Esc は右クリックで開いたメニューだけを閉じ、元のメニューに戻ります。ほかの項目にポインターを移しても閉じます。

差分の表示のダブルクリックで、日本語の単語を選びます（`word-segments.patch`）。区切りは gpui-base の `unspaced_word_range_at` で決めます。

部品の文言（`locales/ui.yml`）に韓国語（`ko`）を足します（`korean-locale.patch`）。

## 版を上げるとき

1. 新しい版の `gpui-component` をこのフォルダーに写し直す（`Cargo.toml.orig`、`Cargo.lock`、`.cargo_vcs_info.json`、`.cargo-ok` は入れない）。
2. `hover-fade.patch`、`spinner-turn.patch`、`custom-pointed.patch`、`follow-text-color.patch`、`drop-text.patch`、`item-menu.patch`、`word-segments.patch` をこの順に当てる（`patch -p1 -d vendor/gpui-component < vendor/gpui-component/hover-fade.patch`、ほかの 2 つも同じ）。当たらないところは、上の「直したこと」に合わせて手で直す。
3. 直した差分で、6 つの `.patch` を作り直す。
4. 元の側で同じことができるようになったら、このフォルダーと `[patch.crates-io]` を消す。
