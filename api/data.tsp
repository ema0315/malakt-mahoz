import "./lib.tsp";

using Malakt;

namespace Malakt.Data;

/** 担当者の役（RACI）。R=実行責任者、A=説明責任者（1 つのタスクに 1 人まで）、C=相談先、I=報告先 */
union Role {
  "R",
  "A",
  "C",
  "I",
}

/** タスクの担当者 1 人と役 */
@closed
model Assignee {
  /** 担当者の ID か名前（敬称は付けない） */
  person: string;

  /**
   * 役。
   * R=実行責任者、A=説明責任者（1 つのタスクに 1 人まで）、C=相談先、I=報告先。
   * 省くと、もう担当の人は今の役のまま、新しい人は R
   */
  roles?: Role[];
}

/** 期限の何分前に知らせるか（時刻つきの期限）。上限は malakt_core::alert::MAX_MINUTES */
@minValue(0)
@maxValue(40320)
scalar AlertMinutes extends int32;

/** 期限の何日前に知らせるか（日付だけの期限）。上限は malakt_core::alert::MAX_DAYS */
@minValue(0)
@maxValue(28)
scalar AlertDays extends int32;

/** 曜日。0 = 月 … 6 = 日 */
@minValue(0)
@maxValue(6)
scalar Weekday extends int32;

/** ポモドーロの段の分数。範囲は malakt_core::pomodoro::MIN_MINUTES〜MAX_MINUTES */
@minValue(1)
@maxValue(180)
scalar PomodoroMinutes extends int32;

/** 作業・休憩を始めたときに、OS で再生中の音楽をどうするか */
union PomodoroMedia {
  "none",
  "play",
  "pause",
}

/** タスクの繰り返し */
model RepeatRule {
  unit: "day" | "week" | "month" | "year";

  /** 何日・何週間・何か月・何年ごとか（標準は 1） */
  @minValue(1) @maxValue(99) every?: int32;

  /** unit が week のときの曜日。0 = 月 … 6 = 日。省くと起点の曜日 */
  weekdays?: Weekday[];

  /** 数え始めの日 YYYY-MM-DD。毎月・毎年の日付になる。省くとタスクの開始日か期限（なければ今日） */
  from?: string;

  /** 次の回を作る時刻 HH:MM。空で 0:00 */
  time?: string;
}

/** 定時タスクを作る時刻の決まり */
model ScheduleRule {
  unit: "day" | "week" | "month" | "year";

  /** 何日・何週間・何か月・何年ごとか（標準は 1） */
  @minValue(1) @maxValue(99) every?: int32;

  /** unit が week のときの曜日。0 = 月 … 6 = 日。省くと起点の曜日 */
  weekdays?: Weekday[];

  /** 数え始めの日 YYYY-MM-DD。毎月・毎年の日付になる。省くと今日（変えるときは今の起点） */
  from?: string;

  /** タスクを作る時刻 HH:MM。空で 0:00 */
  time?: string;
}

/** 所要時間の基準。所要時間はこの始まりから終わりまでの時計の経過 */
@closed
model TimeBasis {
  /** 作った時 / 担当が付いた時 / 進行中にした時 / 開始日 / タスクに付けた GitHub の PR を作った時 */
  start: "created" | "assigned" | "in_process" | "start_date" | "pr_opened";

  /** 完了にした時 / 自分の分を完了にした時 / PR に作った人以外が初めてレビューした時 / PR をマージした時。PR の時刻はアプリが gh で読む。PR の時刻がないまま完了にしたタスクは完了にした時まで */
  end: "completed" | "self_done" | "pr_reviewed" | "pr_merged";
}

/** 期限をいつ知らせるか */
model DueAlerts {
  /** 時刻つきの期限の何分前か。[] で知らせない、null で標準 */
  timed_minutes?: AlertMinutes[] | null;

  /** 日付だけの期限の何日前か。[] で知らせない、null で標準 */
  date_days?: AlertDays[] | null;
}

/** タスクの項目。作るときと書き換えるときで同じ */
model TaskFields {
  title?: string;
  description?: string;

  /** 未着手 / 進行中 / 完了 / 中止 */
  status?: "needs_action" | "in_process" | "completed" | "cancelled";

  priority?: "none" | "high" | "mid" | "low";

  /** 開始日 YYYY-MM-DD。時刻つきなら YYYY-MM-DD HH:MM。null でなくす */
  start?: string | null;

  /** 期限 YYYY-MM-DD。時刻つきなら YYYY-MM-DD HH:MM。null でなくす */
  due?: string | null;

  /** 進捗 */
  @minValue(0) @maxValue(100) percent?: int32;

  /** 親のタスクの ID（サブタスクにする） */
  parent_id?: string | null;

  /** 担当者の ID。追加した人の役は R。役も決めるときは assignees を使う */
  assignee_ids?: string[];

  /**
   * 担当者と役（RACI）。
   * 渡すと担当者がこの並びになる（assignee_ids と一緒には渡さない）。
   * person は担当者の ID か名前。
   * 登録されていない名前は、その場で担当者に登録する。
   * ほかのサービスと同期しているタスクでは、役は変えずに担当だけを決める
   */
  assignees?: Assignee[];

  /** ラベルの名前 */
  categories?: string[];

  /** タスクに付ける URL。渡すと URL がこの並びになる（追加だけなら add_urls） */
  urls?: string[];

  /** 今の URL の後ろに追加する URL。同じものは追加しない */
  add_urls?: string[];

  /** 外す URL */
  remove_urls?: string[];

  /**
   * 予想工数。
   * 月・日・時間・分を組み合わせて書く（「1日3時間」「90分」「1.5h」「2週間」「1か月」「P1DT3H」）。
   * 単位のない数は時間。
   * null か空でなくす
   */
  estimate?: string | null;

  /** このタスクの所要時間の基準。null でワークスペースか全体の標準に合わせる */
  time_basis?: TimeBasis | null;
}

