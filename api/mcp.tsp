import "./lib.tsp";

using Malakt;

namespace Malakt.Mcp;

@doc("スタートアップの設定を読む。スタートアップは、OS にログインしたときに malakt-mahoz のアプリを起動する設定。available が false なら、この OS では登録できない。")
op get_autostart(): void;

@doc("スタートアップの設定を変える。スタートアップは、OS にログインしたときに malakt-mahoz のアプリを起動する設定。enabled が true で登録、false で外す。undo では戻らないので、戻すときはもう一度呼ぶ。")
op set_autostart(enabled: boolean): void;

@doc("アプリのウィンドウを常に最前面に表示しているかを読む。task はいちばん最近使ったタスクの画面のウィンドウ、pomodoro はポモドーロ、timer はタイマー、chat は AI bot だけのウィンドウ、shell はシェルだけのウィンドウ。開いていないウィンドウは、次に開いたときの状態。")
op get_on_top(): void;

@doc("アプリのウィンドウを常に最前面に表示するか、元に戻す。on が true で最前面、false で元に戻す。window は get_on_top と同じで、標準は task。アプリが 2 秒以内に切り替える。開いていないウィンドウは、次に開いたときに最前面に出す。undo では戻らないので、戻すときはもう一度呼ぶ。")
op set_on_top(on: boolean, window?: Malakt.App.OnTopWindow): void;

@doc("このサーバーからの直前の変更を 1 つ元に戻す。続けて呼ぶと、さらに前の変更を戻す。")
op undo(): void;

@doc("undo で戻した変更をやり直す。")
op redo(): void;
