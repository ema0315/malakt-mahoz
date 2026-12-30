import "./lib.tsp";

using Malakt;

namespace Malakt.Data;

@doc("担当者の RACI の役。R=実行責任者、A=説明責任者、C=相談先、I=報告先。A は 1 つのタスクに 1 人まで")
union Role {
  "R",
  "A",
  "C",
  "I",
}

@doc("タスクの担当者 1 人と役")
@closed
model Assignee {
  @doc("担当者の ID か名前。敬称は付けない")
  person: string;

  @doc("役。R=実行責任者、A=説明責任者、C=相談先、I=報告先。A は 1 つのタスクに 1 人まで。省くと、もう担当の人は今の役のまま、新しい人は R")
  roles?: Role[];
}

@doc("時刻つきの期限の、何分前に知らせるか。上限は malakt_core::alert::MAX_MINUTES")
@minValue(0)
@maxValue(40320)
scalar AlertMinutes extends int32;

@doc("日付だけの期限の、何日前に知らせるか。上限は malakt_core::alert::MAX_DAYS")
@minValue(0)
@maxValue(28)
scalar AlertDays extends int32;

@doc("曜日。0 = 月 … 6 = 日")
@minValue(0)
@maxValue(6)
scalar Weekday extends int32;

@doc("ポモドーロの段の分数。範囲は malakt_core::pomodoro::MIN_MINUTES〜MAX_MINUTES")
@minValue(1)
@maxValue(180)
scalar PomodoroMinutes extends int32;

@doc("作業・休憩を始めたときに、OS で再生中の音楽をどうするか")
union PomodoroMedia {
  "none",
  "play",
  "pause",
}

@doc("タスクの繰り返し")
model RepeatRule {
  unit: "day" | "week" | "month" | "year";

  @doc("何日・何週間・何か月・何年ごとか。標準は 1")
  @minValue(1) @maxValue(99) every?: int32;

  @doc("unit が week のときの曜日。0 = 月 … 6 = 日。省くと起点の曜日")
  weekdays?: Weekday[];

  @doc("数え始めの日 YYYY-MM-DD。毎月・毎年の日付になる。省くとタスクの開始日か期限で、どちらもなければ今日")
  from?: string;

  @doc("次の回を作る時刻 HH:MM。空で 0:00")
  time?: string;
}

@doc("定時タスクを作る時刻の決まり")
model ScheduleRule {
  unit: "day" | "week" | "month" | "year";

  @doc("何日・何週間・何か月・何年ごとか。標準は 1")
  @minValue(1) @maxValue(99) every?: int32;

  @doc("unit が week のときの曜日。0 = 月 … 6 = 日。省くと起点の曜日")
  weekdays?: Weekday[];

  @doc("数え始めの日 YYYY-MM-DD。毎月・毎年の日付になる。作るときに省くと今日、変えるときに省くと今の起点")
  from?: string;

  @doc("タスクを作る時刻 HH:MM。空で 0:00")
  time?: string;
}

@doc("所要時間の基準。所要時間はこの始まりから終わりまでの時計の経過")
@closed
model TimeBasis {
  @doc("作った時 / 担当が付いた時 / 進行中にした時 / 開始日 / タスクに付けた GitHub の PR を作った時")
  start: "created" | "assigned" | "in_process" | "start_date" | "pr_opened";

  @doc("完了にした時 / 自分の分を完了にした時 / PR に作った人以外が初めてレビューした時 / PR をマージした時。PR の時刻はアプリが gh で読む。PR の時刻がないまま完了にしたタスクは完了にした時まで")
  end: "completed" | "self_done" | "pr_reviewed" | "pr_merged";
}

@doc("期限をいつ知らせるか")
model DueAlerts {
  @doc("時刻つきの期限の何分前か。[] で知らせない、null で標準")
  timed_minutes?: AlertMinutes[] | null;

  @doc("日付だけの期限の何日前か。[] で知らせない、null で標準")
  date_days?: AlertDays[] | null;
}

@doc("タスクの項目。作るときと書き換えるときで同じ")
model TaskFields {
  title?: string;
  description?: string;

  @doc("未着手 / 進行中 / 完了 / 中止")
  status?: "needs_action" | "in_process" | "completed" | "cancelled";

  priority?: "none" | "high" | "mid" | "low";

  @doc("開始日 YYYY-MM-DD。時刻つきなら YYYY-MM-DD HH:MM。null でなくす")
  start?: string | null;

  @doc("期限 YYYY-MM-DD。時刻つきなら YYYY-MM-DD HH:MM。null でなくす")
  due?: string | null;

  @doc("進捗")
  @minValue(0) @maxValue(100) percent?: int32;

  @doc("親のタスクの ID。渡すとサブタスクにする")
  parent_id?: string | null;

  @doc("担当者の ID。追加した人の役は R。役も決めるときは assignees を使う")
  assignee_ids?: string[];

  @doc("担当者と RACI の役。渡すと担当者がこの並びになる。assignee_ids も渡すと、assignee_ids の人を後ろに追加する。person は担当者の ID か名前。登録されていない名前は、その場で担当者に登録する。ほかのサービスと同期しているタスクでは、役は変えずに担当だけを決める")
  assignees?: Assignee[];

  @doc("ラベルの名前")
  categories?: string[];

  @doc("タスクに付ける URL。渡すと URL がこの並びになる。追加だけなら add_urls を使う")
  urls?: string[];

  @doc("今の URL の後ろに追加する URL。同じものは追加しない")
  add_urls?: string[];

  @doc("外す URL")
  remove_urls?: string[];

  @doc("予想工数。月・日・時間・分を組み合わせて、「1日3時間」「90分」「1.5h」「2週間」「1か月」「P1DT3H」の形で書く。単位のない数は時間。null か空でなくす")
  estimate?: string | null;

  @doc("このタスクの所要時間の基準。null でワークスペースか全体の標準に合わせる")
  time_basis?: TimeBasis | null;
}

@doc("定時タスクの項目。作るときと書き換えるときで同じ")
model ScheduleFields {
  @doc("作るタスクのタイトル")
  title?: string;

  @doc("いつタスクを作るか")
  schedule?: ScheduleRule;

  @doc("作ったタスクで AI に頼むこと。空で頼まない")
  ai_instruction?: string;

  @doc("false で止める")
  enabled?: boolean;

  @doc("作るタスクの説明。null でワークスペースの初期値")
  description?: string | null;

  @doc("作るタスクの状態。未着手 / 進行中 / 完了 / 中止")
  status?: "needs_action" | "in_process" | "completed" | "cancelled";

  @doc("作るタスクの優先度。null でワークスペースの初期値")
  priority?: "none" | "high" | "mid" | "low" | null;

  @doc("開始日を作った日の何日後にするか。0 で当日。null で開始日なし")
  @minValue(0) @maxValue(36500) start_days?: int32 | null;

  @doc("開始日の時刻 HH:MM。null か空で日付だけ")
  start_time?: string | null;

  @doc("期限を作った日の何日後にするか。0 で当日。null でワークスペースの初期値")
  @minValue(0) @maxValue(36500) due_days?: int32 | null;

  @doc("期限の時刻 HH:MM。null か空で日付だけ")
  due_time?: string | null;

  @doc("作るタスクの、期限をいつ知らせるか。set_due_alerts と同じ形。null で全体の標準")
  due_alerts?: DueAlerts | null;

  @doc("作るタスクの進捗")
  @minValue(0) @maxValue(100) percent?: int32;

  @doc("親のタスクの ID。渡すと作るタスクをそのサブタスクにする。null で親なし")
  parent_id?: string | null;

  @doc("作るタスクの担当者の ID。[] でワークスペースの初期値。追加した人の役は R。役も決めるときは assignees を使う")
  assignee_ids?: string[];

  @doc("作るタスクの担当者と RACI の役。渡すと担当者がこの並びになる。assignee_ids も渡すと、assignee_ids の人を後ろに追加する。person は担当者の ID か名前。登録されていない名前は、その場で担当者に登録する。ほかのサービスと同期しているタスクでは、役は変えずに担当だけを決める")
  assignees?: Assignee[];

  @doc("作るタスクのラベル。null でワークスペースの初期値")
  categories?: string[] | null;

  @doc("作るタスクに付ける URL。渡すと URL がこの並びになる。追加だけなら add_urls を使う")
  urls?: string[];

  @doc("今の URL の後ろに追加する URL。同じものは追加しない")
  add_urls?: string[];

  @doc("外す URL")
  remove_urls?: string[];

  @doc("作るタスクを、入れるワークスペースのほかにも出すワークスペース。link_task と同じ。null でワークスペースの初期値")
  linked_workspace_ids?: string[] | null;

  @doc("作るタスクのサブタスクのタイトル。10000 件まで。渡すとこの並びになる")
  subtasks?: string[];

  @doc("作るタスクの予想工数。月・日・時間・分を組み合わせて、「1日3時間」「90分」「1.5h」「2週間」「1か月」「P1DT3H」の形で書く。単位のない数は時間。null か空でなくす")
  estimate?: string | null;

  @doc("作るタスクの所要時間の基準。null でワークスペースか全体の標準に合わせる")
  time_basis?: TimeBasis | null;
}

