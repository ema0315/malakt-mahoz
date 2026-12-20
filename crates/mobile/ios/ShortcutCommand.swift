import UIKit

struct ShortcutCommand {
    let id = UUID().uuidString.lowercased()
    let name:String
    let input:String
    let profile:String

    static func parse(_ line:String,input:String = "",profile:String) -> ShortcutCommand? {
        guard line.hasPrefix("shortcut ") else { return nil }
        let name = String(line.dropFirst(9)).trimmingCharacters(in:.whitespacesAndNewlines)
        return ShortcutCommand(name:name,input:input,profile:profile)
    }

    func request() throws -> URL {
        guard !name.isEmpty,name.utf8.count <= 256,input.utf8.count <= 4096 else {
            throw Failure(message:"ショートカットの名前と入力の長さを確認してください。入力は 4 KB までです。")
        }
        var url = URLComponents()
        url.scheme = "shortcuts"
        url.host = "x-callback-url"
        url.path = "/run-shortcut"
        var items = [URLQueryItem(name:"name",value:name)]
        if !input.isEmpty {
            items.append(URLQueryItem(name:"input",value:"text"))
            items.append(URLQueryItem(name:"text",value:input))
        }
        for action in ["success","cancel","error"] {
            items.append(URLQueryItem(name:"x-"+action,value:"malakt-mahoz-result://shortcut/"+id+"/"+action))
        }
        url.queryItems = items
        url.percentEncodedQuery = url.percentEncodedQuery?.replacingOccurrences(of:"+",with:"%2B")
        guard let link = url.url else { throw Failure(message:"ショートカットを開けません") }
        return link
    }

    func result(_ url:URL) -> String? {
        guard url.scheme == "malakt-mahoz-result",url.host == "shortcut",
              let parts = URLComponents(url:url,resolvingAgainstBaseURL:false) else { return nil }
        switch parts.path {
        case "/"+id+"/success":
            let value = parts.queryItems?.first{$0.name == "result"}?.value ?? ""
            return value.isEmpty ? "実行しました" : String(value.prefix(80000))
        case "/"+id+"/cancel":return "キャンセルしました"
        case "/"+id+"/error":return "ショートカットでエラーが発生しました"
        default:return nil
        }
    }
}

@MainActor
final class ShortcutSession {
    private var pending:(ShortcutCommand,CheckedContinuation<String,Never>)?

    func run(_ command:ShortcutCommand) async throws -> String {
        guard pending == nil else {throw Failure(message:"ほかのショートカットを実行中です")}
        let link = try command.request()
        return await withCheckedContinuation { continuation in
            pending = (command,continuation)
            UIApplication.shared.open(link,options:[:]) { ok in
                if !ok { self.finish(command.id,"ショートカットを開けませんでした") }
            }
            let id = command.id
            Task { [weak self] in
                try? await Task.sleep(nanoseconds:120_000_000_000)
                self?.finish(id,"ショートカットの結果の待機を終了しました")
            }
        }
    }

    func receive(_ url:URL,profile:String,locked:Bool) {
        guard let (command,_) = pending,let value = command.result(url) else {return}
        finish(command.id,command.profile == profile && !locked ? value : "")
    }

    private func finish(_ id:String,_ result:String) {
        guard let (command,continuation) = pending,command.id == id else {return}
        pending = nil
        continuation.resume(returning:result)
    }
}
