# gpui-pre（直したもの）

crates.io の `gpui-pre` 0.3.14 をそのまま写し、次の 26 か所だけを直したものです。ワークスペースの `Cargo.toml` の `[patch.crates-io]` で、crates.io のものの代わりに使います。ライセンスは元のまま Apache-2.0（`LICENSE-APACHE`）です。

## 直したこと

ウィンドウを動かしただけでは、画面を描き直しません（`move-no-redraw.patch`）。

- 元の `Window::bounds_changed` は、大きさが変わったときにも位置が変わったときにも `refresh()` を呼んでいました。`refresh()` は次のコマで部分の絵（`AnyView::cached`）を全部捨てるので、ウィンドウを動かしている間じゅう、動くたびに画面全体を作り直していました（AI bot が動いているときにウィンドウを動かすと、とても重かった）。
- 大きさか拡大率が変わったときだけ `refresh()` を呼びます。位置は覚え直し、`observe_window_bounds` の知らせも今までどおり出します。
- 位置だけ変わったときも、描き直しが要るものがあれば次のコマで描きます。Windows は動かしている間もタイマーでコマを頼みますが、描き直しが要らなければ描きません。
- テスト用に、ウィンドウを動かす `TestWindow::simulate_move` と `TestAppContext::simulate_window_move`、描き直しが要るときだけ描くコマを送る `TestAppContext::simulate_window_frame` を足しました（`crates/app/tests/ui.rs` の `moving_the_window_does_not_redraw_it` が使う）。

チャットの発言のような、高さのそろわない行を、前の絵を使って置けるようにしました（`fit-rows.patch`）。

- 元の `cached` の view は、決まった大きさでしか置けず（中身から高さを測らない）、外側の `cached` の view を作り直すと、中の `cached` の view も全部作り直していました。チャットの経過時間が 1 秒ごとに進むたびに、長い会話の発言を全部作り直していました。
- `ViewElement::fit(epoch)` を足しました。描くときは中身から高さを測り、前の絵を使うときは前の高さのまま置きます。外側の view を作り直しても、描き直しを頼まれていなければ前の絵を使います。`epoch` が変わったときと `Window::refresh` のときは描き直します。幅が変わったら描き直し、次のコマで高さを測り直します。
- アプリの `crates/app/src/part.rs` の `Rows` が使います。

`fit` の行が、前の絵を使う回にも、描いたときの状態を引き継ぐようにしました（`fit-keep-states.patch`）。

- `fit` の行は、描くときに中身を並べる段（layout）で描きます。そこで読んだ要素の状態（現れる動き、ホバーの色の移り変わり、スクロールの位置）と文字の形は、前の絵を使う回に引き継ぐ範囲（`prepaint_range`）の外にあり、前の絵を使った回のあとで捨てられていました。次に行を描き直すと、状態が最初からになり、チャットの発言の「現れる動き」がもう一度流れて、ポインターを載せるたびに bot の画面がちらついていました。
- 並べる段で読んだ状態と文字の形を `FitKept` に覚え、前の絵を使う回にも引き継ぎます。
- `crates/app/tests/bot_state.rs` の `every_place_keeps_still_under_the_pointer` が、前のコマに描いた面（`Window::painted_quads`）をコマごとに比べて、ちらつきを見つけます。

`cached` の view が描くときに読んだデータ（view ではない entity）が変わったら、その view を描き直すようにしました（`redraw-reads.patch`）。

- 元の gpui は、描くときに読んだデータが変わると、ウィンドウを描き直すだけで、どの `cached` の view が読んだかを見ていませんでした。アプリの `crates/app/src/part.rs` は、読んだデータの変化を取りこぼさないよう、部分の動きのたびに 0.5 秒後に画面全体を作り直していて、bot が動いている間、すべてのウィンドウがかくかくしていました。
- `Frame::view_accesses` に、データごとに、それを読んだ `cached` の view を覚えます。データが変わったら、その view（と外側）を描き直します。`fit` の行は持ち主が `epoch` と描き直しの頼みで決めるので、ここには入れません。
- `Window::redrawn_for_descendant` で、view が自分では描き直しを頼まれず、中の view の描き直しのためだけに描き直すのかを見られます。`part.rs` の `Parts::begin` が、そのときはほかの部分の前の絵を使います。
- `crates/app/src/part.rs` の `a_changed_model_redraws_the_parts_that_read_it` が確かめます。

