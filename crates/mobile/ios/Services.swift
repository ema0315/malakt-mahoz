import SwiftUI
import Security
import LocalAuthentication

struct AIConnection: Codable, Equatable {
    var service = "OpenAI"
    var endpoint = "https://api.openai.com/v1/chat/completions"
    var model = "gpt-4.1-mini"
    var token = ""
    var cwd: String? = nil
    var provider: String? = nil
    var nickname: String? = nil

    var plan: Bool { provider == "chatgpt" || (provider == nil && service == "ChatGPT" && endpoint == planEndpoint) }

    func selection(_ options:[Record]) -> String {
        if let provider { return provider }
        if plan { return "chatgpt" }
        if ["acp","wss","custom"].contains(service) { return service }
        return options.first { $0.text("url") == endpoint && !endpoint.isEmpty }?.selfID ?? "custom"
    }

    static func make(_ row:Record, remote:Bool = false) -> AIConnection {
        let id = row.selfID
        let agent = ["agent","wss","acp"].contains(row.text("kind"))
        let wss = agent && (remote || id == "wss")
        return AIConnection(service:agent ? (wss ? "wss" : "acp") : row.text("name"),
            endpoint:wss ? "wss://" : row.text("url"),model:row.text("model"),cwd:wss ? "/" : nil,provider:id)
    }

    static func choice(_ row:Record,options:[Record],original:AIConnection?,profile:String) throws -> AIConnection {
        if let original, original.selection(options) == row.selfID { return original }
        if let saved = try read("option."+row.selfID+"."+profile), saved.selection(options) == row.selfID {
            return saved
        }
        return make(row)
    }

    func saveChoice(_ profile:String, options:[Record], original:AIConnection?) throws {
        try validate()
        if plan, try AIConnection.read("plan."+profile) == nil {
            throw Failure(message:"ChatGPT アカウントでサインインしてください")
        }
        if let original, original.selection(options) != selection(options) {
            try original.save("option."+original.selection(options)+"."+profile)
        }
        try save(profile)
    }

    static func query(_ profile: String) -> [String:Any] {
        [kSecClass as String:kSecClassGenericPassword,kSecAttrService as String:"app.malakt.mobile.ai",kSecAttrAccount as String:profile]
    }

    static func read(_ profile: String) throws -> AIConnection? {
        var request = query(profile)
        request[kSecReturnData as String] = true
        var result: CFTypeRef?
        let status = SecItemCopyMatching(request as CFDictionary,&result)
        if status == errSecItemNotFound { return nil }
        guard status == errSecSuccess, let data = result as? Data else { throw Failure(message:"キーチェーンを開けません") }
        return try JSONDecoder().decode(Self.self,from:data)
    }

    func validate() throws {
        guard !model.trimmingCharacters(in:.whitespacesAndNewlines).isEmpty else {
            throw Failure(message:"モデルを一覧から選択するか、モデル名を入力してください")
        }
        if plan {
            guard endpoint == planEndpoint, token.isEmpty else {
                throw Failure(message:"ChatGPT はサインインで利用します。サービスを選び直してください")
            }
            return
        }
        if service == "acp" {
            guard endpoint.range(of:"^acp://local/[a-zA-Z0-9_-]{1,48}/[a-f0-9]{64}$",options:.regularExpression) != nil, token.isEmpty else {
                throw Failure(message:"「選択・追加」で端末のエージェントを選択してください")
            }
            return
        }
        let remote = service == "wss"
        if remote && !(cwd ?? "/").hasPrefix("/") { throw Failure(message:"作業フォルダは / から始めてください") }
        guard let url = URLComponents(string:endpoint), url.scheme == (remote ? "wss":"https"),
              url.host?.isEmpty == false, url.user == nil, url.password == nil, url.query == nil, url.fragment == nil else {
            throw Failure(message:remote ? "認証情報を含まない WSS URL を入力してください" : "認証情報を含まない HTTPS URL を入力してください")
        }
    }

