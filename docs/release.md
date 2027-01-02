# リリース

## バージョン

`2.<真ん中>.<yyyymmnn>` の形です。

| 番号 | 変わるとき |
| --- | --- |
| 先頭 | `scripts/version.sh` の `major` を変えたとき。真ん中は 0 に戻ります |
| 真ん中 | 前のリリースのあとに「機能」のラベルのプルリクエストが main に入ったとき |
| 3 つ目 | リリースごと。日本時間の年月と、その月の 2 桁の連番です |

- ラベルは `sh scripts/stack.sh <番号> <分類>` で付きます

| 分類 | 対象 | 真ん中の番号 |
| --- | --- | --- |
| 機能 | 前のバージョンに戻したときに、DB などの保存したデータに影響がある変更 | 上がる |
| 改善 | 影響がない追加や変更 | 上がらない |
| 修正 | 影響がない不具合の直し | 上がらない |

- 番号はリリースのタグから計算します。`Cargo.toml` は変えず、リリースのビルドの中だけで `scripts/version.sh write` が書き換えます
- Android と iPhone の CI のビルドには、最新のリリースの番号が入ります。リリースに入れる IPA には、そのリリースの番号が入ります。リリースがなければ連番は 00 です。Android の `versionCode` と iPhone の `CFBundleVersion` は 3 つ目の番号です

## 自動の公開

main の CI・Mobile・iPhone のどれかが終わるたびに `.github/workflows/release.yml` が走り、次をすべて満たすコミットを公開します。

- CI がそのコミットで通っている
- Mobile と iPhone の全テストの最新の実行が通り、そのあとに対象のファイルが変わっていない。英語の画面の実行と、テストを選んだ実行は、結果によらず判定に使わない
- まだ公開していない

失敗、キャンセル、Mac が割り当てられなかった実行は、通過として扱いません。

`GITHUB_TOKEN` は、main と `.github/workflows/` が違うコミットにタグもリリースも作れません。そのため、ビルドの前に `v<番号>` と `v<番号>.pending` のタグを作り、ビルドのあとに、そのタグからリリースを作って `.pending` を消します。

- `.pending` があるバージョンは、番号の計算に使いません
- 公開できずに残ったタグと下書きは、次の `release.yml` の実行が消します

公開のあとに、ドキュメントサイトのデプロイを起動します。トークンは GitHub App から作ります。シークレット `SITE_APP_ID` は App ID、`SITE_APP_KEY` は秘密鍵の PEM です。App はサイトのリポジトリにインストールして、Actions への書き込みを許可します。

`release.yml` の `AUTO_RELEASE` が `'on'` のときだけ公開します。`'off'` のときは、公開するはずの番号をログに出します。

## 配布物

| ファイル | 中身 |
| --- | --- |
| `malakt-mahoz-v<番号>-linux-x86_64.tar.gz` | Linux |
| `malakt-mahoz-v<番号>-macos-aarch64.tar.gz` | macOS |
| `malakt-mahoz-v<番号>-windows-x86_64.zip` | Windows |
| `malakt-mahoz-v<番号>-windows-x86_64.msi` | Windows のインストーラー。zip と同じ中身を管理者の権限なしで入れます |
| `malakt-mahoz-v<番号>-ios-arm64.ipa` | iPhone。未署名なので、入れる前に署名します |
| `malakt-mahoz-v<番号>-android-arm64.apk` | Android 8.0 以降。動作を保証するのは Android 17 以降。リリース用の鍵で署名済みです |
| `minimum-os` | macOS のバージョンと Linux の glibc の下限。`packaging/minimum-os` のコピーです |
| `SHA256SUMS` | 全部のファイルのハッシュ |

IPA は、main の iPhone の CI が作った未署名のビルドに `scripts/ipa.sh` でリリースの番号を入れて作ります。そのビルドの保存期間が切れていれば、手元の Mac のランナーでビルドします。IPA を作れなかったときは、ログにエラーを出して IPA なしで公開します。

msi は `scripts/msi.sh` が公開する zip から WiX Toolset 3.14 で作ります。作れなかったときは、ログにエラーを出して msi なしで公開します。