@doc("ワークスペースの一覧を返す。ワークスペースはタスクをまとめる単位で、入れ子にできる。recent_tasks は、そのワークスペースに最近作ったタスクの名前で、新しい順に 8 件まで。")
op list_workspaces(): void;

@doc("担当者の一覧を返す。workspace_ids が空の人はすべてのワークスペースで選べる。そうでない人は、そのワークスペースとサブワークスペースで選べる。")
op list_people(): void;

@doc("タスクの一覧を返す。workspace_id を省くと全部、\"unfiled\" でどのワークスペースにも入っていないもの。")
op list_tasks(
  workspace_id?: string,

  @doc("検索の言葉。タイトル・説明・ラベル・担当者・URL・コメント・添付のファイル名・アーティファクトの題の部分一致。空白で区切ると、全部の語を含むものだけ")
  query?: string,

  @doc("完了・中止も含める。標準は含めない")
  include_done?: boolean,
): void;

@doc("タスク 1 件の内容と、コメント、サブタスク、添付、変更履歴を返す。")
op get_task(id: string): void;

@doc("ワークスペース 1 つの中身を返す。上からの道筋、入れ子の全部のサブワークスペースとそれぞれのタスクの数、サブワークスペースも含めたタスクの一覧。多いときはタスクの一部だけを返すので、tasks_total と tasks_shown を見る。")
op get_workspace(
  id: string,

  @doc("完了・中止のタスクも一覧に含める。標準は含めない")
  include_done?: boolean,
): void;

@doc("タスクを作る。workspace_id を省くと、どのワークスペースにも入れない。入れ先の決め方は最初の指示を見る。")
@writes
op create_task(
  title: string,
  ...OmitProperties<TaskFields, "title">,
  workspace_id?: string,
): void;

@doc("タスクを書き換える。渡した項目だけが変わる。")
@writes
op update_task(...TaskFields, id: string): void;

@doc("タスクの担当者 1 人の RACI の役を決める。担当でない人は担当に加える。person は担当者の ID か名前。登録されていない名前は、タスクのワークスペースの担当者としてその場で登録する。synced_with のあるタスクやワークスペースのような、ほかのサービスと同期しているタスクでは、役は変えずに担当だけを加える。")
@writes
op set_assignee(
  task_id: string,

  @doc("担当者の ID か名前。敬称は付けない")
  person: string,

  @doc("役。R=実行責任者、A=説明責任者、C=相談先、I=報告先。A は 1 つのタスクに 1 人まで。A を付けると、ほかの人の A は外れる。空にすると担当から外す")
  roles: Role[],
): void;

@doc("担当者 1 人の「自分の分」の完了を付ける・外す。自分の分もほかの人の分も変えられる。全員の分がそろうとタスクが完了になる。完了したタスクで誰かの分を外すと、タスクは進行中に戻る。")
@writes
op set_assignee_done(
  task_id: string,

  @doc("タスクの担当者の ID か名前。敬称は付けない")
  person: string,

  @doc("true で完了にする、false で完了を外す")
  done: boolean,
): void;

@doc("タスクを別のワークスペースへ移す。workspace_id が null なら、どこにも入れない。")
@writes
op move_task(id: string, workspace_id: string | null): void;

@doc("タスクを削除する。元に戻せないので、実行の前にユーザーに確認が出る。")
@writes
@confirm
op delete_task(id: string): void;

@doc("タスクにコメントを書く。書くのは、決まったこと、分かったこと、変わった状態、次にすることのような、あとでタスクを読む人に要る事実だけ。「確認しました」「レビューしました」のように作業をしたことだけを伝える文と、「まだ〜していません」のようにしていないことは書かない。書く事実がなければ呼ばない。")
@writes
op add_comment(
  task_id: string,
  body: string,

  @doc("返信するレビューのスレッドのルートのコメントの ID")
  reply_to?: string,

  @doc("返信と解決ができるスレッドの、レビューコメントにする")
  review?: boolean,

  @doc("run_agent の結果を書くコメントなら、その結果の session_id。コメントに、その会話の続きを開くボタンが付く")
  session_id?: string,
): void;

@doc("ほかのツールのタスクを取り込む。source が file なら、path のファイルを読む。読めるのは Notion の「Markdown & CSV」の zip か CSV と、Redmine・Backlog・ClickUp の CSV で、形式は中身で見分ける。path は絶対パスで、先頭の ~ はホーム。base_url は Redmine・Backlog のサーバーの URL で、あればチケットの URL をタスクの URL 欄に入れる。source が slack_reminders なら Slack のリマインダー、slack_list なら list に渡した Slack リストの URL か ID の項目を、ユーザーの Slack CLI の slack-cli で読む。workspace_id を省くと、取り込み元の名前で新しいワークスペースを作って入れる。前に取り込んだ、同じ元の ID のものは新しく作らない。読めない行が 1 つでもあれば、何も取り込まない。")
@writes
@localFiles
op import_tasks(
  source: "file" | "slack_reminders" | "slack_list",
  path?: string,
  base_url?: string,
  list?: string,
  workspace_id?: string,
): void;

@doc("ワークスペースを作る。parent_id を渡すと、その中に作る。")
@writes
op create_workspace(name: string, parent_id?: string): void;

@doc("担当者を登録する。workspace_id を渡すと、そのワークスペースのいちばん上の親とサブワークスペースで選べる担当者になり、省くとすべてのワークスペースで選べる担当者になる。")
@writes
op create_person(name: string, workspace_id?: string): void;

@doc("ワークスペースの名前を変える、別のワークスペースの中へ移す、並び順を変える。parent_id が null なら、いちばん上に出す。index は、同じ親の中で何番目に置くか。0 が先頭で、自分を除いて数え、多すぎると末尾。渡した項目だけが変わる。")
@writes
op update_workspace(
  id: string,
  name?: string,
  parent_id?: string | null,
  @minValue(0) index?: int32,
): void;

@doc("ワークスペースを、サブワークスペースとタスクごと削除する。元に戻せないので、実行の前にユーザーに確認が出る。")
@writes
@confirm
op delete_workspace(id: string): void;

@doc("担当者の名前とメモを変える。workspace_ids で使うワークスペースを決め、空の配列ですべてのワークスペースで使う。渡した項目だけが変わる。")
@writes
op update_person(
  id: string,
  name?: string,
  note?: string,
  workspace_ids?: string[],
): void;

@doc("担当者を削除する。担当から外れるだけで、タスクは残る。元に戻せないので、実行の前にユーザーに確認が出る。")
@writes
@confirm
op delete_person(id: string): void;

@doc("コメントを書き直す、ピン留めする・外す、レビューのスレッドを解決済みにする・戻す。渡した項目だけが変わる。")
@writes
op update_comment(
  id: string,
  body?: string,
  pinned?: boolean,

  @doc("レビューのスレッドのルートのコメントだけ")
  resolved?: boolean,
): void;

@doc("コメントを削除する。元に戻せないので、実行の前にユーザーに確認が出る。")
@writes
@confirm
op delete_comment(id: string): void;

@doc("タスクを、入っているワークスペースのほかのワークスペースにも出して同期する。linked が false なら、そのワークスペースから外す。")
@writes
op link_task(id: string, workspace_id: string, linked: boolean): void;

@doc("タスクを並び順「手動の順」で、渡した ID の順に並べる。")
@writes
op reorder_tasks(ids: string[]): void;

@doc("ユーザーの PC のファイルをタスクに添付する。path はファイルの絶対パスで、先頭の ~ はホーム。1 ファイル 100 MiB まで。超えるファイルは zip に圧縮して添付する。")
@writes
@localFiles
op add_attachment(task_id: string, path: string): void;

@doc("添付を削除する。元に戻せないので、実行の前にユーザーに確認が出る。")
@writes
@confirm
op delete_attachment(id: string): void;

@doc("タスクの完了チケットを発行して返す。完了チケットは、ほかの人が malakt-mahoz redeem で完了を報告するための文字列。person_id はだれの分として報告するかで、省くと自分。")
@writes
op issue_ticket(task_id: string, person_id?: string): void;

@doc("タスクの、まだ使われていない完了チケットをすべて取り消す。元に戻せないので、実行の前にユーザーに確認が出る。")
@writes
@confirm
op revoke_tickets(task_id: string): void;

@doc("タスクに使われているラベルの一覧を返す。ラベルはワークスペースごとで、いちばん上の親ワークスペースと、その中のサブワークスペースで共有する。workspace_id を渡すとそのワークスペースのラベルの配列、\"unfiled\" でどのワークスペースにも入っていないタスクのラベル。省くと、いちばん上のワークスペースごとに { workspace_id, workspace, categories } を並べて返す。タスクにラベルを付けるときは、そのタスクのワークスペースのラベルから選ぶ。")
op list_categories(workspace_id?: string): void;

@doc("ベルの一覧の通知を新しい順に返す。")
op list_notices(@minValue(1) @maxValue(200) limit?: int32): void;

@doc("通知を既読にする。ids を省くと、すべて既読にする。")
@writes
op mark_notices_read(ids?: string[]): void;

