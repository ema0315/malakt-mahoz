# テストとリリース

## テスト

```sh
mise run test          # ユニットテストとシナリオテスト
mise run test-buttons  # 画面のボタンを全部押す重いテストを手で回す
mise run lint          # 書式と clippy
mise run verify        # コミットの前の確認。書式、clippy、テストをまとめて走らせる
mise run hooks         # コミットの前に verify を走らせるフックを入れる
mise run mutants       # cargo-mutants でミューテーションテスト
mise run coverage      # cargo-llvm-cov で、テストで通っていない行を出す
mise run perf          # 1 万件のタスクで、画面の操作の時間を測る
```

### ユニットテストとシナリオテスト

ユニットテストは各モジュールの中にあります。

| テスト | 確認すること |
| --- | --- |
| `crates/core/tests/scenario.rs` | 作成からエクスポート・インポートまでの流れを通す |
| `crates/app/tests/ui.rs` | ヘッドレスのウィンドウを実際に開き、クリックと入力で操作して確認する |
| `crates/app/tests/ai.rs` | AI の返事だけを差し替えて、チャット・確認・シェル・別ウィンドウを同じように操作して確認する |
| `crates/app/tests/term.rs`・`crates/term/tests/terminal.rs` | 本物のシェルを起こして、ターミナルをキーとマウスで操作して確認する |
| `site/tests/prose.test.mjs` | ドキュメントサイトの文の検査が、本文の括弧と禁止した言葉を見つけ、コードとリンクの URL を対象から外すことを確認する |

### 押しても何も起きないボタン

ボタンは `crate::press::button` で作ります。`on_click` か `pop_menu` の押したときの処理を付けるまで画面に置けない型なので、処理のないボタンはビルドが通りません。`Button::new` を直接呼ぶと、`clippy.toml` の設定で clippy が止めます。画面のボタンを実際に全部押す `crates/app/tests/buttons.rs` は重いので、`mise run test` と CI からは外していて、`mise run test-buttons` で手で回します。

### 画面の速さ

`crates/app/tests/perf.rs` は、1 万件のタスクを入れたヘッドレスのウィンドウで、一覧を開く・状態を変える・検索する・詳細を開く操作の時間を出します。重いので `mise run test` と CI からは外していて、`mise run perf` で手で回します。`MALAKT_PERF_TASKS` でタスクの数を、`MALAKT_PERF_ONLY` で測る項目を変えられます。

### 描き直しの広がり

`crates/app/tests/bot_state.rs` の `every_place_streams_without_redrawing_the_rest` は、別のプロセスのウィンドウを含む、bot の画面を置ける 5 か所で確認します。書きかけの返事が伸びる間に前の発言の行と画面全体を作り直さないこと、返事が終わったら増えた行だけを描くことを、`part::redraw_counts` の描いた回数で確認します。`every_place_keeps_still_under_the_pointer` は、毎コマの絵を比べてちらつきを見つけます。

### メインスレッドの詰まりを測るテスト

`cargo build --release -p malakt-mahoz --features hangs` で作ったアプリを `MALAKT_HANGS=<ファイル>` を付けて起動すると、タスク・入力・ウィンドウの描画のメインスレッドの仕事の時間を 1 秒ごとにまとめ、4ms 以上かかった仕事を 1 行ずつ JSON で書き出します。これは `crates/app/src/hangs.rs` にあります。別のプロセスのウィンドウは、ファイルの名前のうしろに `.<プロセスの番号>` を付けたファイルに書きます。かくかくの原因を、時間で探すときに使います。

### 今の挙動を確定させるテスト

すべてのコードについて、ふつうの使い方の挙動を確定させるテストを書きます。エッジケースのテストは書きません。テストで通っていない行は `mise run coverage` で探します。これには `cargo install cargo-llvm-cov --locked` と `rustup component add llvm-tools-preview` が要ります。`mise run coverage -p malakt-core` のようにクレートで絞れます。同じ主体を複数のペインに開いてもペイン同士が同期しないことは、`two_panes_with_the_same_bot_keep_their_own_chats` を含むテストで確認します。

### ドキュメントサイトと API の定義のテスト

`site/tests` と `api/tests` に、Node の標準の `node:test` で書いています。`npm test` で走ります。site のテストは Vite で `site/src` の TypeScript を読み込み、Markdown の変換・リンクの書き換え・検索・ルートの出力を確認します。api のテストは、小さな TypeSpec を組んで `api/tools.mjs` が作る JSON Schema を確認します。site のテストは docs/・site/・README を変えたときに `.githooks/site` が走らせ、api のテストは verify の中の `mise run api-check` が走らせます。

### コメントのないコード

意図や振る舞いは、テストの名前と中身で説明します。`crates/core/tests/no_comments.rs` の `no_source_file_in_the_repository_has_comments` が、リポジトリのファイルからコメントを探し、見つかればコミットと push の前の確認で止めます。ベンダーした `vendor/`、Markdown、ライセンスの文、データのファイルは探しません。API の定義の説明は、コメントでなく `@doc` で書きます。

### コミットと push の前の確認

