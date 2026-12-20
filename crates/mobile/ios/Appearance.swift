import SwiftUI
import PhotosUI
import ImageIO

extension UIColor {
    convenience init?(hex: String) {
        guard hex.first == "#",hex.count == 7,let n = Int(hex.dropFirst(),radix:16) else { return nil }
        self.init(red:CGFloat(n >> 16)/255,green:CGFloat((n >> 8)&255)/255,blue:CGFloat(n&255)/255,alpha:1)
    }
}

extension Dictionary where Key == String, Value == Any {
    func color(_ key: String) -> Color? { UIColor(hex:text(key)).map { Color(uiColor:$0) } }
    func record(_ key: String) -> Record { self[key] as? Record ?? [:] }
}

struct Wallpaper: View {
    let look: Record
    var custom:UIImage? = nil
    @Environment(\.colorScheme) var scheme
    var body: some View {
        let mode = scheme == .dark ? "dark" : "light"
        let name = look.text("scene")
        GeometryReader { geo in
            ZStack {
                look.color(mode) ?? Color(uiColor:.systemGroupedBackground)
                if let image = custom ?? (name.isEmpty ? nil : UIImage(named:name+"-"+mode+".jpg")) {
                    Image(uiImage:image).resizable().scaledToFill()
                        .frame(width:geo.size.width,height:geo.size.height).clipped()
                        .blur(radius:CGFloat(Double(look.text("blur")) ?? 0)*0.33,opaque:true)
                        .opacity((Double(look.text("clear")) ?? 40)/100)
                }
            }
        }.ignoresSafeArea()
    }
}

struct ConversationStyle: View {
    let source: Record
    @Environment(\.colorScheme) var scheme
    var body: some View {
        let look = source.record("look")
        let history = source.rows("history")
        let colors = look.strings("colors").compactMap { UIColor(hex:$0).map { Color(uiColor:$0) } }
        VStack(spacing:12) {
            ForEach(history.indices,id:\.self) { i in
                let item = history[i]
                let me = item.text("k") == "user"
                let style = look.record((me ? "me" : "bot") + (scheme == .dark ? "Dark" : "Light"))
                let shape = RoundedRectangle(cornerRadius:16,style:.continuous)
                VStack(alignment:.leading,spacing:6) {
                    Text(me ? "自分" : source.text("title")).font(.caption.bold())
                    Text(item.text("t")).textSelection(.enabled)
                }
                .padding(12)
                .foregroundStyle(style.color("text") ?? Color.primary)
                .background((style.color("fill") ?? (me ? Color.accentColor.opacity(0.16) : Color(uiColor:.secondarySystemGroupedBackground))).opacity(Double(style.text("alpha")) ?? 1),in:shape)
                .overlay(shape.stroke(style.color("border") ?? .clear,lineWidth:1))
                .frame(maxWidth:.infinity,alignment:me ? .trailing : .leading)
            }
        }.padding(12).background {
            if let first = colors.first {
                if colors.count == 1 { first } else {
                    LinearGradient(colors:colors,startPoint:.topLeading,endPoint:.bottomTrailing)
                }
            }
        }.clipShape(RoundedRectangle(cornerRadius:18))
    }
}