`fit` の行も、頼めば、描くときに読んだデータが変わったら描き直すようにしました（`fit-reads.patch`。`redraw-reads.patch` のあとに当てる）。

- `ViewElement::redraw_on_reads` を付けた `fit` の行は、`cached` の view と同じく `Frame::view_accesses` に入ります。付けない行は、今までどおり持ち主が決めます。
- 行ごとに違うデータを読み、持ち主がどの行を描き直すかを知らない一覧で使います。
- アプリの `crates/app/src/part.rs` の `Rows::redraw_on_reads` が使い、`a_changed_model_redraws_only_the_rows_that_read_it` が確かめます。

角丸で中身を隠す要素（`.rounded(..)` と `.overflow_hidden()` の両方を付けたもの）が、子の面を角丸で切り抜くようにしました（`rounded-clip.patch`）。

- 元の gpui の切り抜き（content mask）は四角だけで、角丸の枠の中に置いた子が背景を塗ると、角丸の外まで四角くはみ出していました（浮かせたパネルの角に、ターミナル・ペインの選択・タスクの詳細の背景が四角く出ていた）。
- `Style::rounded_clip` が、枠の内側と、枠の内側に残る角の丸みを返します。`Interactivity::paint` が、それを `Window::with_clip` で積みます。
- `Window::paint_quad` と `Window::paint_image` は、積んだ角丸の角を埋める面と画像を、その角の丸みで描きます（角の外まで出ていれば、出た辺を枠の内側まで縮めます。隠れる辺に線のある面は変えません）。
- `Window::paint_drop_shadows` は、ぼかしが角丸の角にかかる影の形を、ぼかしの幅だけ枠の内側へ寄せます（タスクの詳細の影が、浮かせたパネルの角の外と縁の線にかかっていた）。文字とアイコンは変えません。
- アプリの `crates/app/src/render.rs` の `floating_clip` が使い、`crates/app/tests/ui.rs` の `floating_panes_cut_their_content_to_the_round_card_corner` が確かめます。

文字の上を光の帯が流れる動きを、文字を描き直さずに出せるようにしました（`text-shimmer.patch`）。

- 元の gpui で文字の色を動かすには、その view を毎コマ作り直すしかありませんでした。
- `Window::with_text_shimmer` の中で描いた文字は、1 文字を幅 2 ピクセルの縦の帯に分けた、`TextShimmer` を持つ面になります。ウィンドウが、画面に出す直前に、光の帯の位置から縦の帯ごとの濃さを決めます（アイコンを回す `TimedTransformation` と同じ段）。view は作り直しません。
- 帯の外の文字は色の `rest` 倍の濃さ、帯の真ん中の文字は元の色です。背景の色は使いません。
- 前の絵を使う回（`Scene::replay`）は、動かす面を、動かす前の色から置き直します。
- テスト用に、光らせている文字の `TextShimmer` を返す `Window::text_shimmers` を足しました。
- アプリの `crates/app/src/shimmer.rs` が使い、`crates/app/tests/bot_state.rs` の `every_place_lights_the_working_words_without_redrawing` が確かめます。

テストの `run_until_parked` が、gpui の外のスレッドの仕事も待てるようにしました（`wait-outside.patch`）。

- bot の会話の実行（`malakt_ai::talk::Rooms`）は普通のスレッドで動き、画面に頼みごとを送ります。元の `run_until_parked` は gpui の中の仕事だけを待つので、スレッドが次の頼みごとを送る前に戻っていました。
- テスト用に `BackgroundExecutor::wait_outside` を足しました。渡した関数が真の間、`run_until_parked` は届いた仕事を動かしながら待ちます。2 秒で待つのをやめます。
- アプリの `ai::follow::works` を、`crates/app/tests/common/mod.rs` の `wait_for_rooms` が渡します。

