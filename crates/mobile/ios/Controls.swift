import SwiftUI

private struct FloatingGlass:ViewModifier {
    let radius:CGFloat
    let interactive:Bool
    @Environment(\.accessibilityReduceTransparency) var opaque
    @ViewBuilder func body(content:Content) -> some View {
        let shape = RoundedRectangle(cornerRadius:radius,style:.continuous)
        if opaque {
            content.background(Color(uiColor:.secondarySystemBackground),in:shape)
        } else if #available(iOS 26.0,*) {
            content.glassEffect(interactive ? .regular.interactive() : .regular,in:shape)
        } else {
            content.background(.regularMaterial,in:shape)
        }
    }
}

extension View {
    func floatingGlass(radius:CGFloat = 28,interactive:Bool = false) -> some View {
        modifier(FloatingGlass(radius:radius,interactive:interactive))
    }
}

struct ColorSetting:View {
    let title:String
    let key:String
    let scene:String
    @Binding var value:String

    private var selected:Color {
        if let color = UIColor(hex:value) ?? UIColor(hex:scene) { return Color(uiColor:color) }
        if key == "Accent" { return Color(uiColor:.systemBlue) }
        let style = UITraitCollection(userInterfaceStyle:key == "Dark" ? .dark : .light)
        return Color(uiColor:UIColor.systemGroupedBackground.resolvedColor(with:style))
    }

    static func hex(_ color:Color) -> String? {
        var r:CGFloat = 0, g:CGFloat = 0, b:CGFloat = 0, a:CGFloat = 1
        guard UIColor(color).getRed(&r,green:&g,blue:&b,alpha:&a) else { return nil }
        func byte(_ channel:CGFloat) -> Int { Int((min(1,max(0,channel))*255).rounded()) }
        return String(format:"#%02x%02x%02x",byte(r),byte(g),byte(b))
    }

    var body:some View {
        HStack(spacing:16) {
            ColorPicker(title,selection:Binding(get:{selected},set:{ if let hex = Self.hex($0) { value = hex } }),supportsOpacity:false)
            Button("標準") { value = "" }.buttonStyle(.borderless).disabled(value.isEmpty)
                .accessibilityLabel(title+"を標準に戻す")
        }
    }
}

struct FontSelection:View {
    @ObservedObject var m:Mobile
    let label:String
    let mono:Bool
    @Binding var selected:String
    @State private var open = false
    @State private var query = ""
    @State private var fonts:[String] = []

    var body:some View {
        Button { query = "";open = true } label: {
            LabeledContent(label,value:selected.isEmpty ? "標準" : selected)
        }
        .sheet(isPresented:$open) {
            NavigationStack {
                List {
                    Button("標準") { selected = "";open = false }
                    ForEach(fonts.filter { query.isEmpty || $0.localizedCaseInsensitiveContains(query) },id:\.self) { key in
                        Button { selected = key;open = false } label: {
                            HStack {
                                VStack(alignment:.leading,spacing:4) {
                                    Text(key).font(.caption).foregroundStyle(.secondary)
                                    Text("あいうえお  AaBb  012345").font(.custom(key,size:18)).foregroundStyle(.primary)
                                }
                                Spacer()
                                if selected == key { Image(systemName:"checkmark") }
                            }
                        }
                    }
                }.navigationTitle(label).navigationBarTitleDisplayMode(.inline)
                .searchable(text:$query,placement:.navigationBarDrawer(displayMode:.always),prompt:"フォントを検索")
                .toolbar { Button("閉じる") { open = false } }
                .task {
                    fonts = UIFont.familyNames.flatMap { UIFont.fontNames(forFamilyName:$0) }.filter { name in
                        guard let font = UIFont(name:name,size:18) else { return false }
                        return !mono || font.fontDescriptor.symbolicTraits.contains(.traitMonoSpace)
                    }.sorted()
                    #if NAVIGATION_TEST
                    if !fonts.isEmpty { m.fontListReady = mono ? "MonoFont" : "Font" }
                    #endif
                }
            }
        }
        #if NAVIGATION_TEST
        .onChange(of:m.showChoices) { choice in open = choice == (mono ? "MonoFont" : "Font") }
        #endif
    }
}