@doc("ワークスペースの基準日と、タスクを追加したときに入る初期値を返す。")
op get_workspace_settings(id: string): void;

@doc("ワークスペースの基準日と、タスクを追加したときに入る値を変える。渡した項目だけが変わる。")
@writes
op update_workspace_settings(
  id: string,

  @doc("開催日のような基準日 YYYY-MM-DD。null でなくす")
  date?: string | null,

  assignee_ids?: string[],

  @doc("期限の決め方。なし / 基準日からの日数 / 決まった日")
  due?: "none" | "relative" | "fixed",

  @doc("due が relative のとき、基準日からの日数。負は前")
  due_days?: int32,

  @doc("due が fixed のときの日付 YYYY-MM-DD")
  due_date?: string,

  @doc("期限の時刻 HH:MM。空で日付だけ")
  due_time?: string,

  @doc("null で指定なし")
  priority?: "none" | "high" | "mid" | "low" | null,

  @doc("ラベルの名前")
  categories?: string[],

  @doc("説明の雛形")
  description?: string,

  @doc("追加したタスクを一緒に表示するワークスペース")
  link_workspace_ids?: string[],

  @doc("このワークスペースのタスクでターミナルを開くフォルダー。空で消す")
  terminal_dir?: string,
): void;

@doc("スキルの一覧を返す。スキルは、ユーザーが決めた、AI が従う指示や手順。default が true のものは、アプリに最初から入っている標準のスキル（ユーザーが書き換えも削除もできる）。workspace_id を省くと、すべてのワークスペースで使うグローバルのスキルと、ワークスペースごとのスキルをすべて返す。ワークスペースのスキルは、そのワークスペースとサブワークスペースで使う。中身（body）は ids を渡したときだけ返す。")
op list_ai_skills(
  workspace_id?: string,

  @doc("渡すと、この ID のスキルを中身つきで返す")
  ids?: string[],

  @doc("folder のあるスキルのフォルダの中のファイル。中身を読む。ids はそのスキル 1 つ")
  file?: string,
): void;

@doc("スキルを追加する。workspace_id を省くとすべてのワークスペースで使うグローバルのスキル、渡すとそのワークスペースとサブワークスペースで使うスキルになる。「タスクの入れ先」のほかは、ユーザーがこれから先のことまで頼んだときと、スキルを名指しして頼んだときだけ使う。1 回の依頼の中の指示はスキルにしない。")
@writes
op create_ai_skill(
  @doc("名前")
  name?: string,

  @doc("どんな作業のときに使うスキルか。bot はこれを読んで、中身を読むかどうかを決める")
  description?: string,

  @doc("中身。SKILL.md の全文を渡すと、フロントマターの name と description を名前と説明に入れる")
  body?: string,

  workspace_id?: string,
): void;

@doc("スキルを変える。渡した項目だけが変わる。「タスクの入れ先」のほかは、ユーザーがこれから先のことまで頼んだときと、スキルを名指しして頼んだときだけ使う。1 回の依頼の中の指示はスキルにしない。")
@writes
op update_ai_skill(
  @doc("名前")
  name?: string,

  @doc("どんな作業のときに使うスキルか。bot はこれを読んで、中身を読むかどうかを決める")
  description?: string,

  @doc("中身。SKILL.md の全文を渡すと、フロントマターの name と description を名前と説明に入れる")
  body?: string,

  @doc("false で使わなくする。true でまた使う")
  enabled?: boolean,

  id: string,
): void;

@doc("スキルを削除する。")
@writes
op delete_ai_skill(id: string): void;

@doc("削除した標準のスキルを戻す。標準のスキルは、アプリに最初から入っているグローバルのスキルで、list_ai_skills の default が true。残っているもの（ユーザーが書き換えたものを含む）は変えない。戻したスキルを返す。")
@writes
op restore_default_ai_skills(): void;

@doc("アーティファクトの中身の書き換え 1 つ")
@closed
model ArtifactEdit {
  @doc("今の中身にある文字列。ちょうど 1 か所にあること")
  old: string;

  @doc("置き換える文字列。空で消す")
  new: string;
}

@doc("アーティファクトに置くファイル 1 つ")
@closed
model ArtifactFile {
  @doc("ページからの相対パス。assets/app.js の形")
  path: string;

  @doc("ファイルの中身の文字")
  content: string;
}

@doc("組み合わせのアーティファクトに置く部品 1 つ")
@closed
model ArtifactPart {
  @doc("部品にするアーティファクトの ID")
  id: string;

  @doc("部品を出すフレームワークの slot の名前。標準は main")
  slot?: string;
}

@doc("アーティファクトの一覧を返す。アーティファクトは、アプリ内ブラウザで開く 1 枚のページ。中身は get_artifact で読む。task_id を渡すと、そのタスクに付けたものだけを返す。フレームワーク（<malakt-slot> のある html のアーティファクト）には、slot の名前の slots が付く。")
op list_artifacts(task_id?: string): void;

@doc("アーティファクトの中身の content と、ページと一緒に置いたファイルの一覧 files を返す。path を渡すと、そのファイルの中身を返す。kind が composed の組み合わせのアーティファクトは、content の代わりに frame と parts を返す。frame はフレームワークの ID・題名・slot の名前で、フレームワークの HTML は返さない。parts は部品の slot・ID・題名・種類で、markdown の部品は content も返す。直すときは、部品の ID で update_artifact を呼ぶ。")
op get_artifact(
  id: string,

  @doc("読むファイルのパス")
  path?: string,

  @doc("読むバージョンの番号。list_artifact_versions の n。省くと今の中身")
  revision?: int32,
): void;

