# gpui-base（直したもの）

crates.io の `gpui-base` 0.11.0 をそのまま写し、次の 1 か所だけを直したものです。ワークスペースの `Cargo.toml` の `[patch.crates-io]` で、crates.io のものの代わりに使います。ライセンスは元のまま Apache-2.0（`LICENSE-APACHE`）です。

## 直したこと

文字の表示（`TextViewState`）が、画面から遠い確定済みのブロックを組み立てず、測った高さの空きにします（`far-blocks.patch`）。

- 元は、描くたびに文書のブロックを全部組み立てていました。AI の書きかけの返事は塊が届くたびに描くので、1 回の描画が返事の長さに比例していました。
- `TextViewState::cull_far_blocks(true)` を付けた表示だけが空きにします。見える範囲の上下 1 画面分より遠く、前に測ったときと同じ範囲の文字のブロックが空きになります。末尾の 2 つのブロックはいつも組み立てます。
- 空きが見える範囲に入ったコマは、次のコマで組み立て直します。幅・文字の大きさが変わったとき、文字を入れ替えたときは、測った高さを捨てます。
- スクロールのたびに描き直される view の中で使います。前の絵を使い回す view の中では、スクロールで空きが見えても組み立て直されません。
- 最後のコマで組み立てたブロックは `TextViewState::built_blocks` で読めます。

## 版を上げるとき

1. 新しい版の `gpui-base` をこのフォルダーに写し直す（`Cargo.toml.orig`、`Cargo.lock`、`.cargo_vcs_info.json`、`.cargo-ok` は入れない）。
2. `far-blocks.patch` を当てる（`patch -p1 -d vendor/gpui-base < vendor/gpui-base/far-blocks.patch`）。当たらないところは、上の「直したこと」に合わせて手で直す。
3. 直した差分で `far-blocks.patch` を作り直す。
4. 元の側で同じことができるようになったら、このフォルダーと `[patch.crates-io]` を消す。
