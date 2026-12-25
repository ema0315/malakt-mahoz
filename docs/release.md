# リリース

## バージョン

`1.<真ん中>.<yyyymmnn>` の形です。

| 番号 | 変わるとき |
| --- | --- |
| 先頭 | `scripts/version.sh` の `major` を変えたとき。真ん中は 0 に戻ります |
| 真ん中 | 前のリリースのあとに「機能」のラベルのプルリクエストが main に入ったとき |
| 3 つ目 | リリースごと。日本時間の年月と、その月の 2 桁の連番です |

- ラベルは `sh scripts/stack.sh <番号> 機能` か `修正` で付きます
- 番号はリリースのタグから計算します。`Cargo.toml` は変えず、リリースのビルドの中だけで `scripts/version.sh write` が書き換えます
- Android と iPhone のビルドには、最新のリリースの番号が入ります。リリースがなければ連番は 00 です。Android の `versionCode` と iPhone の `CFBundleVersion` は 3 つ目の番号です

## 自動の公開

CI・Mobile・iPhone のどれかが main で通ると `.github/workflows/release.yml` が走り、次をすべて満たすコミットを公開します。

- CI がそのコミットで通っている
- Mobile と iPhone の最新の実行が通り、そのあとに対象のファイルが変わっていない
- まだ公開していない

失敗、キャンセル、Mac が割り当てられなかった実行は、通過として扱いません。

`release.yml` の `AUTO_RELEASE` が `'on'` のときだけ公開します。`'off'` のときは、公開するはずの番号をログに出します。