/** 定時タスクの項目。作るときと書き換えるときで同じ */
model ScheduleFields {
  /** 作るタスクのタイトル（200 文字まで） */
  title?: string;

  /** いつタスクを作るか */
  schedule?: ScheduleRule;

  /** 作ったタスクで AI に頼むこと。空で頼まない */
  ai_instruction?: string;

  /** false で止める */
  enabled?: boolean;

  /** 作るタスクの説明。null でワークスペースの既定値 */
  description?: string | null;

  /** 作るタスクの状態。未着手 / 進行中 / 完了 / 中止 */
  status?: "needs_action" | "in_process" | "completed" | "cancelled";

  /** 作るタスクの優先度。null でワークスペースの既定値 */
  priority?: "none" | "high" | "mid" | "low" | null;

  /** 開始日を作った日の何日後にするか（0 で当日）。null で開始日なし */
  @minValue(0) @maxValue(36500) start_days?: int32 | null;

  /** 開始日の時刻 HH:MM。null か空で日付だけ */
  start_time?: string | null;

  /** 期限を作った日の何日後にするか（0 で当日）。null でワークスペースの既定値 */
  @minValue(0) @maxValue(36500) due_days?: int32 | null;

  /** 期限の時刻 HH:MM。null か空で日付だけ */
  due_time?: string | null;

  /** 作るタスクの、期限をいつ知らせるか（set_due_alerts と同じ）。null で全体の標準 */
  due_alerts?: DueAlerts | null;

  /** 作るタスクの進捗 */
  @minValue(0) @maxValue(100) percent?: int32;

  /** 親のタスクの ID（作るタスクをそのサブタスクにする）。null で親なし */
  parent_id?: string | null;

  /** 作るタスクの担当者の ID。[] でワークスペースの既定値。追加した人の役は R。役も決めるときは assignees を使う */
  assignee_ids?: string[];

  /**
   * 作るタスクの担当者と役（RACI）。
   * 渡すと担当者がこの並びになる（assignee_ids と一緒には渡さない）。
   * person は担当者の ID か名前。
   * 登録されていない名前は、その場で担当者に登録する。
   * ほかのサービスと同期しているタスクでは、役は変えずに担当だけを決める
   */
  assignees?: Assignee[];

  /** 作るタスクのラベル。null でワークスペースの既定値 */
  categories?: string[] | null;

  /** 作るタスクに付ける URL。渡すと URL がこの並びになる（追加だけなら add_urls） */
  urls?: string[];

  /** 今の URL の後ろに追加する URL。同じものは追加しない */
  add_urls?: string[];

  /** 外す URL */
  remove_urls?: string[];

  /** 作るタスクを、入れるワークスペースのほかにも出すワークスペース（link_task と同じ）。null でワークスペースの既定値 */
  linked_workspace_ids?: string[] | null;

  /** 作るタスクのサブタスクのタイトル（10000 件まで）。渡すとこの並びになる */
  subtasks?: string[];

  /**
   * 作るタスクの予想工数。
   * 月・日・時間・分を組み合わせて書く（「1日3時間」「90分」「1.5h」「2週間」「1か月」「P1DT3H」）。
   * 単位のない数は時間。
   * null か空でなくす
   */
  estimate?: string | null;

  /** 作るタスクの所要時間の基準。null でワークスペースか全体の標準に合わせる */
  time_basis?: TimeBasis | null;
}

/**
 * ワークスペース（タスクをまとめる単位。入れ子にできる）の一覧を返す。
 * recent_tasks は、そのワークスペースに最近作ったタスクの名前（新しい順に 8 件まで）。
 */
op list_workspaces(): void;

/**
 * 担当者の一覧を返す。
 * workspace_ids が空の人はすべてのワークスペースで、そうでない人はそのワークスペース（とサブワークスペース）で選べる。
 */
op list_people(): void;

/** タスクの一覧を返す。workspace_id を省くと全部、"unfiled" でどのワークスペースにも入っていないもの。 */
op list_tasks(
  workspace_id?: string,

  /** 検索の言葉。タイトル・説明・ラベル・担当者・URL・コメント・添付のファイル名・アーティファクトの題の部分一致。空白で区切ると、全部の語を含むものだけ */
  query?: string,

  /** 完了・中止も含める（標準は含めない） */
  include_done?: boolean,
): void;

/** タスク 1 件の内容と、コメント、サブタスク、添付、変更履歴を返す。 */
op get_task(id: string): void;

/**
 * ワークスペース 1 つの中身を返す。
 * 上からの道筋、サブワークスペース（入れ子の全部）とそれぞれのタスクの数、サブワークスペースも含めたタスクの一覧。
 * 多いときはタスクの一部だけを返す（tasks_total と tasks_shown を見る）。
 */
op get_workspace(
  id: string,

  /** 完了・中止のタスクも一覧に含める（標準は含めない） */
  include_done?: boolean,
): void;

/** タスクを作る。workspace_id を省くと、どのワークスペースにも入れない（入れ先の決め方は最初の指示を見る）。 */
@writes
op create_task(
  title: string,
  ...OmitProperties<TaskFields, "title">,
  workspace_id?: string,
): void;

/** タスクを書き換える。渡した項目だけが変わる。 */
@writes
op update_task(...TaskFields, id: string): void;

/**
 * タスクの担当者 1 人の役（RACI）を決める。
 * 担当でない人は担当に加える。
 * person は担当者の ID か名前。
 * 登録されていない名前は、タスクのワークスペースの担当者としてその場で登録する。
 * ほかのサービスと同期しているタスク（synced_with のあるタスクやワークスペース）では、役は変えずに担当だけを加える。
 */
@writes
op set_assignee(
  task_id: string,

  /** 担当者の ID か名前（敬称は付けない） */
  person: string,

  /**
   * 役。
   * R=実行責任者、A=説明責任者（1 つのタスクに 1 人まで）、C=相談先、I=報告先。
   * A を付けると、ほかの人の A は外れる。
   * 空にすると担当から外す
   */
  roles: Role[],
): void;

/**
 * 担当者 1 人の「自分の分」の完了を付ける・外す。
 * 自分の分もほかの人の分も変えられる。
 * 全員の分がそろうとタスクが完了になる。
 * 完了したタスクで誰かの分を外すと、タスクは進行中に戻る。
 */
