import SwiftUI

extension ResumeDraft {
    var label: String {
        let title = [values["title"],values["name"]].compactMap { $0 }.first { !$0.isEmpty }
        return [edit.source.text("title"),title].compactMap { $0 }.joined(separator:" · ")
    }

    static func location(_ profile:String) throws -> URL {
        let fm = FileManager.default
        var folder = try fm.url(for:.applicationSupportDirectory,in:.userDomainMask,appropriateFor:nil,create:true)
            .appendingPathComponent("Drafts",isDirectory:true)
        try fm.createDirectory(at:folder,withIntermediateDirectories:true)
        var flags = URLResourceValues()
        flags.isExcludedFromBackup = true
        try folder.setResourceValues(flags)
        return folder.appendingPathComponent(profile+".json")
    }

    static func read(_ profile:String) throws -> [ResumeDraft] {
        let file = try location(profile)
        guard FileManager.default.fileExists(atPath:file.path) else { return [] }
        let data = try Data(contentsOf:file)
        let invalid = Failure(message:"下書きを開けません")
        guard let entries = try JSONSerialization.jsonObject(with:data) as? [Record] else { throw invalid }
        return try entries.map { item in
            guard let source = item["source"] as? Record, let values = item["values"] as? [String:String],
                source["values"] is [String:String] else { throw invalid }
            if source.text("kind")=="chat" && (values.keys.contains(where:{$0 != "message"}) || source.text("bot").isEmpty) {throw invalid}
            return ResumeDraft(edit:EditForm(source:source),values:values)
        }
    }

    static func write(_ entries:[ResumeDraft],profile:String) throws {
        let records:[Record] = entries.map { draft in
            let source=draft.edit.source
            if source.text("kind")=="chat" {
                let meta:Record=["kind":"chat","id":source.selfID,"bot":source.text("bot"),"workspace":source.text("workspace"),"title":source.text("title"),"values":["message":""]]
                return ["source":meta,"values":["message":draft.values["message"] ?? ""]]
            }
            return ["source":source,"values":draft.values.filter{$0.key != "token"}]
        }
        let data = try JSONSerialization.data(withJSONObject:records)
        try data.write(to:location(profile),options:[.atomic,.completeFileProtection])
    }
}

@MainActor
extension Mobile {
    func loadDrafts() {
        drafts = []
        guard !locked else { return }
        do {
            drafts = try ResumeDraft.read(profile)
            draftUnavailable = false
        } catch {
            draftUnavailable = true
            message = "下書きを開けませんでした。端末のロックを解除してからもう一度お試しください。"
        }
    }

    func checkpoint() {
        guard prefs.bool(forKey:"resume."+profile),let edit=form,!pendingValues.isEmpty else{return}
        if edit.source.text("kind")=="chat" {
            guard !(pendingValues["message"] ?? "").isEmpty else{return}
        } else if pendingValues==edit.values {return}
        keepDraft(edit,pendingValues,close:false)
    }

    func keepDraft(_ edit:EditForm,_ values:[String:String],close:Bool=true) {
        guard !locked, !busy, form?.id == edit.id, edit.source.text("kind") != "stats" else { return }
        var fields=values
        if edit.source.text("kind")=="chat" {
            guard edit.source.text("routine").isEmpty,let text=values["message"],!text.isEmpty else{return}
            fields=["message":text]
        }
        let next = [ResumeDraft(edit:edit,values:fields)] + drafts.filter { $0.edit.id != edit.id }
        do {
            guard !draftUnavailable else { throw Failure(message:"下書きを開けません") }
            try ResumeDraft.write(next,profile:profile)
            drafts = next
            if close { form = nil }
        } catch { self.error = "下書きを残せませんでした。入力内容はこの画面に残っています。" }
    }

    func removeDraft(_ edit:EditForm,afterSave:Bool = false) {
        guard drafts.contains(where:{ $0.edit.id == edit.id }) else { return }
        let next = drafts.filter { $0.edit.id != edit.id }
        do {
            try ResumeDraft.write(next,profile:profile)
            drafts = next
            if !afterSave { form = nil }
        } catch {
            message = (afterSave ? "保存しましたが、" : "") + "下書きを削除できませんでした。"
        }
    }

    func resumeDraft(_ draft:ResumeDraft) {
        guard !busy, !locked, form == nil, drafts.contains(where:{ $0.edit.id == draft.edit.id }) else { return }
        sidebar = false
        if draft.edit.source.text("kind")=="chat" {
            reopenChatDraft(draft)
            return
        }
        form = draft.edit
        pendingValues = draft.values
    }
}

struct DraftButtons: View {
    @ObservedObject var m:Mobile
    var body: some View {
        if !m.drafts.isEmpty {
            ScrollView(.horizontal,showsIndicators:false) {
                HStack {
                    ForEach(m.drafts,id:\.edit.id) { draft in
                        Button { m.resumeDraft(draft) } label: {
                            Label("再開 · "+draft.label,systemImage:"pencil").lineLimit(1).frame(maxWidth:260)
                        }.buttonStyle(.bordered)
                    }
                }.padding(.horizontal,12)
            }.disabled(m.busy)
        }
    }
}
