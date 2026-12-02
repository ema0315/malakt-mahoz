# テストとリリース

## テスト

```sh
mise run test       # ユニットテストとシナリオテスト
mise run test-buttons  # 画面のボタンを全部押すテスト（重いので手で回す）
mise run lint       # 書式と clippy
mise run verify     # 書式、clippy、テストをまとめて（コミットの前の確認）
mise run hooks      # コミットの前に verify を走らせるフックを入れる
mise run mutants    # ミューテーションテスト（cargo-mutants が必要）
mise run coverage   # テストで通っていない行を出す（cargo-llvm-cov が必要）
mise run perf       # 1 万件のタスクで、画面の操作の時間を測る
```

- **ユニットテスト**: 各モジュールの中にあります
- **シナリオテスト**: `crates/core/tests/scenario.rs` は、作成からエクスポート・インポートまでの流れを通します。`crates/app/tests/ui.rs` は、ヘッドレスのウィンドウを実際に開き、クリックと入力で操作して確かめます。`crates/app/tests/ai.rs` は、AI の返事だけを差し替えて、チャット・確認・シェル・別ウィンドウを同じように操作して確かめます。`crates/app/tests/term.rs` と `crates/term/tests/terminal.rs` は、本物のシェルを起こして、ターミナルをキーとマウスで操作して確かめます
- **押しても何も起きないボタン**: ボタンは `crate::press::button` で作ります。押したときの処理（`on_click` か `pop_menu`）を付けるまで画面に置けない型なので、処理のないボタンはビルドが通りません。`Button::new` を直接呼ぶと clippy が止めます（`clippy.toml`）。画面のボタンを実際に全部押す `crates/app/tests/buttons.rs` は重いので、`mise run test` と CI からは外していて、`mise run test-buttons` で手で回します
- **画面の速さ**: `crates/app/tests/perf.rs` は、1 万件のタスクを入れたヘッドレスのウィンドウで、一覧を開く・状態を変える・検索する・詳細を開くなどの時間を出します。重いので `mise run test` と CI からは外していて、`mise run perf` で手で回します。`MALAKT_PERF_TASKS` でタスクの数を、`MALAKT_PERF_ONLY` で測る項目を変えられます
- **かくかく（描き直しの広がり）**: `crates/app/tests/bot_state.rs` の `every_place_streams_without_redrawing_the_rest` は、bot の画面を置ける 5 か所（別のプロセスのウィンドウを含む）で、書きかけの返事が伸びる間に前の発言の行と画面全体を作り直さないこと、返事が終わったら増えた行だけを描くことを、描いた回数（`part::redraw_counts`）で確かめます。`every_place_keeps_still_under_the_pointer` は、毎コマの絵を比べてちらつきを見つけます
- **メインスレッドの詰まりを測る**: `cargo build --release -p malakt-mahoz --features hangs` で作ったアプリを `MALAKT_HANGS=<ファイル>` を付けて起動すると、メインスレッドの仕事（タスク・入力・ウィンドウの描画）の時間を 1 秒ごとにまとめ、4ms 以上かかった仕事を 1 行ずつ JSON で書き出します（`crates/app/src/hangs.rs`）。別のプロセスのウィンドウは、ファイルの名前のうしろに `.<プロセスの番号>` を付けたファイルに書きます。かくかくの原因を、推測ではなく時間で探すときに使います
- **今の挙動を確定させる**: すべてのコードについて、ふつうの使い方の挙動を確定させるテストを書きます。エッジケースのテストは書きません。テストで通っていない行は `mise run coverage` で探します（`cargo install cargo-llvm-cov --locked` と `rustup component add llvm-tools-preview` が要ります。`mise run coverage -p malakt-core` のようにクレートで絞れます）。同じ主体を複数のペインに開いてもペイン同士が同期しないことは、`two_panes_with_the_same_bot_keep_their_own_chats` などのテストで確かめます
- **ドキュメントサイトと API の定義**: `site/tests` と `api/tests` に、Node の標準の `node:test` で書いています（`npm test`）。site のテストは Vite で `site/src` の TypeScript を読み込み、Markdown の変換・リンクの書き換え・検索・ルートの出力を確かめます。api のテストは、小さな TypeSpec を組んで `api/tools.mjs` が作る JSON Schema を確かめます。site のテストは docs/・site/・README を変えたときに `.githooks/site` が、api のテストは `mise run api-check`（verify の中）が走らせます
- **コードにコメントを書かない**: 意図や振る舞いは、テストの名前と中身で説明します。`crates/core/tests/no_comments.rs` の `no_source_file_in_the_repository_has_comments` が、リポジトリのファイル（ベンダーした `vendor/`、Markdown、ライセンスの文、データのファイルを除く）からコメントを探し、見つかればコミットと push の前の確認で止めます。API の定義の説明は、コメントでなく `@doc` で書きます
- **コミットと push の前の確認**: コミットのたびに書式・clippy・全部のテスト（`mise run verify`）が走り、通らなければコミットされません。push の前にも走るので、最新の main に載せ直したあとの形も確かめられます（コミットのときに確かめた中身と同じなら、確かめ直しません）。フックは、アプリを 1 回ビルドすると入ります（`mise run hooks` でも入ります）
- **コミットメッセージ**: `.githooks/commit-msg` がコミットのたびに、メッセージが題の 1 行だけで、箇条書きで区切っていないことを確かめます。push の前の確認も、まだリモートにないコミットを同じように確かめます（`.githooks/one-line-commits`）。フックそのものは `crates/core/tests/one_line.rs` で確かめます
- **CI**: main に入ったものを、Linux・macOS・Windows で全部のテストにかけます。プルリクエストでは動きません。新しい push が来ても走っている実行は取り消さないので、マージが続いても最後まで走ります。ジョブには、ふだんかかる時間の 1.5〜2 倍のタイムアウトがあります
- **保存と読み直し**: `crates/core/tests/bots.rs` は、bot の項目を 1 つずつ書き換えて、その bot のその項目だけが変わることと、データベースを開き直しても戻ることを確かめます。`crates/app/tests/bot_state.rs` は、bot の設定の画面を実際に操作して、書いたものが保存されること、開いて閉じるだけでは何も変わらないこと、AI や別の画面が書き換えた bot を古い中身で上書きしないこと、会話と並列の会話が話した bot にだけ出ることを確かめます
- **ミューテーションテスト**: 週 1 回、cargo-mutants を実行し、生き残ったミュータントを分析してテストを足すプルリクエストを作ります（GitHub Actions の外で、定期実行のタスクとして動かしています）
- **AI シナリオテスト**: 週 1 回、まだ確かめられていない使い方を AI が探し、シナリオテストを足します。不具合を見つけたら issue にします（同じく定期実行のタスクです）