@writes
op set_assignee_done(
  task_id: string,

  /** タスクの担当者の ID か名前（敬称は付けない） */
  person: string,

  /** true で完了にする、false で完了を外す */
  done: boolean,
): void;

/** タスクを別のワークスペースへ移す。workspace_id が null なら、どこにも入れない。 */
@writes
op move_task(id: string, workspace_id: string | null): void;

/** タスクを削除する。元に戻せないので、実行の前にユーザーに確認が出る。 */
@writes
@confirm
op delete_task(id: string): void;

/**
 * タスクにコメントを書く。
 * 書くのは、あとでタスクを読む人に要る事実だけ（決まったこと、分かったこと、変わった状態、次にすること）。
 * 「確認しました」「レビューしました」のように作業をしたことだけを伝える文と、「まだ〜していません」のようにしていないことは書かない。
 * 書く事実がなければ呼ばない。
 */
@writes
op add_comment(
  task_id: string,
  body: string,

  /** 返信するレビューのスレッドのルートのコメントの ID */
  reply_to?: string,

  /** レビューコメント（返信と解決ができるスレッド）にする */
  review?: boolean,

  /** run_agent の結果を書くコメントなら、その結果の session_id。コメントに、その会話の続きを開くボタンが付く */
  session_id?: string,
): void;

/**
 * ほかのツールのタスクを取り込む。
 * source が file なら、path のファイル（Notion の「Markdown & CSV」の zip か CSV、Redmine・Backlog・ClickUp の CSV。形式は中身で見分ける）を読む。path は絶対パス（先頭の ~ はホーム）。
 * base_url は Redmine・Backlog のサーバーの URL（あれば、チケットの URL をタスクの URL 欄に入れる）。
 * source が slack_reminders なら Slack のリマインダー、slack_list なら list（Slack リストの URL か ID）の項目を、ユーザーの Slack CLI（slack-cli）で読む。
 * workspace_id を省くと、取り込み元の名前で新しいワークスペースを作って入れる。
 * 前に取り込んだもの（同じ元の ID）は新しく作らない。読めない行が 1 つでもあれば、何も取り込まない。
 */
@writes
@localFiles
op import_tasks(
  source: "file" | "slack_reminders" | "slack_list",
  path?: string,
  base_url?: string,
  list?: string,
  workspace_id?: string,
): void;

/** ワークスペースを作る。parent_id を渡すと、その中に作る。 */
@writes
op create_workspace(name: string, parent_id?: string): void;

/**
 * 担当者を登録する。
 * workspace_id を渡すと、そのワークスペース（のいちばん上の親とサブワークスペース）で選べる担当者になり、省くとすべてのワークスペースで選べる担当者になる。
 */
@writes
op create_person(name: string, workspace_id?: string): void;

/**
 * ワークスペースの名前を変える、別のワークスペースの中へ移す、並び順を変える。
 * parent_id が null なら、いちばん上に出す。
 * index は、同じ親の中で何番目に置くか（0 が先頭。
 * 自分を除いて数え、多すぎると末尾）。
 * 渡した項目だけが変わる。
 */
@writes
op update_workspace(
  id: string,
  name?: string,
  parent_id?: string | null,
  @minValue(0) index?: int32,
): void;

/** ワークスペースを、サブワークスペースとタスクごと削除する。元に戻せないので、実行の前にユーザーに確認が出る。 */
@writes
@confirm
op delete_workspace(id: string): void;

/**
 * 担当者の名前とメモを変える。
 * workspace_ids で使うワークスペースを決める（空の配列で、すべてのワークスペースで使う）。
 * 渡した項目だけが変わる。
 */
@writes
op update_person(
  id: string,
  name?: string,
  note?: string,
  workspace_ids?: string[],
): void;

/** 担当者を削除する（担当から外れるだけで、タスクは残る）。元に戻せないので、実行の前にユーザーに確認が出る。 */
@writes
@confirm
op delete_person(id: string): void;

/** コメントを書き直す、ピン留めする・外す、レビューのスレッドを解決済みにする・戻す。渡した項目だけが変わる。 */
@writes
op update_comment(
  id: string,
  body?: string,
  pinned?: boolean,

  /** レビューのスレッドのルートのコメントだけ */
  resolved?: boolean,
): void;

/** コメントを削除する。元に戻せないので、実行の前にユーザーに確認が出る。 */
@writes
@confirm
op delete_comment(id: string): void;

/**
 * タスクを、入っているワークスペースのほかのワークスペースにも出す（同期する）。
 * linked が false なら、そのワークスペースから外す。
 */
@writes
op link_task(id: string, workspace_id: string, linked: boolean): void;

/** タスクを手動の順（並び順「手動の順」）で、渡した ID の順に並べる。 */
@writes
op reorder_tasks(ids: string[]): void;

/** ユーザーの PC のファイルをタスクに添付する。path はファイルの絶対パス（先頭の ~ はホーム）。1 ファイル 10 MiB まで。 */
@writes
@localFiles
op add_attachment(task_id: string, path: string): void;

/** 添付を削除する。元に戻せないので、実行の前にユーザーに確認が出る。 */
@writes
@confirm
op delete_attachment(id: string): void;

/**
 * タスクの完了チケット（ほかの人が malakt-mahoz redeem で完了を報告するための文字列）を発行して返す。
 * person_id はだれの分として報告するか（省くと自分）。
 */
@writes
op issue_ticket(task_id: string, person_id?: string): void;

/** タスクの、まだ使われていない完了チケットをすべて取り消す。元に戻せないので、実行の前にユーザーに確認が出る。 */
@writes
@confirm
op revoke_tickets(task_id: string): void;

/**
 * タスクに使われているラベルの一覧を返す。ラベルはワークスペースごと（いちばん上の親ワークスペースと、その中のサブワークスペースで共有）。
 * workspace_id を渡すとそのワークスペースのラベルの配列、"unfiled" でどのワークスペースにも入っていないタスクのラベル。
 * 省くと、いちばん上のワークスペースごとに { workspace_id, workspace, categories } を並べて返す。
 * タスクにラベルを付けるときは、そのタスクのワークスペースのラベルから選ぶ。
 */