@doc("アーティファクトを作る。表・グラフ・図・ダッシュボード・長い文書のように、ページで見せたほうが分かりやすいものに使う。kind が html なら、content は 1 つで完結した HTML で、CSS と JavaScript はページの中に書く。JavaScript と localStorage が使え、localStorage はアーティファクトごとに分かれている。外からは、cdnjs.cloudflare.com・cdn.jsdelivr.net・unpkg.com のスクリプト・スタイル・フォントを読める。外の画像と手元のファイルは読めないので、画像は SVG か data: の URL でページの中に書く。ページの fetch で、外の http・https の API に送れる。アプリが代わりに送るので CORS の制限はない。初めての送り先はユーザーが許可のバーで許可し、許可するまで fetch は待つ。ユーザーが送り先に選んだ p12 のクライアント証明書があれば、アプリが付けて送る。RC2・3DES の古い形式の p12 も読める。証明書の中身とパスワードはページと AI からは読めず、扱わなくてよい。サーバーへの中継や、別のローカルの画面は要らない。リダイレクトはたどらずにそのまま返る。オフラインでも見えるように、ライブラリがなくても中身が読める形にする。ページの JavaScript から、アプリのタスクのデータを読むことだけができる。`await window.malakt.call(\"list_tasks\", {workspace_id: \"…\"})` のように、list_ と get_ で始まるツールの名前と引数を渡すと、ツールの結果の JSON が返る。開くたびに今のデータを読むので、数を書き写さずにこれで出すと、いつも今の数になる。ページと一緒に JavaScript・CSS・データ・画像のファイルを置ける。ページは artifact://a<ID>/ で開き、置いたファイルは同じ場所からの相対パス（./assets/app.js や /assets/app.js）で読める。fetch も置いたファイルには届く。React や Vue のようにビルドするページ、Swagger UI のような大きなライブラリは、ターミナルや run_agent でビルドした出力のフォルダー（index.html のある dist など）を folder で渡すと、オフラインでも動く。OpenAPI のような長いデータは、files に openapi.yaml のように置いてページから fetch で読む。navigator.clipboard.writeText でコピーできる。ページの明暗は、ページの中で選んだもの、アプリのテーマ、端末のモードの順に決める。アプリのテーマと端末のモードは、アプリが prefers-color-scheme に入れて渡すので、標準の配色は `@media (prefers-color-scheme: dark)` で書き、開いたまま変わっても読み直さずに切り替わるようにする。ページに明暗の切り替えを置くときは、選んだ値を html の data-theme と localStorage に入れて、メディアクエリより優先する。まだ選んでいなければ data-theme を付けず、「自動」を選んだら data-theme と保存した値を消す。kind が markdown なら、content は表とチェックリストを含む GFM の Markdown で、アプリがページにして見せる。結果の link を返事やコメント、タスクの説明に書くと、押すとページを開くチップになる。task_id を渡すと、そのタスクに付き、タスクの詳細にチップが出る。タスクを消すと一緒に消える。ほかのアーティファクトを組み合わせた 1 枚のページも作れる。parts に部品のアーティファクトを並べ、frame にフレームワークを渡す。フレームワークは、レイアウトと動きだけを書いた html のアーティファクトで、部品を出す所に <malakt-slot name=\"main\"></malakt-slot> を書く。開くたびに、アプリがその slot を、その slot の部品の中身に置き換える。markdown の部品はアプリが HTML にする。slot の中に書いたものは、部品がないときに出る。frame を省くと、部品を上から順に並べた文書のページになる。ページのファイルは、組み合わせ・フレームワーク・部品に置いたものを同じ場所から読める。部品を直すと、開いている組み合わせのページも読み直される。ページの JavaScript は、そのページにつないだ部品を読んで書ける。`await window.malakt.parts()` は、部品の slot・id・title・kind・page（その部品だけのページのパス）と、markdown と html の部品の content（元の Markdown か HTML）、markdown の部品の html を返す。`await window.malakt.save(id, content)` は、部品を書き換えて、ページを読み直す。3 つ目の引数に {reload: false} を渡すと読み直さないので、返った html をページに入れる。`await window.malakt.render(markdown)` は、Markdown を HTML にして返す。書けるのは、そのページの markdown と html の部品だけ。読んだあとでほかの場所が書き換えた部品には書かず、失敗する。slot を <malakt-slot name=\"main\" as=\"page\"></malakt-slot> と書くと、その slot の部品は、フレームワークに混ぜずに、部品だけのページとして枠（iframe）の中に出る。スクリプトとスタイルが混ざらないので、ゲームやアプリのように自分のスクリプトで動く部品はこれで出す。枠は置いた要素いっぱいに広がるので、slot を置く要素に高さを付ける。この部品を save で書き換えると、ページは読み直さず、その枠だけを読み直す。「左にコードのエディタ、右に動くゲーム」のように、あるアーティファクトでほかのアーティファクトを書きながら動かすページは、エディタのアーティファクトとゲームのアーティファクトを別に作り、これでつなぐ。表示したページの上でそのまま書き換える編集は、作らなくてよい。アプリ内ブラウザの鉛筆か Ctrl+E（Mac は ⌘E）で、slot に入った markdown と html の部品や、単独の markdown と html のページを、表示したままその上で書き換えて保存できる。図の中のラベルやボタンを含むすべての文言は、スクリプトが止まっても表示される HTML の文字かインライン SVG の <text>・<tspan> にする。既存の図では形や配置を保ち、画像・canvas・スクリプトだけで描いた文言をこの形に直す。「ダイレクトに編集」「プレビュー編集」「その場で編集」は、この編集を指す。ページに編集のボタンを置くときは `window.malakt.edit()` を呼ぶ。この編集はスクリプトを止めて開くので、文章を見せるフレームワークは、スクリプトで描かずに slot に部品を出す。原文（Markdown や HTML のソース）を横に出してプレビューを書き換える画面は、ユーザーがはっきり頼んだときだけ作る。ダウンロードしたページには window.malakt がないので、ないときは編集の操作を出さない。kind が markdown で content を渡すと、アプリが main の slot のあるフレームワークを探して、その中に出す。frame を渡さないとき、フレームワークが 1 つならそれを使い、なければ markdown だけのページにする。フレームワークを使ったときは、組み合わせのアーティファクトと markdown の部品を一度に作り、結果の frame に使ったフレームワーク、part に markdown の部品を返す。直すときは、part の id で update_artifact を呼ぶ。frame を渡さず、候補が複数あるときは、markdown だけのページを作って、候補の frames、ask_choice に渡す options、そのあとにすることの next を返す。")
@writes
op create_artifact(
  @doc("題名。タブとチップに出る")
  title: string,

  @doc("中身の書き方。標準は html")
  kind?: "html" | "markdown",

  @doc("中身。4 MB まで。folder と一緒には渡せない")
  content?: string,

  @doc("取り込むフォルダーの絶対パス。index.html が中身になり、ほかのファイルはページと一緒に置く。ファイルは 1 つ 4 MB まで。Windows で WSL の中のフォルダーは \\\\wsl.localhost\\<ディストリビューション>\\home\\… の形で渡す")
  folder?: string,

  @doc("ページと一緒に置く文字のファイル")
  files?: ArtifactFile[],

  @doc("フレームワークにする html のアーティファクトの ID か題名。parts か、kind が markdown の content と一緒に渡す。kind が markdown のときは、スキルかユーザーの発言で決まっているときだけ渡し、フレームワークを使わないと決まっているときは none を渡す")
  frame?: string,

  @doc("組み合わせる部品。渡すと、content のない、組み合わせのアーティファクトになる")
  parts?: ArtifactPart[],

  @doc("付けるタスク")
  task_id?: string,
): void;

@doc("アーティファクトを変える。渡した項目だけが変わる。開いているページは、新しい中身で読み直される。誤字、値、名指しされた 1 文のように直す所が決まっているときは、content で全体を書き直さずに edits を使う。新しい情報・質問・指摘で内容が変わるときは、今の中身に文や節を追加するだけにせず、その情報を知ったうえで最初から書く形に、題名・結論・見出しの並びを決め直して、content で全体を書き直す。明暗を追加する・直すときは、create_artifact の明暗の順に合わせる。")
@writes
op update_artifact(
  id: string,

  @doc("題名")
  title?: string,

  @doc("中身の書き方")
  kind?: "html" | "markdown",

  @doc("中身の全体。4 MB まで。edits と一緒には渡せない")
  content?: string,

  @doc("中身の書き換え。上から順に行う。1 つでも当てはまらなければ、何も変えない")
  edits?: ArtifactEdit[],

  @doc("取り込み直すフォルダーの絶対パス。index.html が中身になり、置いてあったファイルはフォルダーの中身に入れ替わる。content や edits と一緒には渡せない")
  folder?: string,

  @doc("ページと一緒に置く文字のファイル。同じパスのファイルは書き換わる")
  files?: ArtifactFile[],

  @doc("消すファイルのパス")
  remove_files?: string[],

  @doc("組み合わせのアーティファクトのフレームワークを、この ID か題名の html のアーティファクトに替える")
  frame?: string,

  @doc("組み合わせのアーティファクトの部品を、この並びに入れ替える。id と空の parts だけを渡すと、部品をすべて外す")
  parts?: ArtifactPart[],

  @doc("付けるタスク。空でタスクから外す")
  task_id?: string,
): void;

@doc("アーティファクトを削除する。")
@writes
op delete_artifact(id: string): void;

@doc("アーティファクトのバージョンの一覧を、新しい順に返す。アーティファクトは保存のたびにバージョンが 1 つ追加され、過去のバージョンは消えず、書き換わらない。組み合わせのアーティファクトの ID を渡すと、部品のバージョンも並ぶ。バージョンごとに、アーティファクトの id、そのバージョンの題名 title、番号 n、保存した時刻 at、保存した人 by、本文で足した行の数 added と消した行の数 removed、最新のバージョンかどうか latest を返す。過去のバージョンを戻したバージョンには、戻したバージョンの番号 restored が付く。バージョンの中身は get_artifact に revision を渡して読む。")
op list_artifact_versions(id: string): void;

@doc("アーティファクトを過去のバージョンの中身に戻す。題名・中身・ファイルがそのバージョンと同じになり、新しいバージョンとして追加される。それまでのバージョンは残る。開いているページは読み直される。")
@writes
op restore_artifact_version(
  id: string,

  @doc("戻すバージョンの番号。list_artifact_versions の n")
  revision: int32,
): void;

@doc("AI bot の一覧を返す。bot ごとに名前・インストラクション・アイコン・色・背景・吹き出しの色の bubbles・覚えたことの memories がある。ユーザーは bot を選んで話し、選んだ bot のインストラクションに従って答える。main が true の bot がメインの bot。bot を決めていない仕事は、メインの bot がする。bot を決めていない仕事は、タスクの整理、コメントからの更新、定期チェック、繰り返しと定時タスクの AI への指示、bot を選んでいない会話。")
op list_ai_bots(): void;

@doc("AI bot を追加する。アイコンは set_bot_icon で変える。")
@writes
op create_ai_bot(
  @doc("名前")
  name?: string,

  @doc("この bot への指示。口調・役割・得意なことを書く")
  instructions?: string,
): void;

@doc("SVG を書いて画像を作り、アプリに取り込む。返る name は update_ai_bot の background の image: と shape=、set_bot_icon と set_workspace_icon の icon に使える。")
@writes
op create_image(
  @doc("SVG の中身。<svg で始まる。大きさや複雑さに上限はない")
  svg: string,
): void;