## ビルドと CI の設定

テストで確かめられない設定の理由です。

- **テストのスタック**（`.cargo/config.toml`）: テストのスレッドのスタックを、アプリの画面のスレッド（macOS・Linux はメインスレッド、Windows は `crates/app/build.rs` で合わせる）と同じ 8MB にしています。標準の 2MB だと、デバッグビルドで設定の画面のような大きな描画の関数が続くと、Windows であふれます
- **手元のリリースビルド**（`Cargo.toml` の `profile.release`、`mise run build`）: 1 行変えたあとの作り直しを短くするため、このリポジトリのクレートは 16 個に分けて並列に最適化し、依存クレートをまたぐ LTO はかけません。依存クレートは 1 回しかビルドしないので `codegen-units = 1` のままです。incremental で変えた所だけを最適化し直します（`target/release/incremental` に 2GB ほど使います）
- **配布するビルド**（`profile.dist`、`mise run dist`、リリースの CI）: 全体に LTO をかけ、`codegen-units = 1` で最適化します
- **開発用のビルド**（`profile.dev`）: ディスクを食わないよう、デバッグ情報は行番号だけにし、依存クレートの分は付けません（バックトレースの行番号は出ます）
- **直した UI 部品と GPUI**: `vendor/gpui-component` と `vendor/gpui-pre` を `Cargo.toml` の `patch` で使います。直したところと、版を上げるときの手順は、それぞれの `PATCHES.md` にあります
- **Node**（`mise.toml`）: API の定義からツールの一覧を作るとき（`mise run api`）と、ドキュメントサイトだけで使います。アプリのビルドには要りません
- **`mise run test`**: 1 つのファイルで落ちても、残りのファイルのテストも走らせます（`--no-fail-fast`）。CI の 1 回で、その OS で落ちるものが全部わかります
- **CI のキャッシュ**（`.github/actions/setup`）: テストが落ちたときもビルドしたものを残し、次に依存クレートを全部ビルドし直さないようにします。取り消された実行では残しません。ビルドの途中で止まったキャッシュが先に保存されると、同じキーは上書きされないので、そのあとの実行がずっと依存クレートをビルドし直すことになります
- **CI の配布用のアーカイブ**: テストのときにできたデバッグビルドで組み立てられることを確かめます。`cargo build` し直すと、テスト用の機能を外した gpui を全部ビルドし直すことになります
- **ドキュメントサイトの公開**: 公開用の別のリポジトリのワークフローが、このリポジトリの main とリリースを 5 分ごとに見て、変わっていれば `mise run site-build` で書き出し、Cloudflare Workers に出します。新しい版を公開したときも、更新履歴とダウンロードのリンクを作り直します
- **配布用のアーカイブ**（`scripts/package.sh <バージョン> <名前> <実行ファイル>`）: 名前が `macos-*` なら `.app`、`linux-*` ならメニュー用のファイルとアイコンつき、`windows-*` なら zip にします。署名のないアプリは Apple シリコンで起動できないので、その場かぎりの署名を付けます

## リリース

1. `Cargo.toml` の `[workspace.package]` の `version` を上げ（`Cargo.lock` も更新）、そのプルリクエストを作ります
2. コミットの前の確認（`mise run verify`）が通っていれば、そのままマージします
3. main に入ると「リリース」が動き、3 つの OS でビルドして GitHub Releases に公開します。同じバージョンのリリースがすでにあれば何もしません
4. 公開されると、入れてあるアプリが自動で新しい版になります。自動アップデートは、リリースのファイルの名前（`malakt-mahoz-v<版>-<OS>.tar.gz` / `.zip`）と `SHA256SUMS` を頼りにしているので、`scripts/package.sh` とリリースのワークフローで名前を変えるときは `crates/update` も合わせます