struct ThemeStrip: View {
    let options: [Record]
    @Binding var values: [String:String]
    @Environment(\.colorScheme) var scheme
    var body: some View {
        ScrollView(.horizontal,showsIndicators:false) {
            HStack(spacing:10) {
                ForEach(options.indices,id:\.self) { i in
                    let option = options[i]
                    let name = option.text("name")
                    let look = option.record("palette")
                    let selected = option.text("id") == values["preset"]
                    let mode = option.record("values").text("theme")
                    let dark = mode == "dark" || (mode.isEmpty && scheme == .dark)
                    Button {
                        for (id,value) in option.record("values") { if let value = value as? String { values[id] = value } }
                        values["preset"] = option.text("id")
                    } label: {
                        VStack(alignment:.leading,spacing:7) {
                            ZStack(alignment:.bottomLeading) {
                                Wallpaper(look:look).environment(\.colorScheme,dark ? .dark : .light)
                                HStack {
                                    Text("Aa").font(.title3.bold()).foregroundStyle(dark ? Color.white : Color.black)
                                    Spacer()
                                    Image(systemName:selected ? "checkmark.circle.fill":"circle.fill").foregroundColor(look.color("accent") ?? .orange)
                                }.padding(10)
                            }.frame(width:128,height:76).clipShape(RoundedRectangle(cornerRadius:13))
                            Text(name).font(.caption.weight(selected ? .bold:.regular)).lineLimit(1)
                        }.padding(6).overlay(RoundedRectangle(cornerRadius:17).stroke(selected ? Color.accentColor : Color.secondary.opacity(0.24),lineWidth:selected ? 2 : 1))
                    }.accessibilityLabel(name).buttonStyle(.plain)
                }
            }.padding(2)
        }
    }
}

extension Mobile {
    var wallpaperURL:URL {
        FileManager.default.urls(for:.applicationSupportDirectory,in:.userDomainMask)[0].appendingPathComponent("wallpaper-"+profile+".jpg")
    }
}

struct PhotoSetting:View {
    @ObservedObject var m:Mobile
    @State private var item:PhotosPickerItem?
    @State private var note = ""
    var body:some View {
        Section("端末の画像") {
            if let image = m.wallpaper {
                Image(uiImage:image).resizable().scaledToFit().frame(maxHeight:120)
                Button("画像を解除してテーマの背景に戻す") {
                    do {
                        try FileManager.default.removeItem(at:m.wallpaperURL)
                        m.wallpaper = nil
                        item = nil
                    } catch { note = error.localizedDescription }
                }
            }
            PhotosPicker("写真から選んで適用",selection:$item,matching:.images)
            Text("このプロファイルにすぐに適用します。画像を解除するまで同梱の背景より優先します。").font(.caption)
            if !note.isEmpty { Text(note) }
        }.task(id:item) {
            guard let item else { return }
            let profile = m.profile
            do {
                guard let data = try await item.loadTransferable(type:Data.self),
                      let source = CGImageSourceCreateWithData(data as CFData,nil),
                      let image = CGImageSourceCreateThumbnailAtIndex(source,0,[kCGImageSourceCreateThumbnailFromImageAlways:true,kCGImageSourceCreateThumbnailWithTransform:true,kCGImageSourceThumbnailMaxPixelSize:2048] as CFDictionary),
                      let bytes = UIImage(cgImage:image).jpegData(compressionQuality:0.9)
                    else { throw Failure(message:"画像を開けません") }
                guard profile==m.profile, !Task.isCancelled, !m.locked else { return }
                let url = m.wallpaperURL
                try FileManager.default.createDirectory(at:url.deletingLastPathComponent(),withIntermediateDirectories:true)
                try bytes.write(to:url,options:[.atomic,.completeFileProtection])
                m.wallpaper = UIImage(cgImage:image)
                note = ""
            } catch {note = error.localizedDescription}
        }
    }
}

struct StartupSettings:View {
    @ObservedObject var m:Mobile
    @State private var enabled = false
    var body:some View {
        Toggle("起動時に前回の画面に戻る",isOn:$enabled)
            .onAppear { enabled = m.prefs.bool(forKey:"resume."+m.profile) }
            .onChange(of:enabled) { value in
                m.prefs.set(value,forKey:"resume."+m.profile)
                if value { m.prefs.set(try? JSONEncoder().encode(m.location),forKey:"lastScreen."+m.profile) }
                else { m.prefs.removeObject(forKey:"lastScreen."+m.profile) }
            }
        Text("iOS では端末のログイン時に自動でアプリを開けません。アプリを開いたときに前の画面を復元します。").font(.caption)
    }
}