op list_categories(workspace_id?: string): void;

/** 通知（ベルの一覧）を新しい順に返す。 */
op list_notices(@minValue(1) @maxValue(200) limit?: int32): void;

/** 通知を既読にする。ids を省くと、すべて既読にする。 */
@writes
op mark_notices_read(ids?: string[]): void;

/** ワークスペースの基準日と、タスクを追加したときに入る値（既定値）を返す。 */
op get_workspace_settings(id: string): void;

/** ワークスペースの基準日と、タスクを追加したときに入る値を変える。渡した項目だけが変わる。 */
@writes
op update_workspace_settings(
  id: string,

  /** 基準日（開催日など）YYYY-MM-DD。null でなくす */
  date?: string | null,

  assignee_ids?: string[],

  /** 期限の決め方。なし / 基準日からの日数 / 決まった日 */
  due?: "none" | "relative" | "fixed",

  /** due が relative のとき、基準日からの日数（負は前） */
  due_days?: int32,

  /** due が fixed のときの日付 YYYY-MM-DD */
  due_date?: string,

  /** 期限の時刻 HH:MM。空で日付だけ */
  due_time?: string,

  /** null で指定なし */
  priority?: "none" | "high" | "mid" | "low" | null,

  /** ラベルの名前 */
  categories?: string[],

  /** 説明の雛形 */
  description?: string,

  /** 追加したタスクを一緒に表示するワークスペース */
  link_workspace_ids?: string[],

  /** このワークスペースのタスクでターミナルを開くフォルダー。空で消す */
  terminal_dir?: string,
): void;

/**
 * AI のルール（ユーザーが決めた、AI がいつも従う指示）の一覧を返す。
 * workspace_id を省くと、すべてのワークスペースで使うグローバルのルールと、ワークスペースごとのルールをすべて返す。
 * ワークスペースのルールは、そのワークスペースとサブワークスペースで使う。
 */
op list_ai_rules(workspace_id?: string): void;

/**
 * AI のルールを追加する。
 * workspace_id を省くとグローバル（すべてのワークスペース）、渡すとそのワークスペースとサブワークスペースで使う。
 */
@writes
op create_ai_rule(
  /** 名前（100 文字まで） */
  name?: string,

  /** AI への指示（4000 文字まで） */
  body?: string,

  /** false で使わない */
  enabled?: boolean,

  /** 使う場面。いつも / ユーザーとのチャットだけ / 自動の処理（新しいタスクを整える、コメントから更新、定期チェック）だけ */
  apply?: "always" | "chat" | "auto",

  workspace_id?: string,
): void;

/** AI のルールを変える。渡した項目だけが変わる。 */
@writes
op update_ai_rule(
  /** 名前（100 文字まで） */
  name?: string,

  /** AI への指示（4000 文字まで） */
  body?: string,

  /** false で使わない */
  enabled?: boolean,

  /** 使う場面。いつも / ユーザーとのチャットだけ / 自動の処理（新しいタスクを整える、コメントから更新、定期チェック）だけ */
  apply?: "always" | "chat" | "auto",

  id: string,
): void;

/** AI のルールを削除する。使わないだけなら update_ai_rule で enabled を false にする。 */
@writes
op delete_ai_rule(id: string): void;

/** アーティファクトの中身の書き換え 1 つ */
@closed
model ArtifactEdit {
  /** 今の中身にある文字列。ちょうど 1 か所にあること */
  old: string;

  /** 置き換える文字列。空で消す */
  new: string;
}

/**
 * アーティファクト（アプリ内ブラウザで開く 1 枚のページ）の一覧を返す。中身は get_artifact で読む。
 * task_id を渡すと、そのタスクに付けたものだけを返す。
 */
op list_artifacts(task_id?: string): void;

/** アーティファクトの中身（content）を返す。 */
op get_artifact(id: string): void;

/**
 * アーティファクトを作る。表・グラフ・図・ダッシュボード・長い文書のように、ページで見せたほうが分かりやすいものに使う。
 * kind が html なら、content は 1 つで完結した HTML（CSS と JavaScript はページの中に書く）。
 * JavaScript と localStorage が使える（localStorage はアーティファクトごとに分かれている）。
 * 外へは、cdnjs.cloudflare.com・cdn.jsdelivr.net・unpkg.com からスクリプト・スタイル・フォントを読むことだけができる
 * （fetch などの通信、外の画像、手元のファイルの読み込みはできない。画像は SVG か data: の URL でページの中に書く）。
 * オフラインでも見えるように、ライブラリがなくても中身が読める形にする。
 * ページの JavaScript から、アプリのタスクのデータを読める（読むだけ）。
 * await window.malakt.call("list_tasks", {workspace_id: "…"}) のように、list_ と get_ で始まるツールの名前と引数を渡すと、
 * ツールの結果（JSON）が返る。開くたびに今のデータを読むので、数を書き写さずにこれで出すと、いつも今の数になる。
 * kind が markdown なら、content は Markdown（表・チェックリストなどの GFM）。アプリがページにして見せる。
 * 結果の link を返事やコメント、タスクの説明に書くと、押すとページを開くチップになる。
 * task_id を渡すと、そのタスクに付き、タスクの詳細にチップが出る（タスクを消すと一緒に消える）。
 */
@writes
op create_artifact(
  /** 題名。タブとチップに出る */
  title: string,

  /** 中身の書き方（標準は html） */
  kind?: "html" | "markdown",

  /** 中身（4 MB まで） */
  content: string,

  /** 付けるタスク */
  task_id?: string,
): void;

/**
 * アーティファクトを変える。渡した項目だけが変わる。開いているページは、新しい中身で読み直される。
 * 一部だけを直すときは、content で全体を書き直さずに edits を使う。
 */