画像を、描き直さずに動かせるようにしました（`image-motion.patch`）。

- 元の gpui は、`TimedTransformation` で動かせるのが SVG だけでした。画像を動かすには毎コマ view を作り直す必要がありました。
- `Window::with_image_motion` の中で描いた画像は、ウィンドウが画面に出す直前に `TimedTransformation` の平行移動の分だけ動かします。view は作り直しません。
- テスト用に、動かしている画像の場所を返す `Window::image_motions` と、描いた回数を返す `Window::draws` を足しました。
- 角丸の切り抜きで分けた片は、始めの位置にかからないものも残します。画像が動いて入る片が欠けるためです（`image-motion-reach.patch`）。
- アプリの `crates/app/src/bot_look.rs` が使い、`crates/app/tests/bot_state.rs` の `every_place_bobs_a_picture_face_without_redrawing` が確かめます。

動きだけで画面に出し直す間隔を、テストで読めるようにしました（`animation-interval.patch`）。

- `Window::animation_interval` は、直前に描いた絵の中で一番速い動きの間隔を返します。上限のない動きが 1 つでもあると 0 です。

テストのウィンドウで、ウィンドウを動かす頼みと最大化を確かめられるようにしました（`test-window-moves.patch`）。

- 元のテストのウィンドウは、`Window::start_window_move` と `Window::zoom_window` で止まっていました（`unimplemented!`）。
- `start_window_move` は頼まれた回数を数え、`TestAppContext::window_moves_started` で読めます。`zoom_window` と、macOS のタイトルバーのダブルクリックと同じ `titlebar_double_click`（大きさを変えられるウィンドウだけ）は最大化と元に戻すを切り替え、`Window::is_maximized` が返します。
- ウィンドウのどこがつかむ場所かを OS が聞くときと同じ問い合わせを、`TestAppContext::window_control_under_mouse` で送れます。
- `crates/app/tests/term.rs` の `every_shell_place_grips_the_window_by_the_tab_strip` が使います。

前の絵を使う回にも、ウィンドウをつかむ場所（`window_control_area`）を残すようにしました（`reuse-window-controls.patch`）。

- 元の `Window::reuse_paint` は、`cached` の view の前の絵を使うときに、マウスの受け手は引き継ぎ、ウィンドウをつかむ場所（`Frame::window_control_hitboxes`）は引き継いでいませんでした。Windows では、その view が描き直されないコマのあとはつかむ場所が消え、ドラッグしてもウィンドウが動きませんでした。
- `PaintIndex` に `window_control_hitboxes_index` を足し、前の絵の範囲のつかむ場所を写します。
- `crates/app/tests/vendor.rs` の `a_reused_view_keeps_its_window_drag_area` が確かめます。

まだ描いていない行の高さを、決めた高さとして数えられるようにしました（`list-heights.patch`）。

- 元の `list` は、描いていない行の高さを 0 として数えていました。見える行だけを描くと、スクロールバーの長さが描くたびに変わっていました。
- `ListState::reset_with_heights` は、行ごとの高さを決めて並べ直します。描いて測った行は、測った高さに置き換わります。`ListState::item_heights` は、行ごとの測った高さか決めた高さを返します。
- 幅が変わったときは、前に測った高さを決めた高さとして残します。
- アプリの `crates/app/src/render.rs` の設定の一覧が使い、`crates/app/tests/vendor.rs` の `a_list_counts_undrawn_items_by_their_heights` が確かめます。

テストで、コマごとに作り直した view と、view の外側の並びを見られるようにしました（`drawn-views.patch`。`list-heights.patch` のあとに当てる）。