コミットのたびに `mise run verify` の書式・clippy・全部のテストが走り、通らなければコミットされません。push の前にも走るので、最新の main に載せ直したあとの形も確認できます。コミットのときに確認した中身と同じなら、確認し直しません。フックは、アプリを 1 回ビルドするか、`mise run hooks` を走らせると入ります。

### CI

main に入ったものを、Linux・macOS・Windows で全部のテストにかけます。プルリクエストでは動きません。新しい push が来ても走っている実行は取り消さないので、マージが続いても最後まで走ります。ジョブには、ふだんかかる時間の 1.5〜2 倍のタイムアウトがあります。

### 保存と読み直し

`crates/core/tests/bots.rs` は、bot の項目を 1 つずつ書き換えて、その bot のその項目だけが変わることと、データベースを開き直しても戻ることを確認します。`crates/app/tests/bot_state.rs` は、bot の設定の画面を実際に操作して、書いたものが保存されること、開いて閉じるだけでは何も変わらないこと、AI や別の画面が書き換えた bot を古い中身で上書きしないこと、会話と並列の会話が話した bot にだけ出ることを確認します。

### 定期のテスト

ミューテーションテストは週 1 回、cargo-mutants を実行し、生き残ったミュータントを分析してテストを追加するプルリクエストを作ります。AI シナリオテストは週 1 回、まだ確認されていない使い方を AI が探し、シナリオテストを追加します。不具合を見つけたら issue にします。どちらも GitHub Actions の外で、定期実行のタスクとして動かしています。

## ビルドと CI の設定

テストで確認できない設定の理由です。

| 設定 | 場所 | 理由 |
| --- | --- | --- |
| テストのスタック | `.cargo/config.toml` | テストのスレッドのスタックを、アプリの画面のスレッドと同じ 8MB にしています。画面のスレッドは macOS・Linux ではメインスレッドで、Windows では `crates/app/build.rs` で合わせます。標準の 2MB だと、デバッグビルドで設定の画面のような大きな描画の関数が続くと、Windows であふれます |
| 手元のリリースビルド | `Cargo.toml` の `profile.release`、`mise run build` | 1 行変えたあとの作り直しを短くするため、このリポジトリのクレートは 16 個に分けて並列に最適化し、依存クレートをまたぐ LTO はかけません。依存クレートは 1 回しかビルドしないので `codegen-units = 1` のままです。incremental で変えた所だけを最適化し直し、`target/release/incremental` に 2GB ほど使います |
| 配布するビルド | `profile.dist`、`mise run dist`、リリースの CI | 全体に LTO をかけ、`codegen-units = 1` で最適化します |
| 開発用のビルド | `profile.dev` | ディスクを食わないよう、デバッグ情報は行番号だけにし、依存クレートの分は付けません。バックトレースの行番号は出ます |
| 修正した UI 部品と GPUI | `vendor/gpui-component`、`vendor/gpui-pre` | `Cargo.toml` の `patch` で使います。修正したところと、版を上げるときの手順は、それぞれの `PATCHES.md` にあります |
| Node | `mise.toml` | `mise run api` で API の定義からツールの一覧を作るときと、ドキュメントサイトだけで使います。アプリのビルドには要りません |
| `mise run test` | `--no-fail-fast` | 1 つのファイルで落ちても、残りのファイルのテストも走らせます。CI の 1 回で、その OS で落ちるものが全部わかります |
| CI のキャッシュ | `.github/actions/setup` | テストが落ちたときもビルドしたものを残し、次に依存クレートを全部ビルドし直さないようにします。取り消された実行では残しません。ビルドの途中で止まったキャッシュが先に保存されると、同じキーは上書きされないので、そのあとの実行がずっと依存クレートをビルドし直すことになります |
| CI の配布用のアーカイブ | リリースの CI | テストのときにできたデバッグビルドで組み立てられることを確認します。`cargo build` し直すと、テスト用の機能を外した gpui を全部ビルドし直すことになります |
| ドキュメントサイトの公開 | 公開用の別のリポジトリ | 公開用の別のリポジトリのワークフローが、このリポジトリの main とリリースを 5 分ごとに見て、変わっていれば `mise run site-build` で書き出し、Cloudflare Workers に出します。新しい版を公開したときも、更新履歴とダウンロードのリンクを作り直します |
| 配布用のアーカイブ | `scripts/package.sh <バージョン> <名前> <実行ファイル>` | 名前が `macos-*` なら `.app`、`linux-*` ならメニュー用のファイルとアイコンつき、`windows-*` なら zip にします。署名のないアプリは Apple シリコンで起動できないので、その場かぎりの署名を付けます |

## リリース

1. `Cargo.toml` の `[workspace.package]` の `version` を上げ、`Cargo.lock` も更新して、そのプルリクエストを作ります
2. コミットの前の確認の `mise run verify` が通っていれば、そのままマージします
3. main に入ると「リリース」が動き、3 つの OS でビルドして GitHub Releases に公開します。同じバージョンのリリースがすでにあれば何もしません
4. 公開されると、入れてあるアプリが自動で新しい版になります。自動アップデートは、`malakt-mahoz-v<版>-<OS>.tar.gz` / `.zip` のリリースのファイルの名前と `SHA256SUMS` を頼りにしているので、`scripts/package.sh` とリリースのワークフローで名前を変えるときは `crates/update` も合わせます