@doc("AI bot を変える。渡した項目だけが変わる。アイコンと色は set_bot_icon で変える。")
@writes
op update_ai_bot(
  id: string,

  @doc("名前")
  name?: string,

  @doc("この bot への指示")
  instructions?: string,

  @doc("毎日この HH:MM の時刻に、bot が今日のタスクを見て、通知で声をかける。09:00 の形で書く。空文字でやめる")
  check_in?: string,

  @doc("会話の画面の背景。層を空白で区切って好きなだけ並べ、書いた順に下から重ねる。同じ種類も何度でも重ねられる。塗りの層は tint（色を敷く）・fade（グラデーション）・lines（斜めの線）・image:画像。動きの層は sparkle（形がきらめく）・float（形がふわふわ漂う）・spin（形が回る）・fall（形が流れ落ちる）。層の後ろに : を付け、色と項目をカンマで区切って並べる。色は #rrggbb か #rgb でいくつでも書け、塗りは上から順につなぎ、lines は最初が線で残りが地、動きは形ごとに順に使う。色を書かないと bot の色になる。項目は 名前=値 で書く。alpha は濃さで 0〜1、1 で色そのまま。tint は alpha。fade は alpha と angle（向きの角度、0 で下から上、90 で左から右、180 で上から下）。lines は alpha・width（線の太さ px）・gap（線の間 px）。image は alpha・veil（上に重ねるテーマの色の濃さ 0〜1、0 で画像そのまま）・fit（cover・contain・fill・none）。動きは alpha・count（数）・size（大きさ px、8-40 のように幅でも書ける）・speed（速さの倍率）・angle（向きの角度、fall と float は進む向き、sparkle と spin は形の傾き）・shape（形）・seed（並びを変える整数）。shape は star・dot・rays、find_icons で見つかるアイコンの名前、SVG の画像ファイルの絶対パス、create_image で作った画像の名前のどれか。画像には PNG・JPEG・SVG・WebP・GIF の画像ファイルの絶対パスか、create_image で作った画像や list_ai_bots の icon と background にある custom- で始まる名前を書く。パスの先頭の ~ はホーム、空白を含むパスは \"\" で囲む。ユーザーが添えた画像はそのファイルのパスを書く。ファイルは元の大きさのままアプリに取り込まれ、background は取り込んだ画像の名前になる。欲しい画像がなければ、SVG を書いて create_image で作る。vivid を追加すると、alpha を書いていない層がまとめて濃くなる。text:#rrggbb は背景の上のテーマのグレーの文字とアイコンの色で、層ではない。地を塗った所と色の付いた文字はそのまま。shadow は背景の上の文字とアイコンの下に敷くふちどりで、層ではない。書かなければふちどりはなく、色・width・blur のどれかを書くと濃さ 1 で付く。色を 1 つと alpha（濃さ 0〜1、0 でふちどりなし）・width（文字の周りを塗りつぶす幅 px、標準 1.5）・blur（その外でぼかして消える幅 px、標準 1.5）を書け、色を書かないと、text があれば文字の反対の白か黒、なければテーマの地の色になる。数や濃さに上限はない。fade:#ff4fa3,#ffd23f,angle=135 image:custom-0123456789abcdef01234567,veil=0.2 sparkle:#ffffff,#ffd23f,count=300,size=4-18,speed=1.5 fall:#ffb3d9,shape=heart,count=60,angle=160 vivid の形で書く。動きだけを書くと、色を敷かずに動きだけになる。空文字で背景なし list_plugins の styles にある plugin:ID/素材ID も使える。")
  background?: string,

  @doc("会話の吹き出しの色。bot は bot の台詞、me はユーザーの発言の吹き出し。bot:項目 me:項目 を空白で区切って書く。項目はカンマで区切り、fill（塗り）・text（文字）・border（枠）は #rrggbb か #rgb、alpha は塗りの濃さで 0〜1。色だけを並べると fill・text・border の順になる。fill だけを書くと、文字は塗りの上で読める色になる。bot.light・bot.dark・me.light・me.dark はライトとダークのときだけ、bot と me の上に重ねる。背景を変えたら、背景の上で文字が読める組み合わせを選んで一緒に変える。bot:fill=#ffe4f0,text=#8a1f5c,border=#ff8fc8 me:fill=#d6409f,text=#ffffff bot.dark:fill=#4a1d33,text=#ffd6e8 の形で書く。空文字で標準の色")
  bubbles?: string,

  @doc("true でこの bot をメインの bot にする。それまでのメインの bot と入れ替わる")
  main?: boolean,
): void;

@doc("AI bot を削除する。最後の 1 つは消せない。")
@writes
op delete_ai_bot(id: string): void;

@doc("bot に覚えさせる。ユーザーの好み、直されたこと、これから先も覚えておいてほしいことを 1 文で書く。覚えたことは、その bot と話すたびにメッセージに添えられる。同じものは 1 つだけ残る。")
@writes
op remember_for_bot(bot_id: string, fact: string): void;

@doc("bot が覚えたことを 1 つ消す。fact は list_ai_bots の memories にある文そのまま。")
@writes
op forget_for_bot(bot_id: string, fact: string): void;

@doc("ポモドーロタイマーの今の状態、設定、今日の作業の合計を返す。状態は、work / short_break / long_break の段 phase、ready / running / paused の run、残り秒、作業しているタスク、済んだ作業の数。設定には表示テーマの face を含む。")
op get_pomodoro(): void;

@doc("ポモドーロタイマーを操作する。start は始める操作で、一時停止していれば続きから。task_id を渡すと、そのタスクで測る。pause は一時停止。stop は止めて最初の作業に戻す。skip は今の段を飛ばして次へ進む。set_task は作業するタスクを変え、task_id を null か省くとタスクなし。set_settings は渡した項目だけ変える。作業の段が終わると、測った時間がタスクの作業の記録に残る。work_media / break_media は、作業 / 休憩を始めたときに OS で再生中の音楽をどうするかで、none / play / pause。")
op pomodoro(
  action: "start" | "pause" | "stop" | "skip" | "set_task" | "set_settings",
  task_id?: string | null,
  work_minutes?: PomodoroMinutes,
  short_break_minutes?: PomodoroMinutes,
  long_break_minutes?: PomodoroMinutes,

  @doc("長い休憩までの作業の回数")
  @minValue(1) @maxValue(12) rounds?: int32,

  @doc("作業が終わったら休憩をそのまま始める")
  auto_break?: boolean,

  work_media?: PomodoroMedia,
  break_media?: PomodoroMedia,

  @doc("表示テーマ。輪・ジャケット・アナログ時計・ドット・セグメント・フリップ・ローマ数字・漢数字・ミニマル・トマト。set_settings で渡す")
  face?: "ring" | "jacket" | "analog" | "dots" | "segments" | "flip" | "roman" | "kanji" | "minimal" | "tomato",
  @doc("plain / progress / jacket / image:custom-… (create_image) / plugin:ID/素材ID (list_plugins の styles)。空文字で標準。")
  background?: string,
  @doc("#RRGGBB。空文字で標準。")
  accent?: string,
  font?: "" | "mono" | "sans" | "serif" | "bold" | "light",
  @doc("背景の追加スタイル。background-color, --gradient-end, color, accent-color は #RRGGBB、font-family は font と同じ。; で区切り、空文字で解除。")
  css?: string,
  @doc("終了音。list_plugins の sounds にある plugin:ID/素材ID。空文字で無音。")
  sound?: string,
  @doc("休憩終了音。指定は sound と同じ。")
  break_sound?: string,
): void;

@doc("タイマーの今の状態を返す。mode は、決めた時間から 0 まで数える countdown か、0 から数える stopwatch。run は ready / running / paused / done で、done はカウントダウンが 0 になって止まった状態。カウントダウンの長さ length_seconds、画面に出している時間 shown_seconds とその文字 shown_text、表示テーマ face。shown_seconds は、カウントダウンでは残り、ストップウォッチでは進んだ時間。")
op get_timer(): void;

@doc("タイマーを操作する。start は始める操作で、一時停止していれば続きから、終わっていれば最初から。pause は一時停止。reset は止めて最初に戻す。set は seconds か text でカウントダウンの長さを決めて最初に戻し、mode も渡せる。add はカウントダウンに seconds 秒追加し、動いていればそのまま続く。mode だけを渡して set にすると、カウントダウンとストップウォッチを切り替えて最初に戻る。start や set に seconds や text を渡すと、mode を渡さなければ、ストップウォッチのときもカウントダウンになる。カウントダウンが 0 になると、アプリの通知と OS の通知が出る。")
op timer(
  action: "start" | "pause" | "reset" | "set" | "add",
  mode?: "countdown" | "stopwatch",

  @doc("秒。1〜359999。359999 秒は 99 時間 59 分 59 秒")
  @minValue(1) @maxValue(359999) seconds?: int32,

  @doc("長さの文字。「5」は 5 分。「1:30」「1:00:00」「1時間30分」「90秒」の形も読む")
  text?: string,

  @doc("表示テーマ。輪・ジャケット・アナログ時計・ドット・セグメント・フリップ・ローマ数字・漢数字・ミニマル・砂時計。face だけを渡して set にすると、時間はそのまま")
  face?: "ring" | "jacket" | "analog" | "dots" | "segments" | "flip" | "roman" | "kanji" | "minimal" | "hourglass",
  @doc("plain / progress / jacket / image:custom-… (create_image) / plugin:ID/素材ID (list_plugins の styles)。空文字で標準。")
  background?: string,
  @doc("#RRGGBB。空文字で標準。")
  accent?: string,
  font?: "" | "mono" | "sans" | "serif" | "bold" | "light",
  @doc("背景の追加スタイル。background-color, --gradient-end, color, accent-color は #RRGGBB、font-family は font と同じ。; で区切り、空文字で解除。")
  css?: string,
  @doc("終了音。list_plugins の sounds にある plugin:ID/素材ID。空文字で無音。")
  sound?: string,
): void;

@doc("ポモドーロで測った作業の記録を新しい順に返す。task_id でそのタスクだけ、YYYY-MM-DD の since でその日以降だけ。合計の秒数も返す。")
op list_work_logs(
  task_id?: string,
  since?: string,
  @minValue(1) @maxValue(500) limit?: int32,
): void;