- `Window::drawn_views` は、直前のコマで作り直した（render を呼んだ）view と、その型の名前を返します。前の絵を使った `cached` の view は入りません。
- `Window::view_path` は、view からウィンドウの根元までの外側の view を、内側から順に返します。
- `crates/app/tests/bot_state.rs` の `every_place_streams_without_drawing_the_other_panes` が、返事が流れている間に、ほかのペインと部分の view を作り直していないことを確かめます。

外側の `cached` の view を作り直しても、頼んだ `cached` の view は前の絵を使えるようにしました（`keep-inside.patch`。`drawn-views.patch` のあとに当てる）。

- 元の gpui は、`cached` の view を作り直すと、その中の `cached` の view も全部作り直していました。bot のウィンドウのペインは、ウィンドウの会話の view の中に並ぶので、1 つのペインの返事が流れるたびに、ほかのペインとタブの帯も全部作り直していました。
- `ViewElement::keep_when_outer_redraws` を付けた view は、外側の view を作り直すときも、描き直しを頼まれず、置く四角・切り抜き・文字の形・不透明度・ふちどりの色が同じなら、前の絵を使います。`Window::refresh` のときは作り直します。
- 前のコマで外側の view が前の絵を使ったときは、中の view の覚えた範囲が古いので、作り直します（`Window::kept_inside`）。
- アプリの `crates/app/src/part.rs` の `Parts::pane` と `Parts::place_keyed` が使い、`crates/app/tests/vendor.rs` の `a_kept_view_keeps_its_frame_when_the_view_around_it_draws_again` が確かめます。

`ViewElement::keep_through_faint_fades` を付けた view は、置く不透明度の差が 1/1024 未満なら前の絵を使います。

- アプリはウィンドウ全体を作り直す回ごとに不透明度を 1/4096 切り替えて、中の `cached` の view を作り直します。bot の会話の行はこの切り替えでは作り直しません。
- アプリの `crates/app/src/part.rs` の `Rows::place` が、`keep_through_full_redraws` の行に使い、`crates/app/tests/bot_state.rs` の `every_place_keeps_the_rows_while_typing_and_on_unrelated_writes` が確かめます。

何も描かない角丸の記録を、描くたびに増やさないようにしました（`empty-round-clips.patch`。`fit-stale-ranges.patch` のあとに当てる）。

- `Scene` は、角丸で中身を隠した範囲を、テストの `corner_leaks` のために記録し、前の絵を使う回に写します。中で何も描かない範囲は長さ 0 になり、接している写しの範囲のすべてに含まれるので、画面の外の行が並ぶと 1 コマごとに掛け算で増えました（bot のウィンドウがメモリを 35 GB まで使って固まった）。
- `pop_round_clip` と `replay` は、長さ 0 の範囲を記録しません。
- テスト用に、記録の数を `Window::round_clips()` が返します。`crates/app/src/part.rs` の `kept_rows_with_empty_round_corners_do_not_pile_up` が確かめます。

## 版を上げるとき

1. 新しい版の `gpui-pre` をこのフォルダーに写し直す（`examples`、`tests`、`Cargo.toml.orig`、`Cargo.lock`、`.cargo_vcs_info.json`、`.cargo-ok` は入れない）。`resources` は必ず入れる（Windows のビルドが `resources/windows/gpui.rc` を読む。`crates/app/tests/vendor.rs` が確かめる）。`Cargo.toml` の `[[example]]` と `[[test]]` の表は消す。
2. `move-no-redraw.patch`、`fit-rows.patch`、`fit-keep-states.patch`、`redraw-reads.patch`、`rounded-clip.patch`、`corner-shapes.patch`、`clip-every-kind.patch`、`text-shimmer.patch`、`test-window-moves.patch`、`reuse-window-controls.patch`、`fit-reads.patch`、`moving-order.patch`、`text-halo.patch`、`list-heights.patch`、`drawn-views.patch`、`keep-inside.patch`、`text-drop.patch`、`halo-reach.patch`、`text-ink.patch`、`wait-outside.patch`、`image-motion.patch`、`animation-interval.patch`、`fit-stale-ranges.patch`、`image-motion-reach.patch`、`empty-round-clips.patch` の順に当てる（`patch -p1 -d vendor/gpui-pre < vendor/gpui-pre/move-no-redraw.patch`、ほかも同じ）。当たらないところは、上の「直したこと」に合わせて手で直す。
3. 直した差分で、`.patch` を作り直す。
4. 元の側で同じことができるようになったら、このフォルダーと `[patch.crates-io]` の行を消す。

