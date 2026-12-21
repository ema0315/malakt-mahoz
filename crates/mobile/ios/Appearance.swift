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
                .background {
                    ZStack {
                        if let fill = style.color("fill") {
                            shape.fill(fill)
                        } else {
                            shape.fill(Color(uiColor:.secondarySystemGroupedBackground))
                            if me { shape.fill(Color.accentColor.opacity(0.16)) }
                        }
                    }.opacity(Double(style.text("alpha")) ?? 1)
                }
                .overlay(shape.stroke(style.color("border") ?? .clear,lineWidth:1))
                .frame(maxWidth:.infinity,alignment:me ? .trailing : .leading)
            }
        }.frame(maxWidth:.infinity).padding(.vertical,12)
    }
}

struct ChatBackground:View {
    let source:Record
    var body:some View {
        let layers = source.record("look").rows("layers")
        ZStack {
            Color(uiColor:.systemGroupedBackground)
            ForEach(layers.indices,id:\.self) { i in ChatLayer(layer:layers[i]) }
        }.clipped().allowsHitTesting(false).accessibilityHidden(true)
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
        let saved = options.filter { $0.text("id").hasPrefix("saved-") }
        if !saved.isEmpty {
            DisclosureGroup("保存したテーマを管理") {
                ForEach(saved,id:\.selfID) { item in
                    SavedThemeRow(item:item,values:$values)
                }
            }
        }
    }
}

private struct SavedThemeRow: View {
    let item: Record
    @Binding var values: [String:String]

    var body: some View {
        let name = item.text("name")
        let rename = "rename."+item.selfID
        let remove = "remove."+item.selfID
        VStack(alignment:.leading,spacing:6) {
            if values[remove] == nil {
                TextField("テーマの名前",text:Binding(
                    get:{ values[rename] ?? name },
                    set:{ values[rename] = $0 == name ? nil : $0 }
                )).textFieldStyle(.roundedBorder)
                Button("削除する",role:.destructive) { values[remove] = name }
            } else {
                Text("保存時に削除　"+name)
                Button("削除を取り消す") { values[remove] = nil }
            }
        }.padding(.vertical,4).buttonStyle(.borderless)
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
    @State private var background = false
    @State private var checking = false
    @State private var history:[String] = []
    @State private var status = ""
    var body:some View {
        Toggle("バックグラウンドで自動処理",isOn:Binding(get:{background},set:{value in
            background = value
            m.prefs.set(value,forKey:"background."+m.profile)
            if !value { BackgroundWork.cancel() }
            status = BackgroundWork.schedule()
        })).onAppear { background = m.prefs.bool(forKey:"background."+m.profile);history=BackgroundWork.history(m.profile) }
        Text("短時間の更新では定時タスク・繰り返し・期限通知を端末内で処理します。有効な bot の声かけ、ルーティン、外部サービスの確認では通信料や API 料金がかかります。実行時刻は iOS が決めます。画面ロックを設定すると休止します。").font(.caption)
        if background {
            if m.prefs.bool(forKey:"lock."+m.profile) {
                Text("画面ロック設定中は休止しています。")
            } else {
                Button(checking ? "確認中…" : "今すぐ確認") {
                    let target=m.profile
                    checking=true
                    Task {
                        defer {checking=false}
                        let ok=await BackgroundWork.perform(manual:true)
                        guard !m.locked,target==m.profile else {return}
                        history=BackgroundWork.history(target)
                        status=ok ? "定時タスクと実行時刻を迎えた処理を確認しました" : "未完了の処理があります。実行状況と設定を確認してください。"
                        m.refresh()
                    }
                }.disabled(checking)
                Text("今すぐ確認では、有効な処理のうち実行時刻を迎えたものを実行します。").font(.caption)
            }
        }
        ForEach(history,id:\.self) { item in Text(item).font(.caption) }
        if !status.isEmpty { Text(status).font(.footnote) }
        if let date = m.prefs.object(forKey:"backgroundDate."+m.profile) as? Date {
            LabeledContent(m.prefs.bool(forKey:"backgroundOK."+m.profile) ? "前回の実行" : "一部の処理に失敗",value:date.formatted())
        }
        Toggle("起動時に前回の画面に戻る",isOn:$enabled)
            .onAppear { enabled = m.prefs.bool(forKey:"resume."+m.profile) }
            .onChange(of:enabled) { value in
                m.prefs.set(value,forKey:"resume."+m.profile)
                if value { m.saveWindows() }
                else { m.prefs.removeObject(forKey:"lastScreen."+m.profile);m.prefs.removeObject(forKey:"windows."+m.profile) }
            }
        Text("iOS では端末のログイン時に自動でアプリを開けません。アプリを開いたときにウィンドウの名前、順序、検索語、絞り込みと移動履歴を端末内に保存し、復元します。").font(.caption)
    }
}

struct BotBadge: View {
    let item: Record
    let tint: Color
    var moving = false
    var size:CGFloat = 34
    @Environment(\.accessibilityReduceMotion) private var reduced