@doc("OS の通知とリマインダーで、期限をいつ知らせるかを返す。task_id を渡すと、そのタスクで使うものを返し、own が null なら全体の標準のまま。")
op get_due_alerts(task_id?: string): void;

@doc("期限をいつ知らせるかを変える。渡した項目だけが変わる。task_id を省くと全体の標準、渡すとそのタスクだけの上書き。timed_minutes は時刻つきの期限の何分前かの配列で、0 で期限ちょうど、[] で知らせない。[0, 5, 60, 1440] の形で渡す。date_days は日付だけの期限の何日前かで、0 で当日、1 で前日、[] で知らせない。タスクで null を渡すと、その側は標準に合わせる。hour は日付だけの期限を知らせる 0〜23 時の時刻で、全体にだけ渡せる。")
@writes
op set_due_alerts(
  task_id?: string,
  timed_minutes?: AlertMinutes[] | null,
  date_days?: AlertDays[] | null,
  @minValue(0) @maxValue(23) hour?: int32,
): void;

@doc("設定の「タスク」「ワークスペース」のページの全体の標準を返す。new_task は画面でタスクを追加したときの最初の値で、ワークスペースの初期値があればそちらが先。all_done_completes は担当者全員が自分の分を完了にしたらタスクも完了にするか。stats は統計の標準の期間と週の区切り。new_workspace は新しいワークスペースの追加位置と AI のアイコンの自動選択。")
op get_task_preferences(): void;

@doc("設定の「タスク」「ワークスペース」のページの全体の標準を変える。渡した項目だけが変わる。先に全部の値を確認し、1 つでも正しくなければ何も変えない。")
@writes
op set_task_preferences(
  @doc("新しいタスクの状態")
  status?: "needs_action" | "in_process",

  @doc("新しいタスクの優先度")
  priority?: "none" | "high" | "mid" | "low",

  @doc("新しいタスクの担当。me で自分、none で担当なし")
  assignee?: "me" | "none",

  @doc("新しいタスクの期限。追加した日から数える")
  due?: "none" | "today" | "tomorrow" | "week",

  @doc("ホーム・すべてのタスクで追加したタスクを入れるワークスペースの ID。null か空で未所属")
  workspace_id?: string | null,

  @doc("一覧の追加行で選んだ状態・優先度・担当を覚えるか")
  remember_quick?: boolean,

  @doc("担当者全員が自分の分を完了にしたら、タスクも完了にするか")
  all_done_completes?: boolean,

  @doc("統計を開いたときの期間")
  stats_period?: "week" | "month" | "quarter" | "year" | "all",

  @doc("90 日の統計の週の区切り。rolling は今日から 7 日ずつ")
  stats_week?: "rolling" | "monday" | "sunday",

  @doc("新しいワークスペースを先頭に追加するか。false で末尾")
  workspace_first?: boolean,

  @doc("新しいワークスペースに名前を付けたら AI がアイコンを選ぶか")
  workspace_ai_icon?: boolean,
): void;

@doc("予想工数と所要時間の統計を返す。workspace_id を渡すとサブワークスペースを含むそのワークスペース、省くと全体。period で、その期間に終わったタスクだけを数える。完了数・所要時間の合計／平均／中央値・予想工数に収まった割合・予想工数に対する所要時間の割合・未完了の予想工数の合計を、全体と担当者ごとに返す。所要時間は、タスク → ワークスペース → 全体の標準の順に決まるタスクごとの基準で数えた時計の経過で、ポモドーロの作業時間とは別。")
op get_time_stats(
  workspace_id?: string,

  @doc("7 日 / 30 日 / 90 日 / 1 年 / すべて。省くと設定の「統計」の期間で、最初は month")
  period?: "week" | "month" | "quarter" | "year" | "all",
): void;

@doc("どこから数え、どこまで数えるかの、所要時間の基準を変える。workspace_id を省くと全体の標準、渡すとそのワークスペースの基準で、サブワークスペースも従う。ワークスペースで basis に null を渡すと、親のワークスペースか全体の標準に合わせる。タスクごとの基準は update_task の time_basis で変える。")
@writes
op set_time_basis(
  workspace_id?: string,

  @doc("基準。null はワークスペースだけ")
  basis: TimeBasis | null,
): void;

@doc("タスクに繰り返しを付ける・変える・外す。繰り返しのあるタスクは、次の回の時刻になるとアプリがタスクを複製して次の回を作り、繰り返しは新しい回へ移る。開始日と期限は回の日に合わせてずれる。ai_instruction を付けると、回を作ったときにアプリの AI がその指示を実行して、結果をその回のタスクにコメントする。週次の報告の下書きに使える。アプリが動いている間だけ動く。渡した項目だけが変わる。")
@writes
op set_repeat(
  task_id: string,

  @doc("null で繰り返しを外す")
  repeat?: RepeatRule | null,

  @doc("回を作ったときに AI に頼むこと。空で頼まない")
  ai_instruction?: string,
): void;

@doc("定時タスクの一覧を返す。定時タスクは、決まった時刻が来るたびに、雛形から新しいタスクを 1 件作る設定。workspace_id を省くと、ワークスペースの外に作るものと、ワークスペースごとのものをすべて返す。")
op list_schedules(workspace_id?: string): void;

@doc("定時タスクを追加する。時刻が来るたびに、そのワークスペースに新しいタスクを 1 件作る。workspace_id を省くとワークスペースの外に作る。雛形には、説明・状態・優先度・担当と役・開始日・期限・通知・進捗・ラベル・URL・親タスク・ほかのワークスペース・サブタスクのタスクと同じ項目を決められ、決めていない項目にはワークスペースの初期値が入る。開始日と期限は、作った日の何日後かを start_days・due_days で決める。添付は add_schedule_attachment。ai_instruction を付けると、作ったタスクでアプリの AI がその指示を実行して、結果をそのタスクにコメントする。週次定例の報告の下書きに使える。前のタスクは書き換えない。1 つのタスクを毎回複製するなら set_repeat。アプリが動いている間だけ動く。schedule を省くと今日の曜日の毎週 9:00。")
@writes
op create_schedule(
  @doc("作るタスクのタイトル")
  title: string,

  ...OmitProperties<ScheduleFields, "title">,
  workspace_id?: string,
): void;

@doc("定時タスクを変える。作るタスクの項目も含めて、渡した項目だけが変わる。schedule を変えたときと、enabled を true にしたときは、次の時刻を今から決め直す。")
@writes
op update_schedule(...ScheduleFields, id: string): void;

@doc("ユーザーの PC のファイルを定時タスクの雛形に添付する。作るタスクには毎回この添付が付く。path はファイルの絶対パスで、先頭の ~ はホーム。1 ファイル 100 MiB まで。超えるファイルは zip に圧縮して添付する。")
@writes
@localFiles
op add_schedule_attachment(schedule_id: string, path: string): void;

@doc("定時タスクの雛形から添付を外す。作ったタスクの添付は残る。")
@writes
op delete_schedule_attachment(id: string): void;

@doc("定時タスクを削除する。作ったタスクは残る。止めるだけなら update_schedule で enabled を false にする。")
@writes
op delete_schedule(id: string): void;

@doc("bot のルーティンの一覧を返す。bot のルーティンは、決まった時刻が来るたびに、bot がワークスペースで指示を実行する設定。workspace_id を省くと、ワークスペースの外のものと、ワークスペースごとのものをすべて返す。")
op list_routines(workspace_id?: string): void;

@doc("bot のルーティンを追加する。時刻が来るたびに、bot がそのワークスペースのタスクを読んで instruction を実行し、結果を通知に出す。workspace_id を省くとワークスペースの外で実行する。毎週月曜 15:00 に今週のタスクのまとめを書く、のように使う。タスクは作らない。時刻ごとに新しいタスクを作るなら create_schedule、1 つのタスクを毎回複製するなら set_repeat。今日の回の時刻がまだなら、最初の回は今日。コマンドの実行とエージェントへの依頼は、確認なしで行う。削除と取り込みは、ルーティンからはできない。アプリが動いている間だけ動く。schedule を省くと今日の曜日の毎週 9:00、bot_id を省くとメインの bot。")
@writes
op create_routine(
  @doc("名前")
  name: string,

  workspace_id?: string,

  @doc("実行する bot。list_ai_bots の id")
  bot_id?: string,

  schedule?: ScheduleRule,

  @doc("bot に頼むこと。空の間は実行しない")
  instruction?: string,

  @doc("GitHub のリポジトリ。owner/name か URL。入れると、時刻でなくブランチに新しいコミットがあったときに実行する。空文字で時刻に戻す")
  repository?: string,

  @doc("見るブランチ。省くと main")
  branch?: string,

  @doc("プラグインの定期実行。list_plugins の watches の id。入れると、時刻でなく内容が変わったときに実行する。空文字で時刻に戻す")
  watch?: string,

  @doc("true で、MCP の HTTP 接続の /webhook/<ルーティンの id> への POST を受けたときに実行する")
  webhook?: boolean,

  @doc("added か completed。入れると、時刻でなくタスクの追加か完了があったときに実行する。空文字で時刻に戻す")
  task_trigger?: string,

  @doc("false で止めておく。標準は true")
  enabled?: boolean,
): void;