角丸で中身を隠す要素の中で、OS のビューを置く所の角の丸みを読めるようにし、テストで角丸の外にはみ出した面を見つけられるようにしました（`corner-shapes.patch`。`rounded-clip.patch` のあとに当てる）。

- アプリ内ブラウザのページは OS のビュー（WebView2・WKWebView・WebKitGTK）で、gpui の面ではないので、`rounded-clip.patch` の切り抜きがかかりません。ターミナルのウィンドウやペインの角丸のカードの角に、ページが四角くはみ出していました。
- `Window::rounded_corners_of(bounds)` が、描いている途中に、その四角に積んだ角丸がつける角の丸みを返します。アプリの `crates/app/src/browser.rs` の `page_view` が読み、`crates/app/src/webview.rs` がページのビューの角をその丸みで切り抜きます。
- テスト用に、角丸の中で、角の丸みの外にかかる面を `Window::corner_leaks()` で返します。`crates/app/tests/ui.rs` の `every_task_place_keeps_its_content_inside_the_round_corners` と `crates/app/tests/browser.rs` の `every_shell_place_rounds_the_page_with_its_card` が確かめます。

角丸で中身を隠す要素の中に描くものを、面の種類を問わず、角丸の内側だけに描くようにしました（`clip-every-kind.patch`。`corner-shapes.patch` のあとに当てる）。

- `rounded-clip.patch` は、角を埋める面と画像だけを角丸で描き直していました。枠と面の端が 0.5 ピクセルより大きくずれると角を埋める面と見なさず、表示倍率が 125% のような小数のときに、角に四角い背景が出ていました。文字・アイコン・パス・下線・動かす面は、もとから切り抜いていませんでした。
- `Window::with_clip` が、角丸の枠を画素に合わせて `Scene::push_round_clip` で積みます。`Scene` は、面を入れる 1 か所（`try_insert_primitive`、`insert_animated_sprite`、`insert_shimmering_sprite`）で、角丸の外にかかる面を、角の丸みに沿って画素の 1 行ずつの切り抜き（content mask）に分けて入れます。自分の角の丸みで枠の内側に収まる面と画像は、分けずにそのまま入れます。動かす面は、切り抜きのどこにでも動くものとして分けます。
- 小数の表示倍率では、`Window::paint_quad` が角を埋める面と見なすずれを 1 画素まで広げます。
- テスト用の `Window::corner_leaks()` は、描いた結果（`Scene`）から、角丸の枠ごとに、角の丸みのすぐ外の点にかかる面を返します。枠の中で描いた面と、枠のあとに描いた面のうち枠の四角からはみ出さないものを数えます。面の種類を問わず、前の絵を使う回（`Scene::replay`）も同じです。
- テスト用に、ウィンドウの表示倍率を変える `TestAppContext::simulate_window_scale` を足しました。
- `crates/app/tests/vendor.rs` の `a_round_card_cuts_every_kind_of_paint_at_every_scale` と `paint_over_a_round_corner_from_outside_the_card_is_found` が確かめます。アプリの置き場所ごとのテストは、`round_corners_show_what_is_around` で表示倍率を変えながら確かめます。

動かす面の描く順番を、止まった位置ではなく、動いて届く範囲で決めるようにしました（`moving-order.patch`。`clip-every-kind.patch` のあとに当てる）。