    func save(_ profile: String) throws {
        try validate()
        let query = Self.query(profile)
        let values:Record = [kSecValueData as String:try JSONEncoder().encode(self), kSecAttrAccessible as String:kSecAttrAccessibleWhenUnlockedThisDeviceOnly]
        var status = SecItemUpdate(query as CFDictionary,values as CFDictionary)
        if status == errSecItemNotFound {
            status = SecItemAdd(query.merging(values) { _,v in v } as CFDictionary,nil)
        }
        if status != errSecSuccess { throw Failure(message:"キーチェーンに保存できません") }
    }

    static func remove(_ profile: String) throws {
        let status = SecItemDelete(query(profile) as CFDictionary)
        if status != errSecSuccess && status != errSecItemNotFound { throw Failure(message:"接続を削除できません") }
    }

    var values: [String:String] {
        var fields = ["endpoint":endpoint,"model":model,"token":token]
        if let provider { fields["provider"] = provider }
        if plan { fields["provider"] = "chatgpt" }
        if service == "wss" { fields["cwd"] = cwd ?? "/" }
        return fields
    }
}

@MainActor
extension Mobile {
    func closeWindow(_ index:Int) {
        guard windows.count > 1, windows.indices.contains(index), !busy,!locked,form == nil,previewTarget == nil else { return }
        if index == active { openWindow(index == 0 ? 1 : index-1) }
        terminals.removeValue(forKey:windows[index].id)
        windows.remove(at:index)
        if index < active { active -= 1 }
        saveWindows()
    }

    func checkLock() {
        if prefs.bool(forKey:"lock."+profile) {
            malakt_stop_http()
            locked = true
            sidebar = false
            if let edit = form {
                var fields = pendingValues.isEmpty ? edit.values : pendingValues
                if edit.source.text("kind") == "chat" { fields["token"] = "" }
                interrupted = ResumeDraft(edit:edit,values:fields)
            }
            form = nil
            transfer = nil
            preview = nil
            cancel()
            error = ""
        }
    }

    func authenticate(_ action:@escaping () -> Void) {
        guard !authenticating else { return }
        let target = profile
        authenticating = true
        Task {
            defer { authenticating = false }
            do {
                let context = LAContext()
                guard try await context.evaluatePolicy(.deviceOwnerAuthentication, localizedReason:"本人確認を行います"),
                      profile == target, window?.windowScene?.activationState != .background else { return }
                action()
            } catch { self.error = "認証できませんでした。もう一度お試しください。" }
        }
    }

    func unlock() {
        authenticate { [self] in
            restoreAfterAuthentication()
            (window as? WorkScreen)?.resetTimer()
            updateBar()
            refresh()
        }
    }

    func restoreAfterAuthentication() {
        locked = false
        if drafts.isEmpty { loadDrafts() }
        if let paused = interrupted {
            form = paused.edit
            pendingValues = paused.values
            interrupted = nil
        }
    }

    func goFromSettings(_ action:String) {
        guard !locked else {return}
        form = nil
        switch action {
        case "bots","sync","tasks": navigate(action)
        case "new": choosingPane = true
        case "lock": checkLock()
        default: go(Location(tab:"more",page:action))
        }
    }
}

struct ResumeDraft {
    let edit: EditForm
    let values: [String:String]
}

@MainActor
final class WorkScreen: UIWindow {
    weak var model: Mobile?
    private var timer: Timer?

    override func sendEvent(_ event: UIEvent) {
        if event.type == .touches || event.type == .presses { resetTimer() }
        super.sendEvent(event)
    }

    func resetTimer() {
        timer?.invalidate()
        guard let model, !model.locked, model.prefs.bool(forKey:"lock."+model.profile), let minutes = Double(model.home.text("autoLock")), minutes > 0 else { return }
        timer = Timer.scheduledTimer(withTimeInterval:minutes*60,repeats:false) { [weak model] _ in
            Task { @MainActor in model?.checkLock() }
        }
    }
}
