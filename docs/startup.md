# ログイン時の起動

「設定」の「一般」の「スタートアップ」の「ログインしたときに起動」をオンにすると、PC にログインしたときにアプリが起動します。標準はオフです。

![「設定」の「一般」のスタートアップの項目](images/startup-setting.webp)

| OS | 登録する場所 |
| --- | --- |
| Windows | レジストリの `HKCU\Software\Microsoft\Windows\CurrentVersion\Run` の `Malakt Mahoz` |
| macOS | `~/Library/LaunchAgents/io.github.ema0315.malakt-mahoz.plist`。`.app` を `open -a` で開きます |
| Linux | `~/.config/autostart/io.github.ema0315.malakt-mahoz.desktop` |

- [プロファイル](profiles.md)ごとに登録します。デフォルトでないプロファイルは、Windows では `Malakt Mahoz <ID>`、macOS と Linux では `io.github.ema0315.malakt-mahoz.<ID>` の名前で、`--profile <ID>` を付けて起動します。macOS の `.app` は `open -n` で別のプロセスとして開きます。プロファイルを削除すると、その登録も外します
- 管理者の権限は要りません。自分のユーザーにだけ登録します
- オンかオフかは OS の登録をそのまま出します。Windows のタスク マネージャーの「スタートアップ アプリ」で無効にしたときや、登録を消したときは、アプリの設定でもオフになります。アプリでオンにすると、タスク マネージャーで無効にしたものも有効に戻ります
- 登録するのは、動いているアプリの場所です。macOS では `.app` の場所です。自動アップデートは同じ場所で新しい版に入れ替えるので、更新したあとも同じ登録で起動します
- 登録してある場所にアプリがもうないときは、動かした先で 1 回起動すると、その場所に登録し直します
- macOS で、ダウンロードしたフォルダーから動かしているときは登録できません。「アプリケーション」フォルダーへ移してからオンにしてください
- ログインしたときに起動するのはアプリだけです。[MCP サーバー](mcp.md)の `malakt-mahoz mcp` はこれまでどおりエージェントが起動し、アプリを閉じると一緒に終わります

## AI と MCP からの操作

- アプリの AI bot に「スタートアップに登録して」と頼むと、`set_app_options` の `autostart` で切り替えます
- MCP では `get_autostart` で読み、`set_autostart` に `{"enabled": true}` を渡して切り替えます。`malakt-mahoz call set_autostart '{"enabled":true}'` でも同じです