- 元の gpui は、`TimedTransformation` で動かす面の描く順番を、動かす前の位置の四角だけで決めていました。その四角に重ならない面は、あとから描いても同じ順番か先の順番になり、動いてきた面がその上に出ていました（bot の背景のキラキラやハートが、会話の吹き出しや入力欄の上に出ることがあった）。
- `Scene::insert_animated_sprite` は、面の切り抜き（content mask）の全体を、面が届く範囲として順番を決めます。そのあとに描いて範囲に重なる面は、どれも動く面の上に出ます。
- `crates/app/tests/vendor.rs` の `still_icons_inside_a_halo_get_one_under_them_and_moving_shapes_stay_under_what_follows` と、`crates/app/tests/bot_state.rs` の `every_place_keeps_the_chat_readable_over_a_background_and_its_moving_shapes_under_it` が確かめます。

どんな背景の上でも文字とアイコンを読めるように、ふちどり（halo）の色を決めた要素の中の文字と止まったアイコンを、その色のふちどりの上に描くようにしました（`text-halo.patch`。`fit-reads.patch` と `moving-order.patch` のあとに当てる）。

- `Styled::text_halo(color)` と `Style::text_halo` を足しました。中の文字と止まったアイコンは、形を太らせてぼかしたふちどり（内側 2、外側 4.5 論理ピクセル）の上に描きます。透明な色を渡すと、その中はふちどりなしです。背景を半分以上の濃さで塗った要素の中も、その面が地になるので、ふちどりなしです。動かすアイコンのふちどりは、アイコンと同じ動きで動かします。
- 1 行の文字は、全部の文字のふちどりを先に別の層で描いてから、文字を描きます（隣の文字のふちどりが文字にかからない）。ふちどりの形は、文字は `AtlasKey::GlyphHalo`、アイコンは `AtlasKey::SvgHalo` で、元の形から 1 回だけ作って使い回します。
- 要素の中身を並べる段（prepaint）と描く段（paint）の両方で、`Style::halo_inside` が中のふちどりの色を決めます。`cached` の view は、ふちどりの色が前の絵と違うと描き直します（`ViewElementCacheKey.halo`、`crates/app/tests/vendor.rs` の `a_reused_view_follows_the_halo_around_it`）。
- `Window::with_text_halo` と `Window::text_halo` で、描いている途中のふちどりの色を変え・読めます。テスト用に、ふちどりの上に描いた文字の範囲と色を返す `Window::text_halos` と、描いた白黒の面を返す `Window::painted_sprites` を足しました。
- アプリの `crates/app/src/ai_view.rs` が、bot の背景があるときに会話の画面全体に付けます。`crates/app/tests/vendor.rs` の `still_icons_inside_a_halo_get_one_under_them_and_moving_shapes_stay_under_what_follows` と、`crates/app/tests/bot_state.rs` の `every_place_keeps_the_chat_readable_over_a_background_and_its_moving_shapes_under_it` が確かめます。

ふちどりの幅とぼかしを、色と一緒に決められるようにしました（`halo-reach.patch`。`text-halo.patch` のあとに当てる）。

- ふちどりは `TextHalo`（色、塗りつぶす幅 `solid`、その外でぼかして消える幅 `blur`、どちらも論理ピクセル）です。`Styled::text_halo` は `TextHalo` か色を受け取り、色だけのときは `solid` 2、`blur` 2.5 です。色の濃さが、ふちどりの濃さです。
- 塗りつぶす幅とぼかしの幅は 1/8 デバイスピクセルに丸めてから使い、ふちどりの形の `AtlasKey::GlyphHalo` と `AtlasKey::SvgHalo` もその値で持ちます。同じ形を使い回すふちどりは、外へ広げる幅も同じです（`crates/app/tests/vendor.rs` の `halos_that_reach_almost_as_far_share_a_shape_and_sit_the_same_around_their_icons`）。
- テスト用に、ふちどりの上に描いた文字の範囲とふちどりを返す `Window::text_halo_looks` を足しました。`crates/app/tests/vendor.rs` の `a_halo_reaches_as_far_as_its_solid_part_and_blur` と、`crates/app/tests/bot_state.rs` の `every_place_changes_a_text_shadow_only_behind_its_bot` が確かめます。

