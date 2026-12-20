import SwiftUI

private let bindings = [
    ("新しいウィンドウ","n"),("設定",","),("戻る","["),("進む","]"),
    ("タスク","1"),("bot","2"),("同期","3"),("その他","4"),("ターミナル","t"),
    ("ペインを追加","d"),("次のペイン","j"),("ペインを閉じる","w")
]

extension Mobile {
    func keyText(_ name:String) -> String {
        shortcuts[name] ?? bindings.first(where:{$0.0==name})?.1 ?? ""
    }
    func key(_ name:String) -> KeyEquivalent { KeyEquivalent(keyText(name).first ?? " ") }
}

struct BindingSettings:View {
    @ObservedObject var m:Mobile
    let panes:Bool
    var body:some View {
        Form {
            Section("外付けキーボードの ⌘ と組み合わせるキー") {
                ForEach(bindings.indices.filter { ($0 >= 9) == panes },id:\.self) { i in
                    let name = bindings[i].0
                    Picker(name,selection:Binding(get:{m.keyText(name)},set:{m.shortcuts[name]=$0})) {
                        ForEach(Array("abcdefghijklmnopqrstuvwxyz0123456789,./[];-="),id:\.self) { char in
                            let key = String(char)
                            if !bindings.contains(where:{$0.0 != name && m.keyText($0.0) == key}) {
                                Text("⌘ "+key.uppercased()).tag(key)
                            }
                        }
                    }
                }
                Button("すべて標準に戻す") { m.shortcuts = [:] }
            }
        }
    }
}

private struct Pane:Identifiable {
    let id = UUID()
    var history = [String]()
    var input = ""
    var output = "help でコマンドを表示します。"
}

struct ConsoleScreen:View {
    @ObservedObject var m:Mobile
    @State private var panes = [Pane()]
    @State private var index = 0
    @State private var busy = false
    @State private var split = false
    private var fixed:Font {
        let name = m.home.record("appearance").text("font.mono")
        if UIFont(name:name,size:14) != nil { return .custom(name,size:14) }
        return .system(.footnote,design:.monospaced)
    }

    private func run(_ command:String) {
        let line = command.trimmingCharacters(in:.whitespacesAndNewlines)
        guard !busy,!m.locked,!line.isEmpty else {return}
        panes[index].input = ""
        if line == "clear" { panes[index].output = ""; return }
        let profile = m.profile
        busy = true
        let i = index
        panes[i].history = Array((panes[i].history.filter{$0 != line}+[line]).suffix(24))
        Task {
            defer { busy = false }
            let result:String
            do {
                let reply = try await m.send("native",["action":"console","line":line],target:profile)
                guard !m.locked, profile == m.profile else {return}
                result = reply.text("output")
                if reply.flag("changed") { m.refresh() }
                if !reply.text("created").isEmpty && m.home.flag("arrange") {
                    await m.organize(reply.text("created"),comment:false,target:profile)
                }
            } catch { result = error.localizedDescription }
            panes[i].output = String((panes[i].output+"\n$ "+line+"\n"+result).suffix(80000))
        }
    }

    @ViewBuilder private func output(_ i:Int) -> some View {
        ScrollViewReader { proxy in
            ScrollView {
                Text(panes[i].output).font(fixed).frame(maxWidth:.infinity,alignment:.leading).textSelection(.enabled)
                Color.clear.frame(height:1).id("end")
            }.onChange(of:panes[i].output){ _ in proxy.scrollTo("end",anchor:.bottom) }
        }.padding(10).background(.thinMaterial,in:RoundedRectangle(cornerRadius:14))
    }

    var body:some View {
        VStack(spacing:10) {
            Text("端末内のプロファイルを操作します。OS のシェルや外部プログラムは実行できません。").font(.caption)
            if split && panes.count > 1 { output((index+1)%panes.count) }
            output(index)
            HStack {
                Button("＋") { panes.append(Pane());index=panes.count-1 }.keyboardShortcut(m.key("ペインを追加")).disabled(panes.count>=6)
                Button("ペイン \(index+1) / \(panes.count)") { index=(index+1)%panes.count }.keyboardShortcut(m.key("次のペイン"))
                Button(split ? "単一" : "分割") { split.toggle() }.disabled(panes.count<2)
                Button("閉じる") { panes.remove(at:index);index=0 }.keyboardShortcut(m.key("ペインを閉じる")).disabled(panes.count<2)
            }.buttonStyle(.bordered)
            HStack {
                let jobs = m.home.record("jobs")
                Menu("コマンド") {
                    ForEach(["help","tasks","spaces","people","files","usage","tools","clear"],id:\.self) { line in
                        Button(line) { run(line) }
                    }
                    ForEach(["shell","usage"],id:\.self) { key in
                        if !jobs.text(key).isEmpty {
                            Button(key == "shell" ? "AI のコマンドを入力" : "使用量のコマンドを入力") { panes[index].input = jobs.text(key) }
                        }
                    }
                    Section("履歴") {
                        ForEach(panes[index].history.reversed().map{$0},id:\.self) { line in Button(line) { panes[index].input = line } }
                    }
                }
                TextField("コマンド",text:Binding(get:{panes[index].input},set:{panes[index].input=$0}))
                    .font(fixed).autocorrectionDisabled().textInputAutocapitalization(.never)
                    .textFieldStyle(.roundedBorder).onSubmit { run(panes[index].input) }
                Button("実行") { run(panes[index].input) }.buttonStyle(.borderedProminent)
            }
        }.padding(12).disabled(busy)
    }
}