@writes
op update_artifact(
  id: string,

  /** 題名 */
  title?: string,

  /** 中身の書き方 */
  kind?: "html" | "markdown",

  /** 中身の全体（4 MB まで）。edits と一緒には渡せない */
  content?: string,

  /** 中身の書き換え。上から順に行う。1 つでも当てはまらなければ、何も変えない */
  edits?: ArtifactEdit[],

  /** 付けるタスク。空でタスクから外す */
  task_id?: string,
): void;

/** アーティファクトを削除する。 */
@writes
op delete_artifact(id: string): void;

/**
 * AI bot の一覧を返す。bot ごとに名前・インストラクション・アイコン・色・覚えたこと（memories）がある。
 * ユーザーは bot を選んで話し、選んだ bot のインストラクションに従って答える。
 * main が true の bot がメインの bot。bot を決めていない仕事（タスクの整理、コメントからの更新、定期チェック、繰り返しと定時タスクの AI への指示、bot を選んでいない会話）は、メインの bot がする。
 */
op list_ai_bots(): void;

/** AI bot を追加する。アイコンは set_bot_icon で変える。 */
@writes
op create_ai_bot(
  /** 名前（40 文字まで） */
  name?: string,

  /** この bot への指示。口調・役割・得意なことなど（8000 文字まで） */
  instructions?: string,
): void;

/** AI bot を変える。渡した項目だけが変わる。アイコンと色は set_bot_icon で変える。 */
@writes
op update_ai_bot(
  id: string,

  /** 名前（40 文字まで） */
  name?: string,

  /** この bot への指示（8000 文字まで） */
  instructions?: string,

  /** 毎日この時刻（HH:MM、例: 09:00）に、bot から声をかける（今日のタスクを見て、通知で知らせる）。空文字でやめる */
  check_in?: string,

  /** true でこの bot をメインの bot にする（それまでのメインの bot と入れ替わる） */
  main?: boolean,
): void;

/** AI bot を削除する。最後の 1 つは消せない。 */
@writes
op delete_ai_bot(id: string): void;

/**
 * bot に覚えさせる。ユーザーの好み、直されたこと、これから先も覚えておいてほしいことを 1 文で書く。
 * 覚えたことは、その bot と話すたびにメッセージに添えられる。同じものは 1 つだけ残る。
 */
@writes
op remember_for_bot(bot_id: string, fact: string): void;

/** bot が覚えたことを 1 つ消す。fact は list_ai_bots の memories にある文そのまま。 */
@writes
op forget_for_bot(bot_id: string, fact: string): void;

/**
 * ポモドーロタイマーの今の状態（段 phase: work / short_break / long_break、run: ready / running / paused、残り秒、作業しているタスク、済んだ作業の数）、設定（表示テーマ face を含む）、今日の作業の合計を返す。
 */
op get_pomodoro(): void;

/**
 * ポモドーロタイマーを操作する。
 * start（始める。一時停止していれば続きから。task_id を渡すと、そのタスクで測る）、pause（一時停止）、stop（止めて最初の作業に戻す）、skip（今の段を飛ばして次へ）、set_task（作業するタスクを変える。task_id を null か省くとタスクなし）、set_settings（渡した項目だけ変える）。
 * 作業の段が終わると、測った時間がタスクの作業の記録に残る。
 * work_media / break_media は、作業 / 休憩を始めたときに OS で再生中の音楽をどうするか（none / play / pause）。
 */
op pomodoro(
  action: "start" | "pause" | "stop" | "skip" | "set_task" | "set_settings",
  task_id?: string | null,
  work_minutes?: PomodoroMinutes,
  short_break_minutes?: PomodoroMinutes,
  long_break_minutes?: PomodoroMinutes,

  /** 長い休憩までの作業の回数 */
  @minValue(1) @maxValue(12) rounds?: int32,

  /** 作業が終わったら休憩をそのまま始める */
  auto_break?: boolean,

  work_media?: PomodoroMedia,
  break_media?: PomodoroMedia,

  /** 表示テーマ（輪・ジャケット・アナログ時計・ドット・セグメント・フリップ・ローマ数字・漢数字・ミニマル・トマト）。set_settings で渡す */
  face?: "ring" | "jacket" | "analog" | "dots" | "segments" | "flip" | "roman" | "kanji" | "minimal" | "tomato",
): void;

/**
 * タイマーの今の状態を返す。mode（countdown: 決めた時間から 0 まで / stopwatch: 0 から数える）、
 * run（ready / running / paused / done。done はカウントダウンが 0 になって止まった）、
 * カウントダウンの長さ length_seconds、画面に出している時間 shown_seconds（カウントダウンは残り、ストップウォッチは進んだ時間）と、その文字 shown_text、表示テーマ face。
 */
op get_timer(): void;

/**
 * タイマーを操作する。
 * start（始める。一時停止していれば続きから、終わっていれば最初から）、pause（一時停止）、reset（止めて最初に戻す）、
 * set（seconds か text でカウントダウンの長さを決めて最初に戻す。mode も渡せる）、add（カウントダウンに seconds 秒追加する。動いていればそのまま続く）。
 * mode だけを渡して set にすると、カウントダウンとストップウォッチを切り替える（最初に戻る）。
 * start や set に seconds や text を渡すと、mode を渡さなければカウントダウンになる（ストップウォッチのときも）。
 * カウントダウンが 0 になると、通知（アプリの通知と OS の通知）が出る。
 */
op timer(
  action: "start" | "pause" | "reset" | "set" | "add",
  mode?: "countdown" | "stopwatch",

  /** 秒。1〜359999（99 時間 59 分 59 秒） */
  @minValue(1) @maxValue(359999) seconds?: int32,

  /** 長さを文字で（「5」は 5 分、「1:30」「1:00:00」「1時間30分」「90秒」） */
  text?: string,

  /** 表示テーマ（輪・ジャケット・アナログ時計・ドット・セグメント・フリップ・ローマ数字・漢数字・ミニマル・砂時計）。face だけを渡して set にすると、時間はそのまま */
  face?: "ring" | "jacket" | "analog" | "dots" | "segments" | "flip" | "roman" | "kanji" | "minimal" | "hourglass",
): void;

/**
 * ポモドーロで測った作業の記録を新しい順に返す。
 * task_id でそのタスクだけ、since（YYYY-MM-DD）でその日以降だけ。
 * 合計の秒数も返す。
 */