ある要素の中のグレーの文字とアイコンを、決めた色で描けるようにしました（`text-ink.patch`。`halo-reach.patch` のあとに当てる）。

- `Styled::text_ink` と `Style::text_ink` に `TextInk`（色 `color`、地の色 `ground`、地からいちばん目立つ文字の色 `text`）を渡すと、中の文字・アイコン・下線と打ち消し線のうち、彩度の低い色（`TextInk::CHROMA` 以下）のものを `color` で描きます。`ground` から `text` と同じだけ離れた色は `color` そのもの、`ground` に近い色ほど薄い `color`（いちばん薄くて `TextInk::FAINT` 倍の濃さ）です。色の付いた文字は元の色のままです。
- 透明な色の `TextInk`（`TextInk::none()`）を渡すと、その中は元の色です。背景を半分以上の濃さで塗った要素の中も、元の色です。
- ふちどりと同じく、並べる段と描く段の両方で `Style::ink_inside` が中の色を決め、`cached` の view は色が前の絵と違うと描き直します（`ViewElementCacheKey.ink`）。
- `Window::with_text_ink` と `Window::text_ink` で、描いている途中の色を変え・読めます。テスト用に、その色で描いた文字の範囲と `TextInk` を返す `Window::text_inks` を足しました。`Window::text_inks` と `Window::text_halos` は、切り抜きの外にはみ出して見えない行を入れません。
- アプリの `crates/app/src/ai_view.rs` が、bot の背景に文字の色を決めたときに会話の画面全体に付けます。`crates/app/tests/vendor.rs` の `an_ink_paints_the_gray_icons_around_a_reused_view_and_keeps_colored_and_covered_ones` と、`crates/app/tests/bot_state.rs` の `every_place_changes_the_text_color_only_behind_its_bot` が確かめます。

ドラッグ中にポインターを動かしても、ウィンドウ全体を描き直さないようにできます（`still-drag.patch`）。

- 元の gpui は、ドラッグ中にポインターが動くたびに `refresh()` を呼び、部分の絵（`AnyView::cached`）を全部捨てて画面全体を作り直していました。ドラッグした物の絵（drag の view）をポインターに付けて描くためです。ペインのタブをドラッグすると、動かすたびに全部のペインを作り直していました。
- `App::hold_drag_still` を呼んだドラッグ（`AnyDrag::still`）は、ポインターが動いても `refresh()` を呼びません。ドラッグした物の絵は動かしません。アプリは、運ぶ物を別の OS のウィンドウか、ウィンドウの上の層に描きます。
- `drag_over` の見た目を付けた要素は、ポインターが入った・出たときに、その要素の view だけを描き直します。
- アプリの `crates/app/src/panes.rs` がペインのタブのドラッグで使います。`crates/app/tests/vendor.rs` の `a_still_drag_redraws_only_the_views_it_enters_and_leaves` と、`crates/app/tests/drag.rs` の `carried_items_move_over_the_windows_without_redrawing_them` が確かめます。

ほかのアプリからドラッグした文字とリンクを、ファイルと同じくドロップで受けられるようにしました（`text-drop.patch`）。

- 元の gpui は、ほかのアプリからのドロップをファイル（`ExternalPaths`）でしか受けませんでした。ブラウザの URL やリンク、選んだ文字はドロップできませんでした。
- `ExternalText` と `FileDropEvent::TextEntered` を足しました。OS の層（`vendor/gpui-pre-windows`・`vendor/gpui-pre-macos`・`vendor/gpui-pre-linux`）が文字を読んで送り、要素は `on_drop::<ExternalText>` で受けます。運ぶ物の絵はないので、ドラッグは `still` で始めます。
- ドロップの出来事（`PlatformInput::FileDrop`）を、マウスの入力として数えます。元は、キーを打ったあとにドロップすると、ポインターの下の要素がホバーしていないとみなされ、ドロップが落ちませんでした。
- `crates/app/tests/ui.rs` の `every_task_place_takes_dropped_links_and_files`、`crates/app/tests/bot_state.rs` の `every_place_takes_dropped_text_here`、`crates/app/tests/term.rs` の `every_shell_place_types_dropped_text_into_the_terminal`、`crates/app/tests/browser.rs` の `every_shell_place_opens_dropped_links_and_files` が確かめます。

