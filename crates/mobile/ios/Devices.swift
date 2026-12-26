import SwiftUI

private var parts: [(String, String)] { [("tasks", tr("ワークスペースとタスク")), ("bots", "bot"), ("profile", tr("タスクと bot")), ("work", tr("仕事一式")), ("bot_details", tr("bot と記憶・装飾"))] }
private var states: [String: String] { ["needs_action": tr("未着手"), "in_process": tr("進行中"), "completed": tr("完了"), "cancelled": tr("中止")] }
private var fields: [String: String] { [
    "title": tr("タイトル"), "name": tr("名前"), "description": tr("説明"), "instructions": tr("指示"), "memory": tr("記憶"), "design": tr("会話の装飾"), "due": tr("期限"),
    "workspace": tr("ワークスペース"), "parent": tr("親"), "status": tr("状態"), "start": tr("開始日"), "priority": tr("優先度"), "percent": tr("進捗"), "parent_task": tr("親タスク"),
    "links": tr("副所属"), "categories": tr("ラベル"), "urls": tr("リンク"), "estimate": tr("予想工数"), "time_basis": tr("所要時間の基準"), "repeat": tr("繰り返し"), "comment": tr("コメント"),
    "task_ref": tr("関連タスク"), "posted": tr("作成時刻"), "comment_type": tr("種類・返信先"), "pinned": tr("ピン留め"), "resolved": tr("解決済み"), "filename": tr("添付名"),
    "bytes": tr("添付内容"), "format": tr("形式"), "body": tr("本文"), "assets": tr("素材"),
] }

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
                Plain(parts.first { $0.0 == sync.part }?.1 ?? "", tag: "peer-scope", tip: tr("同期する範囲"), enabled: idle, more: true, soft: true) { rect in
                    m.layers.menu(rect, parts.map { part in Choice(part.1, "", part.0 == sync.part) { sync.part = part.0 } }, .topRight)
                }
            }
            if idle { connect } else if !sync.addresses.isEmpty { places } else if sync.phase == "compare" { compare } else if sync.phase == "check" { check } else { waiting }
        }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("devices")
        .onChange(of: m.profile) { _ in sync.cancel() }
    }

    private var stop: some View { Btn(tr("中止", of: "button"), fill: .ghost, size: .s, tag: "peer-stop") { sync.cancel() } }

    private func start() {
        let host = sync.endpoint.trimmingCharacters(in: .whitespacesAndNewlines)
        if host.isEmpty { focus.request() } else { sync.start(host, false) }
    }

    private var connect: some View {
        Ends {
            Entry(sync.endpoint, hint: tr("アドレス", of: "peer"), tag: "peer-address", small: true, focus: focus, kind: .numbersAndPunctuation, action: .go, done: start) { sync.endpoint = $0 }
        } tail: {
            HStack(spacing: s(2)) {
                Btn(tr("接続"), size: .s, tag: "peer-connect", run: start).fixedSize()
                Plain(tr("待機", of: "listen"), tag: "peer-listen") { _ in sync.listen() }
            }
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
                Quiet(sync.told)
                if !sync.address.isEmpty { Txt(sync.address, mono: true).textSelection(.enabled).accessibilityIdentifier("peer-listening") }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            stop
        }
    }

    private var compare: some View {
        Wrap {
            Quiet(tr("照合コード"))
            Txt(sync.code, mono: true).accessibilityIdentifier("peer-code")
            HStack(spacing: s(1)) {
                stop
                Btn(tr("一致"), fill: .primary, size: .s, tag: "peer-approve") { sync.approve() }
            }
        }
    }

    private var check: some View {
        VStack(alignment: .leading, spacing: s(2)) {
            Quiet(tr("変更 {n} 件", ["n": sync.changes.count]))
            ForEach(sync.changes.indices, id: \.self) { index in line(index) }
            HStack(spacing: s(1)) {
                Spacer(minLength: 0)
                stop
                Btn(tr("反映"), fill: .primary, size: .s, tag: "peer-apply", enabled: ready) { sync.apply() }
            }
        }
    }

    private func shown(_ field: String, _ value: String) -> String { value.isEmpty ? tr("（なし）") : field == "status" ? states[value] ?? value : value }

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
                    Chip(tr("この端末"), sync.choices[index] == false, tag: "peer-mine:\(index)") { sync.choices[index] = false }
                    Chip(tr("相手", of: "device"), sync.choices[index] == true, tag: "peer-other:\(index)") { sync.choices[index] = true }
                }
            }
        }
    }
}
