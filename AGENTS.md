# AGENTS.md

このリポジトリでコードを書く人とレビューする人（Claude などのエージェントを含む）向けのメモです。使い方は [README.md](README.md)、テストの種類は [docs/testing.md](docs/testing.md) にあります。

## マージの前に全部のテストを通す

- コミットの前と push の前に、書式・clippy・全部のテスト（`.githooks/verify`。`mise run verify` と同じ）がフックで走る。変えた所に関係するテストだけを通してマージしない。
- フックは、アプリを 1 回ビルドすると入る（`crates/app/build.rs` が `core.hooksPath` を `.githooks` にする）。`--no-verify` で飛ばさない。
- 最新の main に載せ直した（rebase、merge）あとは、コミットの前の確認は走らない。push の前の確認が、載せ直したあとの形で全部のテストを通す。マージの直前に載せ直したら、push してからマージする。
- テストを消す・`#[ignore]` にする・確かめる中身を弱めて通す、はしない。落ちたら原因を直す。
- push の前に、このブランチを書き始めたあとで main に入った行を消していないかも確かめる（`.githooks/main-drops`）。衝突を解くときに、先にマージされた PR の変更を自分の古い形で上書きしないため。止まったら消した行を見直し、わざと消したときだけ `MALAKT_MAIN_DROPS=ok` を付けて push する。

## 実在の値を書かない

このリポジトリは公開している。テスト、フィクスチャ、docs、コミットメッセージ、プルリクエストの題と本文に、実在の会社・組織・人・アカウント・リポジトリ・URL・ID（メール、チャンネルやメッセージの ID など）を書かない。

- テストの人・組織・アカウント・リポジトリ・ホスト・ID・外から写した文の値は、不規則なランダム英数字（例: `q7xk2mvp`）だけを使う。もっともらしい名前（人名、会社名）も使わない。ホストは `q7xk2mvp.example` のように予約済みのドメインに付ける。
- テストに入れる日本語の文字列は、日本国憲法の前文の一部だけを使う（アプリが出す文言を確かめる所はそのまま）。
- 手で確かめるときのデータ、GIF・動画・スクリーンショットに映るデータも同じ。
- docs のスクリーンショットは、映ったランダム英数字の部分にモザイクをかける。

## コードにコメントを書かない

- ソースコード（Rust、API の定義、site の TypeScript・Svelte・CSS、スクリプト、フック、設定のファイル）にコメントを書かない。ドキュメントコメントも、Rust の `#[doc]` も書かない。
- 意図や振る舞いは、テストの名前と中身で説明する。説明が要るのにテストがなければ、テストを足す。名前で伝わるように、関数・型・定数の名前を付ける。
- 機能に要る説明文はコメントにしない。API の定義（`api/*.tsp`）のツールと項目の説明は `@doc("…")` で書く（`api/generated/tools.json` に載る）。
- 設定やビルドの理由のように、テストで確かめられないものは docs/ に書く。
- `crates/core/tests/no_comments.rs` の `no_source_file_in_the_repository_has_comments` が、リポジトリのファイル（`git ls-files`。まだ足していないファイルも含む）からコメントを探し、見つかれば止める。コミットと push の前の確認（`.githooks/verify`）で走る。
- 対象外は、ベンダーした外部のコード（`vendor/`）、docs/ と README などの Markdown、ライセンスの文、データのファイル。

## 主体ごとに操作を 1 つにする

bot・タスク・ワークスペース・会話の一覧・ターミナルは、どこに置いても（タスクの画面の右、ペイン、bots のウィンドウ、そのペイン、別ウィンドウ）同じ部品・同じ関数で同じことができる。「メインのチャット」「右のチャットだけの機能」は作らない（[docs/subjects.md](docs/subjects.md)）。

- 置き場所（`PaneMode`）を機能の分岐に使わない。使ってよい関数は `crates/app/tests/places.rs` の `ALLOWED` だけで、増やすとそのテストで止まる。
- bot の会話の操作は `AiPane` のメソッドに 1 つずつ書き（会話の入れ物の違いは `holds_own_chat` だけが見る）、`crates/app/tests/bot_state.rs` の `every_place!` で、別のプロセスのウィンドウを含む 5 か所を確かめる。タスク・ワークスペースは `every_task_place!`（`tests/ui.rs`）、ターミナル・ブラウザは `every_shell_place!`（`tests/term.rs`・`tests/browser.rs`）で、別のプロセスのウィンドウを含む 4 か所を確かめる。
- 機能を足す・作り直す PR では、[機能台帳](docs/features.md) にテストと一緒に書く。機能のコードを変えてテストも台帳も変えないブランチは、push の前に止まる（`.githooks/features`。機能が変わらない変更だけ `MALAKT_FEATURES=ok`）。

## ドキュメントサイト

`docs/` と README から `site/`（SvelteKit + shadcn-svelte）でドキュメントサイトを作り、main に入ると GitHub Pages に出る（`.github/workflows/site.yml`）。

- `docs/` に文書を足したら、`site/src/lib/nav.ts` の並びにも足す。行き先のないリンク・ない画像・並びにない文書があると、`.githooks/site`（verify が呼ぶ）でビルドが止まる。
- `docs/` は GitHub でも読める今の形のまま書く。サイトのための印（frontmatter など）は足さない。

## 保存するものを足す・変えるとき

設定、bot、会話のように、保存して読み直すものを足したり変えたりするときは、同じプルリクエストで次を確かめるテストを足す。

- 保存 → 読み直しで同じものが戻る（閉じる、開き直す、アプリを開き直す）。
- 開いて閉じるだけでは何も変わらない。
- 画面が開いている間に、別の場所（もう 1 つの設定の画面、別ウィンドウ、AI のツール、MCP）が書き換えても、開いたときの古い中身で上書きしない。
- bot ごと・ワークスペースごとのものは、ほかの bot・ワークスペースに出ない、移らない。

bot の保存は `crates/core/tests/bots.rs`、bot の設定の画面と bot ごとの会話は `crates/app/tests/bot_state.rs` が手本。`crates/core/tests/bots.rs` は bot の項目を JSON にして 1 つずつ比べるので、`AiBot` に項目を足したら `single_patches` にその項目の書き換えを足す。