入力欄が IME に変換の窓の位置を伝える間も、ウィンドウの入力先を外さないようにしました（`ime-keeps-input.patch`）。

- 元の `Window::invalidate_character_coordinates` は、入力先（`PlatformInputHandler`）をウィンドウから取り出したまま `update_ime_position` を呼んでいました。Windows はこの中で `ImmSetCompositionWindow` と `ImmSetCandidateWindow` を呼び、IME はその間に変換中の文字（`WM_IME_COMPOSITION`）を送ることがあります。入力先がないので、その文字は入力欄に届かず `DefWindowProcW` に回っていました。
- 入力先から位置を読んだら、入力先をウィンドウに戻してから `update_ime_position` を呼びます。
- テスト用に、IME の変換中の文字を入力先に送る `TestAppContext::simulate_ime_composition` と、IME に伝えた位置と、そのとき入力先がウィンドウにあったかを返す `TestAppContext::window_ime_positions` を足しました。
- `crates/app/tests/bot_state.rs` の `every_place_keeps_the_input_open_to_the_ime_while_it_tells_the_caret` が確かめます。

アイコンなどの面だけが動くコマで、変わった範囲を求められるようにしました（`partial-redraw.patch`）。

- `Scene::finish` ごとに番号を付け、`Shown::redraw` が前に出した場面と比べます。同じ場面を出し直すときは、動いた面の前と今の範囲だけ（重なる範囲はまとめ、9 個以上なら広がりの小さい組からまとめて 8 個）、描き直した場面・大きさの変更は全部を返します。
- `vendor/gpui-pre-windows` の描画がこれを使います。テスト用の `Window::redraw_over` で、描画の呼び出し・GPU へ送るバイト・描く画素の数を読めます。
- `redraw_counts` が、全面と部分の描き直しの回数と部分の画素の数を返します。`--features hangs` の記録の `redraws` に 1 秒ごとの値が出ます。
- `crates/app/tests/vendor.rs` の `moving_icons_redraw_where_they_were_and_are_at_every_scale` と `a_drawn_or_resized_window_redraws_everything`、`many_moving_icons_apart_redraw_a_small_part_of_the_window` が確かめます。

外側の前の絵を使った回のあとで、中の前の絵を使う view が、別の場所の絵を写さないようにしました（`fit-stale-ranges.patch`）。

- `cached` の view は、描いた結果が前のコマのどこにあるかを範囲（`ViewElementState` の `prepaint_range`・`paint_range`・`layout_kept`）で覚えます。外側の view が前の絵を使う回は中の view を通らないので、範囲が古いままでした。そのあと外側を作り直すと、`fit` の行と `keep_when_outer_redraws` の view は古い範囲を写し、ほかの行や自分の写しが混ざって、描くたびに 1 コマの中身が数倍に増えました（bot のウィンドウが 1〜10 秒固まった）。
- `reuse_prepaint` と `reuse_paint` が、写す範囲の中の view の範囲を、写した先へずらします。写す範囲の外を指す文字の形の範囲（文字を並べていない view の初期値を含む）は空に戻します。
- `redraw_counts` の `ops` が、描いたコマの描画命令の数を返し、`--features hangs` の記録の `redraws` に出ます。
- `crates/app/src/part.rs` の `kept_rows_paint_their_own_picture_after_the_view_around_them_was_reused` と `a_cached_view_is_reused_inside_a_reused_view_that_follows_text` が確かめます。

画面の外へ切り分けた動く絵を、前の絵を使い回す回にも残すようにしました（`review-fixes.patch`。ほかのパッチのあとに当てる）。