struct NumberSetting:View {
    let title:String
    @Binding var text:String
    let limits:ClosedRange<Int>
    var unit = ""
    var body:some View {
        HStack {
            Text(title)
            Spacer()
            TextField("標準",text:Binding(get:{text},set:{ value in
                if value.allSatisfy({$0.isASCII && $0.isNumber}) && value.count <= String(limits.upperBound).count { text = value }
            })).multilineTextAlignment(.trailing).keyboardType(.numberPad).frame(width:62)
            Text(unit)
            Stepper(title,value:Binding(get:{min(limits.upperBound,max(limits.lowerBound,Int(text) ?? limits.lowerBound))},set:{text=String($0)}),in:limits).labelsHidden()
        }
        if !text.isEmpty && !limits.contains(Int(text) ?? -1) {
            Text("\(limits.lowerBound)〜\(limits.upperBound)の範囲で入力してください").font(.footnote).foregroundStyle(.red)
        }
    }
}

struct OptionalModel:View {
    let title:String
    let rows:[Record]
    @Binding var selected:String
    @State private var open = false
    var body:some View {
        Button { open = true } label: {
            LabeledContent(title,value:selected.isEmpty ? "標準" : selected)
        }.sheet(isPresented:$open) {
            ChoiceList(rows:[["id":"","name":"選択中のモデルを使う","group":"標準"]]+rows,selected:$selected)
        }
    }
}

struct IconSetting:View {
    @Binding var value:String
    var body:some View {
        let icons = ["","⭐","🎨","✨","🌿","📌","📋","🕊️","🌙","🪐","🌸","🍀","💡","📚","💻","🚀","🎯","🐈","🤖","☕️"]
        Picker("アイコン",selection:$value) {
            ForEach(icons.contains(value) ? icons : [value]+icons,id:\.self) { key in
                Text(key.isEmpty ? "標準" : key).tag(key)
            }
        }
    }
}

struct DailyTimeSetting:View {
    let title:String
    @Binding var value:String

    private var time:Date {
        let parts = value.split(separator:":").compactMap { Int($0) }
        guard parts.count == 2 else { return Date() }
        return Calendar.current.date(bySettingHour:parts[0],minute:parts[1],second:0,of:Date()) ?? Date()
    }

    var body:some View {
        Toggle(title,isOn:Binding(get:{ !value.isEmpty },set:{ value = $0 ? "09:00" : "" }))
        if !value.isEmpty {
            DatePicker("時刻",selection:Binding(get:{time},set:{
                let parts = Calendar.current.dateComponents([.hour,.minute],from:$0)
                value = String(format:"%02d:%02d",parts.hour ?? 9,parts.minute ?? 0)
            }),displayedComponents:.hourAndMinute)
        }
    }
}

struct ChatStyleSetting:View {
    let title:String
    let bubbles:Bool
    let styles:[Record]
    @Binding var value:String

    private static let pattern = try? NSRegularExpression(pattern:"(?<=[:,=])#(?:[a-fA-F0-9]{6}|[a-fA-F0-9]{3})(?![a-fA-F0-9])")
    private var colors:[NSRange] {
        Self.pattern?.matches(in:value,range:NSRange(value.startIndex...,in:value)).map{$0.range} ?? []
    }

    private func color(_ index:Int) -> Binding<Color> {
        Binding(get:{
            let matches = colors
            guard matches.indices.contains(index), let range = Range(matches[index],in:value) else { return .clear }
            let token = String(value[range])
            let full = token.count == 4 ? "#"+token.dropFirst().map{String(repeating:String($0),count:2)}.joined() : token
            return Color(uiColor:UIColor(hex:full) ?? .clear)
        },set:{ selected in
            let matches = colors
            guard matches.indices.contains(index), let range = Range(matches[index],in:value),
                  let hex = ColorSetting.hex(selected) else { return }
            value.replaceSubrange(range,with:hex)
        })
    }

    var body:some View {
        let labels = ["bot の背景","bot の文字","自分の背景","自分の文字"]
        let simple = bubbles && colors.count == 4 && value.hasPrefix("bot:") && value.contains(" me:")
        Menu {
            ForEach(styles,id:\.selfID) { style in
                Button(style.text("name")) { value = style.selfID }
            }
        } label: {
            LabeledContent(title,value:styles.first(where:{$0.selfID == value})?.text("name") ?? "カスタム")
        }
        ForEach(colors.indices,id:\.self) { index in
            ColorPicker(simple ? labels[index] : title+"の色 "+String(index+1),selection:color(index),supportsOpacity:false)
        }
        DisclosureGroup(title+"のカスタムスタイル") {
            TextField("スタイル",text:$value,axis:.vertical).lineLimit(2...8).textInputAutocapitalization(.never).autocorrectionDisabled()
        }
    }
}