@doc("bot のルーティンを変える。渡した項目だけが変わる。schedule を変えたときと、enabled を true にしたときは、次の時刻を今から決め直す。")
@writes
op update_routine(
  id: string,
  name?: string,
  bot_id?: string,
  schedule?: ScheduleRule,
  instruction?: string,
  repository?: string,
  branch?: string,
  watch?: string,

  @doc("true で、MCP の HTTP 接続の /webhook/<ルーティンの id> への POST を受けたときに実行する")
  webhook?: boolean,
  task_trigger?: string,
  enabled?: boolean,
): void;

@doc("bot のルーティンを、時刻を待たずに 1 回実行する。アプリが 1 分以内に始め、結果を通知に出す。次の時刻は変わらない。止めているルーティンでも実行する。")
@writes
op run_routine(id: string): void;

@doc("bot のルーティンを削除する。止めるだけなら update_routine で enabled を false にする。")
@writes
op delete_routine(id: string): void;

@doc("外部通知のルールの一覧を、上から見る順で返す。外部通知は、ほかのアプリの OS の通知と、アプリ内ブラウザのページの通知を受け取り、最初に合ったルールの指示でメインの bot が動く設定。受け取るかどうかは set_ai_settings の catch_os と catch_browser。")
op list_catch_rules(): void;

@doc("外部通知のルールを、一覧の最後に追加する。app・text・skip は正規表現で、大文字と小文字を区別しない。空なら app と text はすべてに合い、skip は何も除かない。text と skip は通知の題名と本文に当てる。instruction を空にすると、通知の中身からやることをタスクにする。メインの bot は、通知から動くときコマンドの実行と削除はできない。")
@writes
op create_catch_rule(
  @doc("名前")
  name: string,

  @doc("通知元のアプリの名前か、ページのホストに当てる正規表現")
  app?: string,

  @doc("合う通知だけを通す正規表現")
  text?: string,

  @doc("合う通知を除く正規表現")
  skip?: string,

  @doc("メインの bot に頼むこと")
  instruction?: string,

  @doc("false で止めておく。標準は true")
  enabled?: boolean,
): void;

@doc("外部通知のルールを変える。渡した項目だけが変わる。")
@writes
op update_catch_rule(
  id: string,
  name?: string,
  app?: string,
  text?: string,
  skip?: string,
  instruction?: string,
  enabled?: boolean,
): void;

@doc("外部通知のルールを削除する。止めるだけなら update_catch_rule で enabled を false にする。")
@writes
op delete_catch_rule(id: string): void;

@doc("通知の保存期間を返す。keep は 1d が 1 日、3d が 3 日、1w が 1 週間、1m が 1 か月、3m が 3 か月。")
op get_notice_keep(): void;

@doc("通知の保存期間を変える。届いてから keep の期間がたった通知は、既読でも未読でも自動で消える。keep は 1d が 1 日、3d が 3 日、1w が 1 週間、1m が 1 か月、3m が 3 か月。")
@writes
op set_notice_keep(keep: "1d" | "3d" | "1w" | "1m" | "3m"): void;

@doc("ほかの人が完了チケットで完了を報告したときに、通知を作るかの設定を返す。")
op get_done_notices(): void;

@doc("ほかの人が完了を報告したときに、通知を作るかを変える。渡した項目だけが変わる。enabled は全体のオン・オフ。when は、1 人が自分の分を完了にするたびの each か、タスクが完了したときだけの finished。roles は R・A・C・I から 1 つ以上選び、完了にした人がこのどれかの役なら知らせる。muted_people は知らせない担当者の ID か名前、muted_workspaces は知らせないワークスペースの ID で、そのサブワークスペースも知らせない。どちらも渡すとその並びになり、[] で全員・全部を知らせる。")
@writes
op set_done_notices(
  enabled?: boolean,
  when?: "each" | "finished",
  roles?: Role[],
  muted_people?: string[],
  muted_workspaces?: string[],
): void;

@doc("issue、プルリクエスト、リポジトリ、ファイル、コミットの GitHub のリンクの中身を gh コマンドで取ってくる。")
@inAppOnly
op github_fetch(url: string): void;

@doc("GitHub 以外の Git ホスティングのリンクと、Subversion の URL の中身を取ってくる。Git ホスティングは GitLab・Bitbucket・Codeberg を含む Gitea / Forgejo・Azure DevOps で、issue、マージリクエスト・プルリクエスト、作業項目、リポジトリ、ファイル、コミットを読む。ユーザーがログイン済みの glab、tea、az、svn の CLI か、Bitbucket では git の認証情報で読む。")
@inAppOnly
op repo_fetch(url: string): void;

@doc("https://〜.slack.com/archives/… の Slack のメッセージへのリンクのメッセージと、そのスレッドの返信を Slack CLI で取ってくる。")
@inAppOnly
op slack_fetch(url: string): void;

@doc("ユーザーの PC でコマンドを 1 つ実行し、終了コードと出力を返す。PowerShell、bash、WSL のうち動くシェルは、ユーザーのメッセージの最後にアプリが書く。そのシェルの書き方で書く。claude -p、codex exec のようなコーディングエージェントの CLI への依頼には使えない。エージェントの CLI は terminal で対話モードのまま操作し、対話なしで頼むときは run_agents か run_agent で頼む。実行の前にユーザーに確認が出る。")
@confirm
@inAppOnly
op run_shell(command: string): void;

@doc("ユーザーの PC のファイルやフォルダーをごみ箱へ移す。ファイルを消すときは、コマンドでなくこれを使う。paths は絶対パス。先頭の ~ はホーム。1 つの作業で消すファイルが 10 個以上になるときは、ユーザーに確認が出る。フォルダーは中のファイルを数える。アプリの一時フォルダーの中は、ごみ箱へ移さずに消して数えない。WSL の中のファイルのように、ごみ箱へ移せないものはエラーを返す。")
@inAppOnly
op trash_files(paths: string[]): void;

@doc("画像を 1 枚生成して、ドキュメントの malakt-mahoz に保存し、会話に表示する。OpenAI の API キーを使い、料金がかかる。ユーザーが画像を作るよう頼んだときだけ使う。prompt は作る画像の内容。name は保存するフォルダーとファイルの名前で、依頼が分かる短い名前にする。size は省くとモデルが決める。model はユーザーが指定したときだけ渡し、省くと新しい画像のモデルを使う。")
@inAppOnly
op generate_image(
  prompt: string,
  name?: string,
  size?: "1024x1024" | "1536x1024" | "1024x1536",
  `model`?: string,
): void;

@doc("文章を読み上げた音声を mp3 で生成して、ドキュメントの malakt-mahoz に保存し、会話に再生できる形で出す。OpenAI の API キーを使い、料金がかかる。ユーザーが音声を作るよう頼んだときだけ使う。text は読み上げる文章そのもの。name は保存するフォルダーとファイルの名前で、依頼が分かる短い名前にする。voice と instructions（話し方）はユーザーが指定したときだけ渡す。")
@inAppOnly
op generate_speech(
  text: string,
  name?: string,
  voice?: "alloy" | "ash" | "ballad" | "coral" | "echo" | "fable" | "nova" | "onyx" | "sage" | "shimmer" | "marin" | "cedar",
  instructions?: string,
): void;

@doc("ユーザーの PC の画像・PDF・動画・音声のファイルを自分で見る。path は絶対パス。中身が次の入力に入るので読める。スクリーンショットや、ほかのツールで保存したファイルを確かめるときに使う。pages は PDF のページで、「3」か「11-20」の形。一度に 10 ページまで。path を省くと、アプリ内ブラウザのページの見えている範囲を撮って見る。tab でタブを選び、省くとユーザーが見ているタブ。タスクやコメントの添付は、stage_files で書き出してから path に渡す。")
@inAppOnly
op view_image(path?: string, pages?: string, tab?: int32): void;

@doc("ユーザーの PC のコーディングエージェントの CLI に作業を頼み、終わったら結果を返す。対話なしで頼む、分けられない 1 つの作業と、前の会話の続きに使う。対象や観点ごとに分けられる依頼は run_agents で並列に頼む。コードを読む・直す、プルリクエストのレビューのように、リポジトリの中での作業に使う。agent は頼む CLI で、Claude Code の claude、Antigravity の agy、pi、codex、Cursor の agent コマンドの cursor、opencode。prompt は頼む内容。dir は作業するフォルダーで、リポジトリの場所。渡さなければ、シェルの今の場所。結果には会話の ID の session_id が付く。同じ会話の続きを頼むときは、同じ agent とその session_id を渡す。options は CLI に渡すほかのオプション。ユーザーが言ったモデルと effort は options に書く。claude なら --model sonnet --effort xhigh、codex なら -m モデル -c model_reasoning_effort=high。ユーザーは、チャットに出るボタンから、この会話を対話モードで続けられる。実行の前にユーザーに確認が出る。エージェントには、アプリの中のアーティファクト、タスク、添付、会話の発言が見えない。それらを渡すときは、stage_files でファイルに書き出して、返ったパスを prompt に書く。")
@confirm
@inAppOnly
op run_agent(
  agent: "claude" | "agy" | "pi" | "codex" | "cursor" | "opencode",
  prompt: string,
  dir?: string,
  session_id?: string,
  options?: string,
): void;