op list_work_logs(
  task_id?: string,
  since?: string,
  @minValue(1) @maxValue(500) limit?: int32,
): void;

/**
 * 期限をいつ知らせるか（OS の通知とリマインダー）を返す。
 * task_id を渡すと、そのタスクで使うもの（own が null なら全体の標準のまま）。
 */
op get_due_alerts(task_id?: string): void;

/**
 * 期限をいつ知らせるかを変える。
 * 渡した項目だけが変わる。
 * task_id を省くと全体の標準、渡すとそのタスクだけの上書き。
 * timed_minutes は時刻つきの期限の何分前か（0 で期限ちょうど、例 [0, 5, 60, 1440]、[] で知らせない）。
 * date_days は日付だけの期限の何日前か（0 で当日、1 で前日、[] で知らせない）。
 * タスクで null を渡すと、その側は標準に合わせる。
 * hour は日付だけの期限を知らせる時刻（0〜23 時、全体だけ）。
 */
@writes
op set_due_alerts(
  task_id?: string,
  timed_minutes?: AlertMinutes[] | null,
  date_days?: AlertDays[] | null,
  @minValue(0) @maxValue(23) hour?: int32,
): void;

/**
 * 設定の「タスク」「ワークスペース」のページの全体の標準を返す。
 * new_task は画面でタスクを追加したときの最初の値（ワークスペースの既定値があればそちらが先）、
 * all_done_completes は担当者全員が自分の分を完了にしたらタスクも完了にするか、
 * stats は統計の標準の期間と週の区切り、new_workspace は新しいワークスペースの追加位置と AI のアイコンの自動選択。
 */
op get_task_preferences(): void;

/**
 * 設定の「タスク」「ワークスペース」のページの全体の標準を変える。
 * 渡した項目だけが変わる。先に全部の値を確かめ、1 つでも正しくなければ何も変えない。
 */
@writes
op set_task_preferences(
  /** 新しいタスクの状態 */
  status?: "needs_action" | "in_process",

  /** 新しいタスクの優先度 */
  priority?: "none" | "high" | "mid" | "low",

  /** 新しいタスクの担当（me で自分、none で担当なし） */
  assignee?: "me" | "none",

  /** 新しいタスクの期限（追加した日から数える） */
  due?: "none" | "today" | "tomorrow" | "week",

  /** ホーム・すべてのタスクで追加したタスクを入れるワークスペースの ID。null か空で未所属 */
  workspace_id?: string | null,

  /** 一覧の追加行で選んだ状態・優先度・担当を覚えるか */
  remember_quick?: boolean,

  /** 担当者全員が自分の分を完了にしたら、タスクも完了にするか */
  all_done_completes?: boolean,

  /** 統計を開いたときの期間 */
  stats_period?: "week" | "month" | "quarter" | "year" | "all",

  /** 90 日の統計の週の区切り（rolling は今日から 7 日ずつ） */
  stats_week?: "rolling" | "monday" | "sunday",

  /** 新しいワークスペースを先頭に追加するか（false で末尾） */
  workspace_first?: boolean,

  /** 新しいワークスペースに名前を付けたら AI がアイコンを選ぶか */
  workspace_ai_icon?: boolean,
): void;

/**
 * 予想工数と所要時間の統計を返す。
 * workspace_id を渡すとそのワークスペース（サブワークスペースを含む）、省くと全体。
 * period で、その期間に終わったタスクだけを数える。
 * 完了数・所要時間の合計／平均／中央値・予想工数に収まった割合・予想工数に対する所要時間の割合・未完了の予想工数の合計を、全体と担当者ごとに返す。
 * 所要時間は、タスクごとの基準（タスク → ワークスペース → 全体の標準）で数えた時計の経過（ポモドーロの作業時間とは別）。
 */
op get_time_stats(
  workspace_id?: string,

  /** 7 日 / 30 日 / 90 日 / 1 年 / すべて（省くと設定の「統計」の期間。最初は month） */
  period?: "week" | "month" | "quarter" | "year" | "all",
): void;

/**
 * 所要時間の基準（どこから数え、どこまで数えるか）を変える。
 * workspace_id を省くと全体の標準、渡すとそのワークスペース（サブワークスペースも従う）。
 * ワークスペースで basis に null を渡すと、親のワークスペースか全体の標準に合わせる。
 * タスクごとの基準は update_task の time_basis で変える。
 */
@writes
op set_time_basis(
  workspace_id?: string,

  /** 基準。null はワークスペースだけ */
  basis: TimeBasis | null,
): void;

/**
 * タスクに繰り返しを付ける・変える・外す。
 * 繰り返しのあるタスクは、次の回の時刻になるとアプリがタスクを写して次の回を作り、繰り返しは新しい回へ移る（開始日と期限は回の日に合わせてずれる）。
 * ai_instruction を付けると、回を作ったときにアプリの AI がその指示を実行して、結果をその回のタスクにコメントする（例: 週次の報告の下書き）。
 * アプリが動いている間だけ動く。
 * 渡した項目だけが変わる。
 */
@writes
op set_repeat(
  task_id: string,

  /** null で繰り返しを外す */
  repeat?: RepeatRule | null,

  /** 回を作ったときに AI に頼むこと。空で頼まない */
  ai_instruction?: string,
): void;

/**
 * 定時タスク（決まった時刻が来るたびに、雛形から新しいタスクを 1 件作る設定）の一覧を返す。
 * workspace_id を省くと、ワークスペースの外に作るものと、ワークスペースごとのものをすべて返す。
 */
op list_schedules(workspace_id?: string): void;

