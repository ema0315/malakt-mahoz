import SwiftUI

struct ModelChoices {
    let rows:[Record]

    func groups(matching query:String,services:Bool = false) -> [(name:String,items:[Record])] {
        let text = query.trimmingCharacters(in:.whitespacesAndNewlines)
        var names:[String] = []
        var buckets:[String:[Record]] = [:]
        for row in rows {
            let name = services && row.text("group") == "サブスクリプション" ? "サブスク" : row.text("group")
            let terms = [row.selfID,row.text("name")] + (services ? [row.text("group"),name] : [])
            guard text.isEmpty || terms.contains(where:{$0.localizedCaseInsensitiveContains(text)}) else { continue }
            if buckets[name] == nil { names.append(name) }
            buckets[name,default:[]].append(row)
        }
        return names.map { ($0,buckets[$0] ?? []) }
    }
}

struct ChoiceList:View {
    let rows:[Record]
    @Binding var selected:String
    var services = false
    var allowCustom = false
    @Environment(\.dismiss) private var dismiss
    @State private var query = ""
    @State private var custom = false
    @State private var typed = ""

    var body:some View {
        NavigationStack {
            List {
                let groups = ModelChoices(rows:rows).groups(matching:query,services:services)
                if groups.isEmpty { Text("一致する候補がありません").foregroundStyle(.secondary) }
                ForEach(groups.indices,id:\.self) { index in
                    Section(groups[index].name) {
                        ForEach(groups[index].items,id:\.selfID) { row in
                            Button {
                                selected = row.selfID
                                dismiss()
                            } label: {
                                HStack {
                                    VStack(alignment:.leading,spacing:4) {
                                        Text(verbatim:row.text("name")).foregroundStyle(.primary)
                                        if !services && row.selfID != row.text("name") {
                                            Text(verbatim:row.selfID).font(.caption).foregroundStyle(.secondary)
                                        }
                                    }
                                    Spacer()
                                    if row.selfID == selected { Image(systemName:"checkmark") }
                                }.padding(.leading,services ? 16 : 0).contentShape(Rectangle())
                            }
                        }
                    }.textCase(nil)
                }
                if allowCustom {
                    Button("モデル名を入力") {
                        typed = query.isEmpty ? selected : query
                        custom = true
                    }
                }
            }
            .navigationTitle(services ? "サービスを選択" : "モデルを選択").navigationBarTitleDisplayMode(.inline)
            .searchable(text:$query,placement:.navigationBarDrawer(displayMode:.always),prompt:services ? "サービスを検索" : "モデルを検索")
            .toolbar { ToolbarItem(placement:.cancellationAction) { Button("閉じる") { dismiss() } } }
            .alert("モデル名を入力",isPresented:$custom) {
                TextField("モデル名",text:$typed).autocorrectionDisabled().textInputAutocapitalization(.never)
                Button("選択") {
                    selected = typed.trimmingCharacters(in:.whitespacesAndNewlines)
                    dismiss()
                }.disabled(typed.trimmingCharacters(in:.whitespacesAndNewlines).isEmpty)
                Button("キャンセル",role:.cancel) {}
            }
        }
    }
}

struct ProviderModels:View {
    @ObservedObject var m:Mobile
    @Binding var connection:AIConnection
    let row:Record
    let signed:Bool
    let automatic:Bool
    @State private var picked = false
    @State private var items:[Record] = []
    @State private var showing = false
    @State private var checking = false
    @State private var error = ""
    @State private var refreshed = false
    private var rows:[Record] {
        var choices = items.isEmpty ? row.rows("models") : items
        let model = connection.model
        if !model.isEmpty && !choices.contains(where:{$0.selfID == model}) {
            choices.append(["id":model,"name":model,"group":"現在のモデル"])
        }
        return choices
    }
    private var canFetch:Bool {
        if connection.plan { return signed }
        if row.text("kind") == "local" || row.text("kind") == "custom" { return !connection.endpoint.isEmpty }
        return row.selfID.hasPrefix("opencode") || !connection.token.isEmpty
    }

    @MainActor private func fetch() async {
        guard canFetch, !checking else { return }
        let before = connection
        let target = m.profile
        let id = row.selfID
        checking = true
        defer { checking = false }
        do {
            var input = before.values
            input["provider"] = id
            let reply = try await m.send("native",["action":"models","values":input],target:target)
            guard !Task.isCancelled, !m.locked, m.profile == target, before.endpoint == connection.endpoint,
                  connection.token == before.token, connection.plan == before.plan else { return }
            items = reply.rows("models")
            m.modelCache[target+"."+id+"."+before.endpoint] = items
            if automatic && !picked && before.model == row.text("model") && connection.model == before.model,
               let first = items.first, !items.contains(where:{$0.selfID == before.model}) {
                connection.model = first.selfID
            }
            refreshed = true
            error = ""
        } catch {
            if !Task.isCancelled && target == m.profile && before == connection {
                self.error = "一覧を取得できませんでした。候補から選ぶか、もう一度取得してください。"
            }
        }
    }

    private func clear() {
        items = []
        error = ""
        refreshed = false
    }

    var body:some View {
        Button { showing = true } label: {
            HStack {
                Text("モデル").foregroundStyle(.primary)
                Spacer()
                let title = rows.first(where:{$0.selfID == connection.model})?.text("name") ?? connection.model
                Text(verbatim:title.isEmpty ? "モデルを選択" : title).lineLimit(2)
                Image(systemName:"chevron.up.chevron.down").font(.caption)
            }
        }.sheet(isPresented:$showing) {
            ChoiceList(rows:rows,selected:Binding(get:{connection.model},set:{picked = true;connection.model = $0}),allowCustom:row.text("kind") == "custom")
        }
        #if NAVIGATION_TEST
        .onChange(of:m.showChoices) { value in showing = value == "models" }
        #endif
            .task(id:identity) {
                items = []
                error = ""
                refreshed = false
                if connection.plan && signed { await fetch() }
            }
            .onChange(of:connection.endpoint) { _ in clear() }
            .onChange(of:connection.token) { _ in clear() }
        if canFetch {
            HStack {
                if checking { ProgressView().controlSize(.small) }
                Button(checking ? "取得中…" : error.isEmpty ? (refreshed ? "モデル一覧を更新" : "モデル一覧を取得") : "もう一度取得") {
                    Task { await fetch() }
                }.disabled(checking)
            }.font(.footnote)
        }
        if refreshed && connection.plan && !items.contains(where:{$0.selfID == connection.model}) {
            Text("現在のモデルは取得した一覧にありません。モデルを選び直してください。").font(.footnote).foregroundStyle(.orange)
        }
        if rows.isEmpty && !canFetch { Text("接続先を設定してモデル一覧を取得してください。").font(.footnote) }
        if !error.isEmpty { Text(error).font(.footnote).foregroundStyle(.secondary) }
        if connection.plan && !signed {
            Text("サインインすると、プランで利用できるモデルを取得します。").font(.footnote).foregroundStyle(.secondary)
        }
    }
    private var identity:String { row.selfID + (signed ? ".in" : ".out") }
}