- 入れる場所は `%LOCALAPPDATA%\Programs\Malakt Mahoz` です。`install.ps1` と同じで、スタートメニューと PATH にも入ります
- アンインストールしても、ユーザーのデータは残ります
- 自動アップデートがファイルを入れ替えるので、msi の修復は断ります
- msi のバージョンは 3 つ目が 65535 までなので、`scripts/version.sh msi` が `((西暦 - 2026) × 12 + 月 - 1) × 100 + 連番` にします
- 同じか新しいバージョンの msi で上書きできます。古いバージョンの msi は断ります
- アーリー版の msi のバージョンは、アプリに表示する公開中の番号です
- 公開済みのリリースの msi は、`.github/workflows/msi.yml` が zip から作り、インストール・起動・上書き・アンインストールを確かめてから `.sha256` と一緒に載せます

APK は `crates/mobile/android/build.sh release` でビルドし、`scripts/apk.sh` で署名します。鍵は GitHub Actions のシークレットから読みます。`ANDROID_KEY` は PKCS12 を base64 にした値、`ANDROID_KEY_PASSWORD` はそのパスワードです。鍵が変わると、入れてあるアプリを上書き更新できません。シークレットがないときと APK を作れなかったときは、ログにエラーを出して APK なしで公開します。

macOS 版は手元の Mac のランナーでビルドします。Mac が寝ている間は公開を待ち、24 時間で打ち切られます。打ち切られたコミットは公開されず、次に `release.yml` が走ったときの main を公開します。

Linux 版は Ubuntu 24.04 でビルドします。glibc 2.39 以降で動きます。

動作を保証する OS は README に書きます。自動アップデートとインストールを止める下限は `packaging/minimum-os` で、アプリが起動できるバージョンを書きます。

## アーリー版

main のコミットで、その OS のテストジョブ（clippy と `mise run test`。Linux と Windows は 2 つ）がすべて通ると、`ci.yml` がその OS の分だけ `.github/workflows/early.yml` を起動します。書式の確認やベンチマークやほかの OS の結果は条件にしません。iPhone は `ios.yml` が main で通ると起動し、未署名の IPA を載せます。入れる前に署名します。通常版と同じ設定でビルドし、コミットと OS ごとのプレリリースに載せます。「アーリーアップデート」をオンにしたアプリが読みます。

| 項目 | 形 |
| --- | --- |
| タグ | `v<次のバージョン>-<OS>.rc-<連番>`。OS は `linux`・`macos`・`windows`・`ios`。連番はバージョンと OS ごとに 1 から。公開済みのコミットはそのバージョン。latest にしない |
| ファイル | `malakt-mahoz-early-<OS>.tar.gz`（Windows は `.zip`、iPhone は `.ipa`）。中身の並びは通常版と同じ |
| インストーラー | Windows は `malakt-mahoz-early-windows-x86_64.msi` も載せる |
| ハッシュ | ファイル名に `.sha256` を足した `sha256sum` の形式 |
| 下限 | `minimum-os` |

- ビルドには `MALAKT_COMMIT`（40 桁）と `MALAKT_BASE_VERSION`（公開中の番号）と `MALAKT_EARLY`（タグから `v` を除いた表記）を渡します
- 「バージョン」の表示は、アーリー版がタグ（`v` と `MALAKT_EARLY`）、リリースが番号です。押すと GitHub のリリースのページを開きます
- IPA の番号は、`scripts/ipa.sh` がアプリの中の `version` にも書きます。iPhone はこの番号を表示して、新旧の判定に使います
- コミットはプレリリースの `target_commitish` で読みます
- プレリリースは、ビルドの前に配布物なしで作ります。配布物がないプレリリースは、アプリが読みません。ビルドできなかったときは消します
- ビルドの前に main の `.github/workflows/` が変わっていたコミットは、アーリー版を作りません
- 新旧は GitHub の compare API で、main のコミットの前後を比べます。今のビルドより後のものだけを取ります
- アーリー版から通常版へは、今のコミットを含むリリースが出てから移ります
- 取るアーリー版のコミットを含むリリースがあれば、そのリリースを取ります
- 待ちは OS ごとに最新の 1 件だけです
- Rust のキャッシュはリリースのものを読み、保存しません
- macOS は手元の Mac がほかのジョブに使われていない間にビルドします。ほかのジョブが待ち始めると止めて、あとでやり直します。待っているジョブは GitHub の API（<https://docs.github.com/en/rest/actions/workflow-runs>）で調べます
- 配布物があるプレリリースとタグは消しません
- バージョンの計算、リリースの判定、インストールのスクリプト、通常版の更新の確認は `.rc-` のタグを使いません
