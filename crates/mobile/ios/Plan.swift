import SwiftUI
import SafariServices

let planEndpoint = "https://api.openai.com/v1/responses"

func savePlan(_ result:Record,profile:String) throws {
    guard !result.text("secret").isEmpty else { throw Failure(message:"認証情報を取得できません") }
    try AIConnection(service:"ChatGPT",endpoint:planEndpoint,model:"ChatGPT",token:result.text("secret")).save("plan."+profile)
}

private struct LoginBrowser:UIViewControllerRepresentable {
    let url:URL
    func makeUIViewController(context:Context) -> SFSafariViewController { SFSafariViewController(url:url) }
    func updateUIViewController(_ controller:SFSafariViewController,context:Context) {}
}

struct PlanSettings:View {
    @ObservedObject var m:Mobile
    @State private var signed = false
    @State private var busy = false
    @State private var waiting = false
    @State private var note = ""
    @State private var browser:URL?
    @State private var confirm = false

    private func run(_ command:String) async {
        guard !m.locked, !busy else { return }
        busy = true
        defer { busy = false }
        let target = m.profile
        let key = "plan."+target
        do {
            let saved = try AIConnection.read(key)
            signed = saved != nil
            let reply = try await m.send("native",["action":"account","command":command,"secret":saved?.token ?? ""],target:target)
            if command == "logout" {
                try AIConnection.remove(key)
                signed = false
                note = reply.flag("revoked") ? "サインアウトしました" : "端末から削除しました。ChatGPT 側でも接続を解除してください。"
                return
            }
            if !reply.text("secret").isEmpty {
                try savePlan(reply,profile:target)
                signed = true
                browser = nil
                note = "サインインしました。モデル設定のサービスで ChatGPT を選んでください。"
            }
            guard !m.locked, target == m.profile else { return }
            if command == "begin" {
                guard let url = URL(string:reply.text("url")), url.scheme == "https", url.host == "auth.openai.com" else { throw Failure(message:"認証先を確認できません") }
                note = ""
                browser = url
                waiting = true
            } else { waiting = reply.flag("pending") }
        } catch {
            note = error.localizedDescription
            waiting = false
            browser = nil
        }
    }

    var body:some View {
        Form {
            Text("ChatGPT プランで利用するには、アカウントでサインインし、サービスで ChatGPT を選んで利用可能なモデルを入力してください。認証情報はこの端末のキーチェーンに保存します。")
            if !note.isEmpty { Text(note) }
            if waiting {
                Text("ブラウザで許可したあと、この画面に戻ってください。")
                Button("キャンセル",role:.cancel) { Task { await run("cancel") } }
            } else if signed {
                Label("サインイン中",systemImage:"checkmark.circle")
                Button("サインアウト",role:.destructive) { confirm = true }
            } else { Button("サインイン") { Task { await run("begin") } } }
            if let usage = URL(string:"https://chatgpt.com/settings/usage") { Link("使用量を確認する",destination:usage) }
        }.navigationTitle("ChatGPT アカウント").disabled(busy)
        .confirmationDialog("サインアウトしますか？",isPresented:$confirm) {
            Button("サインアウト",role:.destructive) { Task { await run("logout") } }
        }
        .sheet(isPresented:Binding(get:{browser != nil},set:{if !$0 {browser = nil}})) {
            if let browser { LoginBrowser(url:browser) }
        }
        .task { await run("status") }
        .task(id:waiting) {
            while waiting && !Task.isCancelled {
                try? await Task.sleep(nanoseconds:1_000_000_000)
                if !Task.isCancelled && waiting { await run("poll") }
            }
        }
    }
}