/**
 * 定時タスクを追加する。
 * 時刻が来るたびに、そのワークスペース（workspace_id を省くとワークスペースの外）に新しいタスクを 1 件作る。
 * 雛形にはタスクと同じ項目（説明・状態・優先度・担当と役・開始日・期限・通知・進捗・ラベル・URL・親タスク・ほかのワークスペース・サブタスク）を決められ、決めていない項目にはワークスペースの既定値が入る。
 * 開始日と期限は作った日の何日後か（start_days・due_days）で決める。
 * 添付は add_schedule_attachment。
 * ai_instruction を付けると、作ったタスクでアプリの AI がその指示を実行して、結果をそのタスクにコメントする（例: 週次定例の報告の下書き）。
 * 前のタスクは書き換えない。
 * 1 つのタスクを毎回写すなら set_repeat。
 * アプリが動いている間だけ動く。
 * schedule を省くと今日の曜日の毎週 9:00。
 */
@writes
op create_schedule(
  /** 作るタスクのタイトル（200 文字まで） */
  title: string,

  ...OmitProperties<ScheduleFields, "title">,
  workspace_id?: string,
): void;

/**
 * 定時タスクを変える。
 * 渡した項目だけが変わる（作るタスクの項目も同じ）。
 * schedule を変えたときと、enabled を true にしたときは、次の時刻を今から決め直す。
 */
@writes
op update_schedule(...ScheduleFields, id: string): void;

/**
 * ユーザーの PC のファイルを定時タスクの雛形に添付する。
 * 作るタスクには毎回この添付が付く。
 * path はファイルの絶対パス（先頭の ~ はホーム）。
 * 1 ファイル 10 MiB まで。
 */
@writes
@localFiles
op add_schedule_attachment(schedule_id: string, path: string): void;

/** 定時タスクの雛形から添付を外す。作ったタスクの添付は残る。 */
@writes
op delete_schedule_attachment(id: string): void;

/** 定時タスクを削除する。作ったタスクは残る。止めるだけなら update_schedule で enabled を false にする。 */
@writes
op delete_schedule(id: string): void;

/**
 * bot のルーティン（決まった時刻が来るたびに、bot がワークスペースで指示を実行する設定）の一覧を返す。
 * workspace_id を省くと、ワークスペースの外のものと、ワークスペースごとのものをすべて返す。
 */
op list_routines(workspace_id?: string): void;

/**
 * bot のルーティンを追加する。
 * 時刻が来るたびに、bot がそのワークスペース（workspace_id を省くとワークスペースの外）のタスクを読んで instruction を実行し、結果を通知に出す（例: 毎週月曜 15:00 に今週のタスクのまとめを書く）。
 * タスクは作らない。
 * 時刻ごとに新しいタスクを作るなら create_schedule、1 つのタスクを毎回写すなら set_repeat。
 * 今日の回の時刻がまだなら、最初の回は今日。
 * コマンドの実行とエージェントへの依頼は、確認なしで行う。削除と取り込みは、ルーティンからはできない。
 * アプリが動いている間だけ動く。
 * schedule を省くと今日の曜日の毎週 9:00、bot_id を省くとメインの bot。
 */
@writes
op create_routine(
  /** 名前（100 文字まで） */
  name: string,

  workspace_id?: string,

  /** 実行する bot（list_ai_bots の id） */
  bot_id?: string,

  schedule?: ScheduleRule,

  /** bot に頼むこと（4000 文字まで）。空の間は実行しない */
  instruction?: string,

  /** false で止めておく（標準は true） */
  enabled?: boolean,
): void;

/**
 * bot のルーティンを変える。
 * 渡した項目だけが変わる。
 * schedule を変えたときと、enabled を true にしたときは、次の時刻を今から決め直す。
 */
@writes
op update_routine(
  id: string,
  name?: string,
  bot_id?: string,
  schedule?: ScheduleRule,
  instruction?: string,
  enabled?: boolean,
): void;

/**
 * bot のルーティンを、時刻を待たずに 1 回実行する。
 * アプリが 1 分以内に始め、結果を通知に出す。
 * 次の時刻は変わらない。止めているルーティンでも実行する。
 */
@writes
op run_routine(id: string): void;

/** bot のルーティンを削除する。止めるだけなら update_routine で enabled を false にする。 */
@writes
op delete_routine(id: string): void;

/** ほかの人が完了チケットで完了を報告したときに、通知を作るかの設定を返す。 */
op get_done_notices(): void;

/**
 * ほかの人が完了を報告したときに、通知を作るかを変える。
 * 渡した項目だけが変わる。
 * enabled は全体のオン・オフ。
 * when は each（1 人が自分の分を完了にするたび）か finished（タスクが完了したときだけ）。
 * roles は、完了にした人がこのどれかの役なら知らせる（R・A・C・I、1 つ以上）。
 * muted_people は知らせない担当者（ID か名前）、muted_workspaces は知らせないワークスペースの ID（サブワークスペースも知らせない）。
 * どちらも渡すとその並びになり、[] で全員・全部を知らせる。
 */
@writes
op set_done_notices(
  enabled?: boolean,
  when?: "each" | "finished",
  roles?: Role[],
  muted_people?: string[],
  muted_workspaces?: string[],
): void;

/** GitHub のリンク（issue、プルリクエスト、リポジトリ、ファイル、コミット）の中身を gh コマンドで取ってくる。 */
@inAppOnly
op github_fetch(url: string): void;

/**
 * GitHub 以外の Git ホスティングのリンク（GitLab・Bitbucket・Gitea / Forgejo（Codeberg など）・Azure DevOps の
 * issue、マージリクエスト・プルリクエスト、作業項目、リポジトリ、ファイル、コミット）と、Subversion の URL の中身を取ってくる。
 * ユーザーがログイン済みの CLI（glab、tea、az、svn）か、git の認証情報（Bitbucket）で読む。
 */
@inAppOnly
op repo_fetch(url: string): void;

/** Slack のメッセージへのリンク（https://〜.slack.com/archives/…）のメッセージと、そのスレッドの返信を Slack CLI で取ってくる。 */
@inAppOnly
op slack_fetch(url: string): void;

/**
 * ユーザーの PC でコマンドを 1 つ実行し、終了コードと出力を返す。
 * 動くシェル（PowerShell、bash、WSL など）は、ユーザーのメッセージの最後にアプリが書く。
 * そのシェルの書き方で書く。
 * コーディングエージェントの CLI（claude -p、codex exec など）への依頼には使えない。run_agents か run_agent で頼む。
 * 実行の前にユーザーに確認が出る。
 */
