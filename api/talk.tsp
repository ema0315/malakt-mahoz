import "./lib.tsp";

using Malakt;

namespace Malakt.Talk;

@doc("発言に添えるファイル。先に会話のファイルの置き場所に入れたもの")
model TalkFile {
  name: string;

  @doc("置き場所の中のパス")
  path: string;

  @doc("中身の SHA-256")
  hash: string;

  mime: string;

  kind: "image" | "pdf" | "text" | "other";

  @doc("バイト数")
  @minValue(0) size: int64;
}

@doc("スレッドの元の発言")
model ThreadOf {
  @doc("元の会話の ID")
  chat: string;

  @doc("元の発言の、会話の中の番号")
  @minValue(0) at: int32;
}

@doc("送った発言の行き先。started=すぐ始めた、routing=続きか並列かを振り分け中、queued=送信待ち、moved=前の発言を移した、stopped=実行を止めた、idle=考え中でないので受け取っていない")
union SentAs {
  "started",
  "routing",
  "queued",
  "moved",
  "stopped",
  "idle",
}

@doc("発言を送った結果")
model Sent {
  state: SentAs;

  @doc("発言の番号。watch の行の id と waiting の id に使う。発言が残らないときは null")
  id: int64 | null;
}

@doc("送信待ち・並列の発言への操作。now=実行を止めてこの発言を送る、parallel=並列にする、cancel=キャンセルする、back=並列から続きに戻す")
union WaitingAct {
  "now",
  "parallel",
  "cancel",
  "back",
}

@doc("ツールの確認への答え。allow=この 1 回を実行、always=この会話では以後も確認せずに実行、deny=実行しない")
union Answer {
  "allow",
  "always",
  "deny",
}

@doc("発言の待ちの状態。routing=振り分け中、queued=送信待ち、parallel=並列で実行中か実行済み、unread=止めたので読んでいない")
union WaitState {
  "routing",
  "queued",
  "parallel",
  "unread",
}

@doc("まだ会話の本筋で読んでいない発言の状態")
model Wait {
  state: WaitState;

  @doc("今できる操作")
  acts: WaitingAct[];

  @doc("並列の題名")
  title?: string;

  @doc("並列の会話の ID")
  chat?: string;

  @doc("並列が終わったか")
  done?: boolean;
}

@doc("手順の状態")
union StepState {
  "running",
  "done",
  "denied",
  "failed",
}

@doc("bot が使ったツール 1 回")
model Step {
  @doc("したことの短い説明")
  text: string;

  state: StepState;

  @doc("失敗の理由")
  detail?: string;
}

@doc("行の種類。user=ユーザーの発言、bot=bot の返事、steps=続けて使ったツール、notice=知らせ、error=失敗")
union RowKind {
  "user",
  "bot",
  "steps",
  "notice",
  "error",
}

@doc("会話の 1 行")
model Row {
  kind: RowKind;

  @doc("会話の中の番号。react・edit の at に使う")
  @minValue(0) at: int32;

  @doc("本文。steps では空")
  text: string;

  @doc("ユーザーの発言の番号。say・steer が返したもの")
  id?: int64;

  @doc("say・steer に渡した mark")
  mark?: string;

  @doc("添えたファイル")
  files?: TalkFile[];

  @doc("使ったツール")
  steps?: Step[];

  @doc("まだ読んでいない発言だけにある")
  wait?: Wait;

  @doc("ユーザーが付けたリアクションの絵文字")
  reactions?: string[];

  @doc("bot が付けたリアクションの絵文字")
  bot_reactions?: string[];
}

@doc("答えを待っているツールの確認")
model Ask {
  @doc("確認の番号。decide に渡す")
  id: int64;

  tool: string;

  @doc("確認の文")
  text: string;

  @doc("コマンドを動かす PC の名前")
  pc?: string;
}

@doc("会話の状態")
model ChatState {
  @doc("変わるたびに増えるバージョン")
  version: int64;

  chat: string;

  @doc("bot の ID")
  bot: string;

  @doc("実行中か")
  running: boolean;

  rows: Row[];

  @doc("書きかけの返事。なければ空")
  writing: string;

  @doc("待っている確認。なければ null")
  ask: Ask | null;
}

@doc("bot に発言を送る。会話がなければ chat の ID で作る。考え中なら steer と同じに扱う。")
op say(
  @doc("会話の ID") chat: string,
  @doc("bot の ID") bot: string,
  @doc("本文。files があれば空でもよい") text: string,
  files?: TalkFile[],
  @doc("会話で開いているワークスペースの ID") workspace?: string,
  @doc("スレッドとして始めるときの元の発言") thread?: ThreadOf,
  @doc("送った側が行を見分けるための印。watch の行にそのまま返る") mark?: string,
): Sent;

@doc("考え中の会話に発言を追加する。続きにするか並列にするかはアプリが決める。考え中でなければ送らずに idle を返す。")
op steer(
  @doc("会話の ID") chat: string,
  @doc("本文。files があれば空でもよい") text: string,
  files?: TalkFile[],
  @doc("true なら、実行を止めてすぐに送る。標準は false") now?: boolean,
  @doc("送った側が行を見分けるための印。watch の行にそのまま返る") mark?: string,
): Sent;

@doc("送信待ち・並列の発言を操作する。もう送った発言なら失敗する。")
op waiting(
  @doc("会話の ID") chat: string,
  @doc("発言の番号") id: int64,
  act: WaitingAct,
): void;

@doc("実行を止める。送信待ちの発言は読まれずに残り、次の発言のときに bot に伝わる。")
op stop(@doc("会話の ID") chat: string): void;

@doc("ツールの確認に答える。もう終わった確認なら失敗する。")
op decide(
  @doc("会話の ID") chat: string,
  @doc("確認の番号") ask: int64,
  answer: Answer,
): void;

@doc("行にリアクションを付ける。同じ絵文字をもう一度送ると外す。")
op react(
  @doc("会話の ID") chat: string,
  @doc("行の番号") @minValue(0) at: int32,
  emoji: string,
): void;

@doc("自分の発言を書き換える。bot が読み直して答え直す。")
op edit(
  @doc("会話の ID") chat: string,
  @doc("行の番号") @minValue(0) at: int32,
  text: string,
): void;

@doc("ユーザーが選んだ会話を削除する。")
op delete_chat(@doc("会話の ID") chat: string): void;

@doc("会話の状態を購読する。すぐに今の状態を返し、変わるたびに新しい状態を返す。")
op watch(
  @doc("会話の ID") chat: string,
  @doc("持っている状態のバージョン。渡すと、これより新しい状態だけを返す") after?: int64,
): ChatState;