@doc("run_agents で頼む作業 1 つ")
@closed
model AgentJob {
  @doc("作業の名前。task_id を省いたときは、この名前でタスクを作る")
  title: string;

  @doc("頼む内容。ほかの作業の文は見えないので、対象と、してほしいことを全部書く")
  prompt: string;

  @doc("結果をコメントに書くタスクの ID。省くと、title で新しいタスクを作る")
  task_id?: string;

  @doc("この作業だけ別の CLI に頼むとき")
  agent?: "claude" | "agy" | "pi" | "codex" | "cursor" | "opencode";

  @doc("この作業だけ別のフォルダーで動かすとき")
  dir?: string;

  @doc("この作業だけ別のオプションを渡すとき")
  options?: string;

  @doc("前の会話の続きを頼むとき、その結果の session_id。失敗した作業の続きにも使える")
  session_id?: string;
}

@doc("いくつもの作業を、ユーザーの PC のコーディングエージェントの CLI に並列で頼む。全部が終わるのは待たず、最初に終わった作業の結果を返す。残りの作業は裏で動き続け、終わったものから順に、その結果がこの会話に届く。届いたらその都度処理して、ユーザーに短く伝える。結果を待つためのツールは呼ばない。「全部レビューして」のように、対象がいくつもあって対象ごとの結果をタスクのコメントに残す依頼と、ユーザーが「-p で」「対話なしで」と言った依頼に使う。ユーザーが CLI の名前を挙げて頼んだ作業は、terminal でその CLI を対話モードで操作する。対象 1 つを 1 つの作業にし、対象が 1 つなら観点 1 つを 1 つの作業にして、1 回の呼び出しに全部入れる。画面には、作業 1 つが 1 行で、経過時間と、会話の続きをターミナルで開くボタンと一緒に出る。title は、作業の種類と対象が分かる名前にする。作業ごとにタスクが 1 つ要る。もうあるタスクは task_id で渡し、ないものはアプリが title で作る。parent_id を渡すとそのサブタスク、workspace_id を渡すとそのワークスペースに作る。頼んだ作業は、件数にかかわらず全部すぐに同時に始まる。同時に動かす数にも、1 回に頼める件数にも上限はない。終わった作業の結果は、アプリがそのタスクのコメントに書き、会話の続きを開くボタンを付ける。add_comment で同じ結果を書かない。作業が動く時間に上限はない。途中で終わった作業の結果にも session_id が付き、その作業に session_id を渡して頼み直すと続きから始まる。agent・dir・options は全部の作業に使う値。作業ごとに変えるときは、その作業に書く。dir を分けなければ、全部の作業が同じフォルダーで動く。cargo build、npm install のような同じビルド、テスト、依存のインストールを作業ごとに走らせると、同じフォルダーで同時に走って重くなるか、待たされる。どの作業で走らせるかを決めて、その作業の prompt にだけ書く。ユーザーが言ったモデルと effort は options に書く。claude なら --model sonnet --effort xhigh、codex なら -m モデル -c model_reasoning_effort=high。実行の前に、ユーザーに確認が 1 回出る。エージェントには、アプリの中のアーティファクト、タスク、添付、会話の発言が見えない。それらを渡すときは、stage_files でファイルに書き出して、返ったパスを prompt に書く。")
@confirm
@inAppOnly
op run_agents(
  jobs: AgentJob[],
  agent?: "claude" | "agy" | "pi" | "codex" | "cursor" | "opencode",
  dir?: string,
  options?: string,

  @doc("新しく作るタスクの親タスク")
  parent_id?: string,

  @doc("新しく作るタスクを入れるワークスペース")
  workspace_id?: string,
): void;

@doc("stage_files の texts で書き出すファイル 1 つ")
@closed
model StagedText {
  @doc("ファイルの名前")
  name: string;

  @doc("ファイルの中身")
  content: string;
}

@doc("アプリの中にあるものを、ユーザーの PC の一時フォルダーにファイルとして書き出し、パスを返す。terminal で操作する CLI と、run_agent・run_agents で頼むエージェントには、アプリの中のアーティファクト、タスク、添付、この会話の発言が見えない。それらを渡すときは、中身を頼む文にコピーせず、これで書き出して、返った path を頼む文に書く。WSL のターミナルと WSL で動くエージェントには wsl_path を書く。action を省くと write。write は、渡したものをこの会話のフォルダーに書き出す。artifacts はアーティファクトの ID で、アーティファクトごとのフォルダーに、中身の index.html（Markdown は index.md）と、付いているファイルを書く。中身のファイルの名前は index に返す。CLI やエージェントが書き換えたアーティファクトのファイルは、import_staged_artifacts でアプリの中のアーティファクトに取り込める。組み合わせのアーティファクトは、frame と parts を書いた index.json と一緒に、部品のアーティファクトもそれぞれのフォルダーに書き出し、部品の ID を parts に返す。CLI やエージェントには部品の markdown を直してもらう。フレームは、ID を artifacts に渡したときだけ書き出す。同じアーティファクトを書き出し直すと、アーティファクトからなくなったファイルはフォルダーからも消える。書き出し先のファイルを CLI やエージェントが書き換えていたら、上書きせずにエラーでそのファイルを返す。tasks はタスクの ID で、get_task と同じ中身を JSON のファイルに書く。attachments は添付の ID。inputs は、この会話のユーザーの発言を新しいほうからいくつ書き出すかで、発言 1 つを 1 つのファイルに書き、発言に添えてあったファイルのパスを attached に返す。texts は、自分で書いた文をファイルにする。もう書き出してあって中身が同じファイルは書き直さない。list は、この会話で書き出してあるファイルの一覧。remove は、この会話で書き出したファイルを消す。CLI やエージェントが書き換えたファイルと、追加したファイルは消さずに残し、その場所を kept に返す。頼んだ作業が終わって、渡したファイルが要らなくなったら remove で消す。書き出したファイルは、会話を削除したときと、アプリを閉じたときにも同じように消える。")
@inAppOnly
op stage_files(
  action?: "write" | "list" | "remove",
  artifacts?: string[],
  tasks?: string[],
  attachments?: string[],
  inputs?: int32,
  texts?: StagedText[],

  @doc("書き出し先のファイルを CLI やエージェントが書き換えていても、アプリの今の中身で上書きするとき")
  overwrite?: boolean,
): void;

@doc("stage_files で書き出したアーティファクトのファイルを、ターミナルの CLI やエージェントが書き換えたあとで、アプリの中のアーティファクトに取り込む。アーティファクトを CLI やエージェントに直してもらうときは、stage_files で書き出して、返ったフォルダーのファイルを直すように頼み、終わったらこれを呼ぶ。取り込むのは、書き出したあとで変わったファイル、追加されたファイル、消されたファイルだけ。中身のファイル（結果の index の名前）はアーティファクトの中身になり、ほかのファイルは付いているファイルになる。artifacts は取り込むアーティファクトの ID で、省くと、この会話で書き出した全部のアーティファクトを確認する。組み合わせのアーティファクトの ID を渡すと、一緒に書き出した部品も確認する。結果の imported が false のアーティファクトは、CLI が何も変えていない。書き出したあとでアプリの中のアーティファクトが変わっていたら、取り込まずにエラーで知らせる。取り込みは元に戻せる。")
@inAppOnly
op import_staged_artifacts(
  artifacts?: string[],

  @doc("書き出したあとでアプリの中のアーティファクトが変わっていても、CLI やエージェントが変えたファイルで上書きするとき")
  overwrite?: boolean,
): void;

@doc("ほかの AI bot に、指示や質問を送る。ユーザーにほかの bot へ送るよう頼まれたときだけ使う。相手の bot は、自分のインストラクションと覚えたことに従って別の会話で実行し、終わったら返事を返す。bot_id は相手の bot で、list_ai_bots の id。message は相手に送る文。相手にはこの会話が見えないので、対象と、してほしいことを全部書く。ユーザーの指示は言い換えずに書き、ユーザーが言っていない禁止・条件・制限を追加しない。アプリは、頼んだもとのユーザーの発言を相手に添える。結果には、相手の返事と、その会話の ID の chat_id が付く。同じ会話の続きを送るときは、同じ bot_id とその chat_id を渡す。ユーザーは、その会話を別ウィンドウで見て、相手の bot に追加で指示できる。送る前の確認は出ない。1 回の返事でいくつもの bot に送ると、全部が同時に動く。bot_id を省くと、自分と同じ bot が別の会話で実行する。対象がいくつもある大きな作業を、リポジトリや検索の対象のような対象ごとに 2 つ以上に分けて同時に進めるときに、1 回の返事にまとめて呼ぶ。bot_id を省いた呼び出しが 1 回の返事に 1 つだけのときは、アプリが断る。対象が 1 つの作業は、分けずに自分で実行する。相手の bot がコマンドの実行・エージェントへの依頼・削除・取り込みをするときは、ユーザーに確認が出る。")
@inAppOnly
op ask_bot(message: string, bot_id?: string, chat_id?: string): void;