    private var face:some View {
        ZStack {
            Circle().fill(tint.opacity(0.14))
            if let data = Data(base64Encoded:item.text("badgeImage")), let picture = UIImage(data:data) {
                Image(uiImage:picture).resizable().scaledToFill()
            } else if item.text("badge").isEmpty {
                Image(systemName:"bubble.left.and.bubble.right.fill").font(.system(size:size*0.5)).foregroundStyle(tint)
            } else {
                Text(item.text("badge")).font(.system(size:size*0.55))
            }
        }.frame(width:size,height:size).clipShape(Circle()).accessibilityHidden(true)
    }

    var body: some View {
        let motion = item.text("motion")
        if moving && !reduced && !motion.isEmpty && motion != "still" {
            let icon = face
            TimelineView(.animation(minimumInterval:1.0/24)) { clock in
                let time = clock.date.timeIntervalSinceReferenceDate.truncatingRemainder(dividingBy:2.4)
                let angle = time * Double.pi / 1.2
                let wave = sin(angle)
                let y = motion == "bounce" ? -5 * abs(wave) : (motion == "float" ? 3 * wave : 0)
                let rotation = motion == "spin" ? angle : (motion == "sway" ? wave * 0.25 : 0)
                icon.rotationEffect(.radians(rotation)).scaleEffect(motion == "pulse" ? 1 + abs(wave) * 0.16 : 1).offset(y:y)
            }
        } else { face }
    }
}

private struct ChatLayer:View {
    let layer:Record
    @Environment(\.accessibilityReduceMotion) private var reduced
    private var kind:String { layer.text("kind") }
    private func number(_ key:String)->Double { Double(layer.text(key)) ?? 0 }
    private var palette:[Color] {
        layer.strings("colors").compactMap { UIColor(hex:$0).map {Color(uiColor:$0)} }
    }

    @ViewBuilder private var picture:some View {
        if let bytes=Data(base64Encoded:layer.text("bitmap")),
           let src=CGImageSourceCreateWithData(bytes as CFData,nil),
           let thumb=CGImageSourceCreateThumbnailAtIndex(src,0,[kCGImageSourceCreateThumbnailFromImageAlways:true,kCGImageSourceThumbnailMaxPixelSize:1600,kCGImageSourceCreateThumbnailWithTransform:true] as CFDictionary) {
            let image=Image(uiImage:UIImage(cgImage:thumb))
            GeometryReader { box in
                Group {
                    switch layer.text("fit") {
                    case "none": image
                    case "contain": image.resizable().scaledToFit()
                    case "fill": image.resizable()
                    default: image.resizable().scaledToFill()
                    }
                }.frame(width:box.size.width,height:box.size.height).clipped()
                    .overlay(Color.black.opacity(number("veil")))
            }
        }
    }

    private func symbol(_ x:Double,_ y:Double,_ r:Double,_ a:Double)->Path {
        let shape=layer.text("shape")
        guard shape == "star" || shape == "rays" else {
            return Path(ellipseIn:CGRect(x:x-r,y:y-r,width:2*r,height:2*r))
        }
        let count=shape == "star" ? 10 : 16
        var path=Path()
        for j in 0..<count {
            let length=j%2 == 0 ? r : r * (count == 10 ? 0.43 : 0.23)
            let angle=a+Double(j)*2*Double.pi/Double(count)-Double.pi/2
            let p=CGPoint(x:x+cos(angle)*length,y:y+sin(angle)*length)
            if j==0 {path.move(to:p)} else {path.addLine(to:p)}
        }
        path.closeSubpath()
        return path
    }

