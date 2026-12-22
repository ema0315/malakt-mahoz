import SwiftUI

private let parts = [("tasks", "ワークスペースとタスク"), ("bots", "bot"), ("profile", "タスクと bot"), ("work", "仕事一式"), ("bot_details", "bot と記憶・装飾")]
private let states = ["needs_action": "未着手", "in_process": "進行中", "completed": "完了", "cancelled": "中止"]
private let fields = [
    "title": "タイトル", "name": "名前", "description": "説明", "instructions": "指示", "memory": "記憶", "design": "会話の装飾", "due": "期限",
    "workspace": "ワークスペース", "parent": "親", "status": "状態", "start": "開始日", "priority": "優先度", "percent": "進捗", "parent_task": "親タスク",
    "links": "副所属", "categories": "ラベル", "urls": "リンク", "estimate": "予想工数", "time_basis": "所要時間の基準", "repeat": "繰り返し", "comment": "コメント",
    "task_ref": "関連タスク", "posted": "作成時刻", "comment_type": "種類・返信先", "pinned": "ピン留め", "resolved": "解決済み", "filename": "添付名",
    "bytes": "添付内容", "format": "形式", "body": "本文", "assets": "素材",
]

struct Devices<Label: View>: View {
    @ObservedObject var m: Mobile
    @ObservedObject var sync: Sync
    @ViewBuilder let label: () -> Label
    @State private var focus = Focus()

    private var idle: Bool { sync.phase.isEmpty && sync.addresses.isEmpty }
    private var ready: Bool { sync.conflicts.allSatisfy { sync.choices[$0] != nil } }

    var body: some View {
        VStack(alignment: .leading, spacing: s(2)) {
            Split(below: s(1)) { label() } control: {
                Plain(parts.first { $0.0 == sync.part }?.1 ?? "", tag: "peer-scope", tip: "同期する範囲", enabled: idle, more: true, soft: true) { rect in
                    m.layers.menu(rect, parts.map { part in Choice(part.1, "", part.0 == sync.part) { sync.part = part.0 } }, .topRight)
                }
            }
            if idle { connect } else if !sync.addresses.isEmpty { places } else if sync.phase == "照合コードの確認" { compare } else if sync.phase == "受信内容の確認" { check } else { waiting }
        }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("devices")
        .onChange(of: m.profile) { _ in sync.cancel() }
    }

    private var stop: some View { Btn("中止", fill: .ghost, size: .s, tag: "peer-stop") { sync.cancel() } }

    private func start() {
        let host = sync.endpoint.trimmingCharacters(in: .whitespacesAndNewlines)
        if host.isEmpty { focus.request() } else { sync.start(host, false) }
    }

    private var connect: some View {
        HStack(spacing: s(2)) {
            Entry(sync.endpoint, hint: "アドレス", tag: "peer-address", small: true, focus: focus, kind: .numbersAndPunctuation, action: .go, done: start) { sync.endpoint = $0 }
            Btn("接続", size: .s, tag: "peer-connect", run: start)
            Plain("待機", tag: "peer-listen") { _ in sync.listen() }
        }
    }

    private var places: some View {
        Wrap {
            ForEach(sync.addresses, id: \.self) { host in Plain(host, tag: "peer-host:\(host)") { _ in sync.start("\(host):0", true) } }
            stop
        }
    }

    private var waiting: some View {
        HStack(spacing: s(2)) {
            VStack(alignment: .leading, spacing: s(0.5)) {
                Quiet(sync.phase)
                if !sync.address.isEmpty { Txt(sync.address, mono: true).textSelection(.enabled).accessibilityIdentifier("peer-listening") }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            stop
        }
    }

    private var compare: some View {
        Wrap {
            Quiet("照合コード")
            Txt(sync.code, mono: true).accessibilityIdentifier("peer-code")
            HStack(spacing: s(1)) {
                stop
                Btn("一致", fill: .primary, size: .s, tag: "peer-approve") { sync.approve() }
            }
        }
    }

    private var check: some View {
        VStack(alignment: .leading, spacing: s(2)) {
            Quiet("変更 \(sync.changes.count) 件")
            ForEach(sync.changes.indices, id: \.self) { index in line(index) }
            HStack(spacing: s(1)) {
                Spacer(minLength: 0)
                stop
                Btn("反映", fill: .primary, size: .s, tag: "peer-apply", enabled: ready) { sync.apply() }
            }
        }
    }

    private func shown(_ field: String, _ value: String) -> String { value.isEmpty ? "（なし）" : field == "status" ? states[value] ?? value : value }

    private func line(_ index: Int) -> some View {
        let change = sync.changes[index]
        let field = change.text("field")
        return Wrap(gap: s(2), gapY: s(1)) {
            VStack(alignment: .leading, spacing: s(0.5)) {
                Txt("\(change.text("name")) · \(fields[field] ?? field)")
                Quiet("\(shown(field, change.text("before"))) → \(shown(field, change.text("after")))")
            }
            if change.flag("conflict") {
                HStack(spacing: s(1)) {
                    Chip("この端末", sync.choices[index] == false, tag: "peer-mine:\(index)") { sync.choices[index] = false }
                    Chip("相手", sync.choices[index] == true, tag: "peer-other:\(index)") { sync.choices[index] = true }
                }
            }
        }
    }
}