@confirm
@inAppOnly
op run_shell(command: string): void;

/**
 * ユーザーの PC のコーディングエージェントの CLI に作業を頼み、終わったら結果を返す。
 * 分けられない 1 つの作業と、前の会話の続きに使う。対象や観点ごとに分けられる依頼は run_agents で並列に頼む。
 * コードを読む・直す、プルリクエストのレビューのように、リポジトリの中での作業に使う。
 * agent は頼む CLI。claude（Claude Code）、agy（Antigravity）、pi、codex、cursor（Cursor の agent コマンド）、opencode。
 * prompt は頼む内容。
 * dir は作業するフォルダー（リポジトリの場所）。渡さなければ、シェルの今の場所。
 * 結果には会話の ID（session_id）が付く。同じ会話の続きを頼むときは、同じ agent とその session_id を渡す。
 * options は CLI に渡すほかのオプション。ユーザーが言ったモデルと effort はここに書く（claude は --model sonnet --effort xhigh、codex は -m モデル -c model_reasoning_effort=high）。
 * ユーザーは、チャットに出るボタンから、この会話を対話モードで続けられる。
 * 実行の前にユーザーに確認が出る。
 */
@confirm
@inAppOnly
op run_agent(
  agent: "claude" | "agy" | "pi" | "codex" | "cursor" | "opencode",
  prompt: string,
  dir?: string,
  session_id?: string,
  options?: string,
): void;

/** run_agents で頼む作業 1 つ */
@closed
model AgentJob {
  /** 作業の名前。task_id を省いたときは、この名前でタスクを作る */
  title: string;

  /** 頼む内容。ほかの作業の文は見えないので、対象と、してほしいことを全部書く */
  prompt: string;

  /** 結果をコメントに書くタスクの ID。省くと、title で新しいタスクを作る */
  task_id?: string;

  /** この作業だけ別の CLI に頼むとき */
  agent?: "claude" | "agy" | "pi" | "codex" | "cursor" | "opencode";

  /** この作業だけ別のフォルダーで動かすとき */
  dir?: string;

  /** この作業だけ別のオプションを渡すとき */
  options?: string;

  /** 前の会話の続きを頼むとき、その結果の session_id。失敗した作業の続きにも使える */
  session_id?: string;
}

/**
 * いくつもの作業を、ユーザーの PC のコーディングエージェントの CLI に並列で頼む。全部が終わるのは待たず、最初に終わった作業の結果を返す。
 * 残りの作業は裏で動き続け、終わったものから順に、その結果がこの会話に届く。届いたらその都度処理して、ユーザーに短く伝える。結果を待つためのツールは呼ばない。
 * ユーザーが CLI の名前（「claude で」「codex で」）、そのモデル、effort を挙げて頼んだ作業と、「全部レビューして」のように対象がいくつもある依頼に、最初から使う。対象 1 つ（対象が 1 つなら観点 1 つ）を 1 つの作業にして、1 回の呼び出しに全部入れる。
 * 画面には、作業 1 つが 1 行で、経過時間と、会話の続きをターミナルで開くボタンと一緒に出る。title は「再レビュー: backends PR #7022」のように、作業の種類と対象が分かる名前にする。
 * 作業ごとにタスクが 1 つ要る。もうあるタスクは task_id で渡し、ないものはアプリが title で作る（parent_id を渡すとそのサブタスク、workspace_id を渡すとそのワークスペースに作る）。
 * 頼んだ作業は、件数にかかわらず全部すぐに同時に始まる。同時に動かす数にも、1 回に頼める件数にも上限はない。
 * 終わった作業の結果は、アプリがそのタスクのコメントに書き、会話の続きを開くボタンを付ける。add_comment で同じ結果を書かない。
 * 作業が動く時間に上限はない。途中で終わった作業の結果にも session_id が付き、その作業に session_id を渡して頼み直すと続きから始まる。
 * agent・dir・options は全部の作業に使う値。作業ごとに変えるときは、その作業に書く。
 * dir を分けなければ、全部の作業が同じフォルダーで動く。同じビルド、テスト、依存のインストール（cargo build、npm install など）を作業ごとに走らせると、同じフォルダーで同時に走って重くなるか、待たされる。どの作業で走らせるかを決めて、その作業の prompt にだけ書く。
 * ユーザーが言ったモデルと effort は options に書く（claude は --model sonnet --effort xhigh、codex は -m モデル -c model_reasoning_effort=high）。
 * 実行の前に、ユーザーに確認が 1 回出る。
 */
@confirm
@inAppOnly
op run_agents(
  jobs: AgentJob[],
  agent?: "claude" | "agy" | "pi" | "codex" | "cursor" | "opencode",
  dir?: string,
  options?: string,

  /** 新しく作るタスクの親タスク */
  parent_id?: string,

  /** 新しく作るタスクを入れるワークスペース */
  workspace_id?: string,
): void;

/**
 * ほかの AI bot に、指示や質問を送る。相手の bot は、自分のインストラクションと覚えたことに従って別の会話で実行し、終わったら返事を返す。
 * bot_id は相手の bot（list_ai_bots の id）。message は相手に送る文。相手にはこの会話が見えないので、対象と、してほしいことを全部書く。
 * 結果には、相手の返事と、その会話の ID（chat_id）が付く。同じ会話の続きを送るときは、同じ bot_id とその chat_id を渡す。
 * ユーザーは、その会話を別ウィンドウで見て、相手の bot に追加で指示できる。
 * 送る前の確認は出ない。1 回の返事でいくつもの bot に送ると、全部が同時に動く。
 * bot_id を省くと、自分と同じ bot が別の会話で実行する。対象がいくつもある大きな作業を、対象ごと（リポジトリごと、検索の対象ごとなど）に分けて同時に進めるときに使う。
 * 相手の bot がコマンドの実行・エージェントへの依頼・削除・取り込みをするときは、ユーザーに確認が出る。
 */
@inAppOnly
op ask_bot(message: string, bot_id?: string, chat_id?: string): void;