    private func particles(time:Double,colors:[Color])->some View {
        Canvas { context,size in
            let seed=Int(number("seed"))
            for i in 0..<Int(number("count")) {
                let phase=(time*number("speed")+Double(i)*0.618).truncatingRemainder(dividingBy:1)
                var x=Double((i*31+4+seed)%97)/97
                var y=Double((i*53+7+seed)%97)/97
                let a=phase*2*Double.pi
                if kind=="fall" { y=phase }
                if kind=="float" { y=1-phase }
                if kind=="spin" { x+=cos(a)*0.06;y+=sin(a)*0.04 }
                let scale=kind=="sparkle" ? 0.35+0.65*abs(sin(a*2)) : 1
                let base=number("min")+(number("max")-number("min"))*Double(i%7)/6
                let path=symbol(x*size.width,y*size.height,base*scale/2,kind=="spin" ? a : 0)
                context.fill(path,with:.color(colors.isEmpty ? .white : colors[i%colors.count]))
            }
        }
    }

    var body:some View {
        let colors=palette
        let a=number("angle")*Double.pi/180
        Group {
            switch kind {
            case "image": picture
            case "lines":
                Canvas { context,size in
                    let gap=max(4,number("gap"))
                    for j in 0..<min(1024,Int(size.height/gap)+1) {
                        let rect=CGRect(x:0,y:Double(j)*gap,width:size.width,height:number("width"))
                        context.fill(Path(rect),with:.color(colors.isEmpty ? .white : colors[j%colors.count]))
                    }
                }
            case "fade","tint":
                if colors.count<2 { colors.first ?? .clear }
                else {
                    LinearGradient(colors:colors,startPoint:UnitPoint(x:0.5-cos(a)/2,y:0.5-sin(a)/2),endPoint:UnitPoint(x:0.5+cos(a)/2,y:0.5+sin(a)/2))
                }
            default:
                TimelineView(.animation(minimumInterval:1.0/20,paused:reduced)) { clock in
                    particles(time:reduced ? 0 : clock.date.timeIntervalSinceReferenceDate/8,colors:colors)
                }
            }
        }.opacity(number("alpha")).allowsHitTesting(false).accessibilityHidden(true)
    }
}

struct BotImagePicker: View {
    @ObservedObject var m: Mobile
    let id: String
    @Binding var icon: String
    @State private var selection: PhotosPickerItem?
    private var preview: UIImage? {
        let data = icon.hasPrefix("data:image/png;base64,") ? String(icon.dropFirst("data:image/png;base64,".count)) : m.home.rows("bots").first(where:{$0.selfID == id})?.text("badgeImage") ?? ""
        return Data(base64Encoded:data).flatMap { UIImage(data:$0) }
    }

    var body: some View {
        HStack {
            if icon.hasPrefix("custom-") || icon.hasPrefix("data:image/png;base64,") {
                if let picture = preview { Image(uiImage:picture).resizable().scaledToFill().frame(width:44,height:44).clipShape(Circle()) }
                Button("画像を解除") { selection = nil; icon = "" }
            }
            PhotosPicker("アイコン画像を選択",selection:$selection,matching:.images)
        }.buttonStyle(.borderless).task(id:selection) {
            guard let selection else { return }
            let profile = m.profile
            do {
                guard let data = try await selection.loadTransferable(type:Data.self), data.count <= 20*1024*1024,
                      let source = CGImageSourceCreateWithData(data as CFData,nil),
                      let thumb = CGImageSourceCreateThumbnailAtIndex(source,0,[kCGImageSourceCreateThumbnailFromImageAlways:true,kCGImageSourceCreateThumbnailWithTransform:true,kCGImageSourceThumbnailMaxPixelSize:160] as CFDictionary),
                      let png = UIImage(cgImage:thumb).pngData(), png.count <= 256*1024 else { throw Failure(message:"画像を開けません。20 MB 以内の写真を選択してください") }
                guard !Task.isCancelled, !m.locked, profile == m.profile else { return }
                icon = "data:image/png;base64," + png.base64EncodedString()
            } catch { if !Task.isCancelled { m.error = error.localizedDescription } }
        }
    }
}
