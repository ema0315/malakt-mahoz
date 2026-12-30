import SwiftUI
import UIKit

private let PHOTO: CGFloat = 2048
let NAVY = hex("#17223b")

struct ScenePicture: View {
    let scene: String
    let dark: Bool
    @State private var picture: UIImage?

    init(_ scene: String, _ dark: Bool) {
        self.scene = scene
        self.dark = dark
    }

    var body: some View {
        ZStack { if let picture { Filled(picture: picture) } }
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .task(id: "\(scene).\(dark)") { picture = await Scenery.picture(scene, dark, 480) }
    }
}

private struct Tile<Picture: View, Label: View>: View {
    private let on: Bool
    private let tag: String
    private let run: () -> Void
    private let picture: Picture
    private let label: Label
    @Environment(\.look) private var look

    init(_ on: Bool, _ tag: String, run: @escaping () -> Void, @ViewBuilder picture: () -> Picture, @ViewBuilder label: () -> Label) {
        self.on = on
        self.tag = tag
        self.run = run
        self.picture = picture()
        self.label = label()
    }

    var body: some View {
        let _ = look
        VStack(alignment: .leading, spacing: s(0.5)) {
            picture
                .padding(3)
                .overlay(Frame(color: on ? C.primary : .clear, corner: Round.md + 3, width: 2))
                .overlay(alignment: .bottomTrailing) { if on { Checked() } }
            label.padding(.horizontal, 2)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .press(tag, active: C.primary.opacity(0.4), corner: Round.lg, on: on, run: run)
    }
}

private struct Checked: View {
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        Icon("check", size: rem(0.8), tint: C.primaryText)
            .frame(width: s(5), height: s(5))
            .background(Circle().fill(C.primary))
            .padding(s(2))
            .allowsHitTesting(false)
    }
}

private struct Tiles: Layout {
    let least: CGFloat
    var gap: CGFloat = s(1)

    private func columns(_ wide: CGFloat) -> Int { max(2, Int((wide + gap) / (least + gap))) }

    private func each(_ wide: CGFloat) -> CGFloat {
        let many = CGFloat(columns(wide))
        return max(0, (wide - gap * (many - 1)) / many)
    }

    private func heights(_ wide: CGFloat, _ subviews: Subviews) -> [CGFloat] {
        let many = columns(wide)
        let tall = subviews.map { $0.sizeThatFits(ProposedViewSize(width: each(wide), height: nil)).height }
        return stride(from: 0, to: tall.count, by: many).map { tall[$0..<min($0 + many, tall.count)].max() ?? 0 }
    }

    private func width(_ proposal: ProposedViewSize) -> CGFloat {
        if let wide = proposal.width, wide.isFinite { return wide }
        return least * 2 + gap
    }

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        let wide = width(proposal)
        let rows = heights(wide, subviews)
        return CGSize(width: wide, height: rows.reduce(0, +) + gap * CGFloat(max(0, rows.count - 1)))
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        let many = columns(bounds.width)
        let wide = each(bounds.width)
        let rows = heights(bounds.width, subviews)
        var top = bounds.minY
        for (index, view) in subviews.enumerated() {
            let column = index % many
            view.place(at: CGPoint(x: bounds.minX + CGFloat(column) * (wide + gap), y: top), anchor: .topLeading, proposal: ProposedViewSize(width: wide, height: nil))
            if column == many - 1 { top += rows[index / many] + gap }
        }
    }
}

private struct Bar: View {
    let wide: CGFloat
    let high: CGFloat
    let color: Color

    var body: some View {
        GeometryReader { room in Capsule(style: .circular).fill(color).frame(width: room.size.width * wide) }.frame(height: u(high)).allowsHitTesting(false)
    }
}

private extension View {
    func pictured(_ high: CGFloat, _ fill: Color) -> some View {
        frame(maxWidth: .infinity).frame(height: u(high)).panel(fill, C.border, Round.md, inset: false).allowsHitTesting(false)
    }
}

struct Themes: View {
    @ObservedObject var m: Mobile
    let row: Record
    var saves = true
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        Tiles(least: u(124)) {
            ForEach(row.rows("choices"), id: \.selfID) { theme($0) }
            if saves {
                Tile(false, "theme-save", run: save) {
                    ZStack { Icon("plus", size: rem(1), tint: C.mutedText) }
                        .frame(maxWidth: .infinity).frame(height: u(56)).dashed(C.border, Round.md, inset: false)
                } label: {
                    Txt(tr("今のテーマを保存"), lines: 1).frame(minHeight: s(6))
                }
            }
        }
    }

    private func put(_ key: String, _ value: String, then: @escaping (Record) -> Void = { _ in }) {
        m.act("put", ["kind": "settings", "id": "", "key": key, "value": value], then: then)
    }

    private func theme(_ choice: Record) -> some View {
        let id = choice.selfID
        let name = choice.text("name")
        return Tile(choice.flag("on"), "theme:\(id)", run: { put("preset", id) }) {
            ThemePicture(choice: choice)
        } label: {
            label(choice)
        }
        .overlay(alignment: .topTrailing) {
            if choice.flag("own") {
                Btn(icon: "trash", size: .xs, tip: tr("削除"), tag: "theme-remove:\(id)") {
                    m.layers.confirm(tr("テーマを削除"), tr("「{name}」を削除します。元に戻せません。", ["name": name]), tr("削除する")) { put("remove.\(id)", name) }
                }
                .padding(6)
            }
        }
    }

    @ViewBuilder private func label(_ choice: Record) -> some View {
        let id = choice.selfID
        let name = Name(m, id, choice.text("name"), whole: true) { put("rename.\(id)", $0) }.wide().frame(minHeight: s(6))
        if choice.flag("own") { name.tap("theme-name:\(id)") { m.naming = id } } else { name }
    }

    private func save() {
        let names = Set(row.rows("choices").map { $0.text("name") })
        var name = tr("新しいテーマ")
        var count = 2
        while names.contains(name) {
            name = tr("新しいテーマ {n}", ["n": count])
            count += 1
        }
        put("presetName", name) { _ in
            m.run {
                let shown = try await m.read(screen("settings", ["q": ""]))
                let own = settingRow(shown, "Themes")?.rows("choices").first { $0.text("name") == name }
                m.naming = own?.selfID ?? ""
            }
        }
    }
}

func settingRow(_ shown: Record, _ id: String) -> Record? {
    shown.rows("pages").flatMap { $0.rows("sections") }.flatMap { $0.rows("rows") }.first { $0.selfID == id }
}

private struct ThemePicture: View {
    let choice: Record
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        let mode = choice.text("mode")
        let dark = mode == "dark" || (mode != "light" && Look.dark)
        let colors = choice.obj(dark ? "dark" : "light")
        let page = hex(colors.text("page"))
        let ink = dark ? Color.white : Color.black
        let scene = choice.text("scene")
        let floating = choice.flag("floating")
        let panel = scene.isEmpty ? ink.opacity(0.06) : page.opacity(1 - Double(choice.int("clear", 40)) / 100)
        ZStack {
            if !scene.isEmpty { ScenePicture(scene, dark) }
            HStack(spacing: floating ? u(3) : u(1)) {
                RoundedRectangle(cornerRadius: floating ? u(4) : 0, style: .circular).fill(panel).frame(width: u(22))
                VStack(alignment: .leading, spacing: u(4)) {
                    Capsule(style: .circular).fill(hex(colors.text("accent"))).frame(width: u(26), height: u(5))
                    Bar(wide: 1, high: 3, color: ink.opacity(0.45))
                    Bar(wide: 0.6, high: 3, color: ink.opacity(0.3))
                    Spacer(minLength: 0)
                }
                .padding(u(5))
                .background(RoundedRectangle(cornerRadius: floating ? u(4) : 0, style: .circular).fill(panel))
            }
            .padding(floating ? u(6) : 1)
        }
        .pictured(56, page)
    }
}

struct Layouts: View {
    @ObservedObject var m: Mobile
    let row: Record

    var body: some View {
        Tiles(least: u(124)) {
            ForEach(row.rows("choices"), id: \.selfID) { choice in
                let id = choice.selfID
                Tile(id == row.text("value"), "layout:\(id)", run: { m.put(row, id) }) {
                    LayoutPicture(id: id)
                } label: {
                    Txt(choice.text("name"), lines: 1).frame(minHeight: s(6))
                }
            }
        }
    }
}

private struct LayoutPicture: View {
    let id: String
    @Environment(\.look) private var look

    private var float: Bool { id == "float" }
    private var over: Bool { id == "overlay" || id == "cards" || float }
    private var dim: Color { C.mutedText.opacity(0.5) }

    var body: some View {
        let _ = look
        ZStack(alignment: .trailing) {
            HStack(spacing: float ? u(4) : 0) {
                if id == "cards" { cards } else { part(float) { ForEach([0.8, 0.6, 0.7, 0.5], id: \.self) { Bar(wide: $0, high: 3, color: dim) } } }
                if !over { side(true).frame(width: u(30)) }
                if id == "three" { side(false).frame(width: u(30)) }
            }
            .padding(float ? u(5) : 0)
            if over { side(true).frame(width: u(44)).shadow(color: Color.black.opacity(Look.dark ? 0.5 : 0.2), radius: 8, y: 4) }
        }
        .pictured(56, C.muted)
    }

    private var cards: some View {
        VStack(spacing: u(3)) {
            ForEach(0..<3, id: \.self) { _ in
                Bar(wide: 0.7, high: 3, color: dim).padding(u(4)).frame(maxWidth: .infinity, maxHeight: .infinity).panel(C.background, C.border, u(4))
            }
        }
        .padding(u(3))
    }

    private func side(_ accent: Bool) -> some View {
        part(float) {
            Bar(wide: 0.7, high: 4, color: accent ? C.primary : dim)
            Bar(wide: 1, high: 3, color: dim)
            Bar(wide: 0.8, high: 3, color: dim)
        }
    }

    private func part<V: View>(_ round: Bool, @ViewBuilder _ content: () -> V) -> some View {
        VStack(alignment: .leading, spacing: u(3)) {
            content()
            Spacer(minLength: 0)
        }
        .padding(u(4))
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
        .panel(C.background, C.border, round ? u(4) : 0)
    }
}

extension Mobile {
    func pickScene(_ row: Record) { layers.dialog(tr("背景の画像")) { [self] _ in Scenes(m: self, row: row) } }

    func keepPhoto(_ data: Data, _ name: String) async throws -> String {
        let path = "scenes/\(UUID().uuidString)/\(safeName(name)).jpg"
        let file = Folder.support.appendingPathComponent(path)
        try await Task.detached {
            guard let image = Shrink.image(data, PHOTO) else { throw Failure(tr("画像を読めませんでした")) }
            guard let made = image.jpegData(compressionQuality: 0.9) else { throw Failure(tr("画像を保存できませんでした")) }
            try FileManager.default.createDirectory(at: file.deletingLastPathComponent(), withIntermediateDirectories: true)
            try made.write(to: file, options: .atomic)
        }.value
        return Scenery.own + path
    }

    func movePhoto() {
        let target = profile
        let old = Folder.support.appendingPathComponent("wallpaper-\(target).jpg")
        guard FileManager.default.fileExists(atPath: old.path) else { return }
        run { [self] in
            let path = "scenes/\(UUID().uuidString)/wallpaper.jpg"
            let next = Folder.support.appendingPathComponent(path)
            try FileManager.default.createDirectory(at: next.deletingLastPathComponent(), withIntermediateDirectories: true)
            try FileManager.default.copyItem(at: old, to: next)
            _ = try await send(edit("put", ["kind": "settings", "id": "", "key": "Scene", "value": Scenery.own + path]), target)
            try FileManager.default.removeItem(at: old)
            if target == profile { try await load() }
        }
    }

    func pickAppIcon(_ row: Record) { layers.dialog(row.text("name"), width: 520) { [self] _ in AppIcons(self, row) } }

    func pickFont(_ row: Record) {
        layers.dialog(row.text("name"), width: 440) { [self] _ in
            Reading(self, screen("settings", ["q": ""])) { [self] shown in FontPicker(self, settingRow(shown, row.selfID) ?? row) }
        }
    }

    func pickPlace(_ row: Record) {
        layers.dialog(row.text("name")) { [self] layer in
            Reading(self, screen("places")) { [self] places in
                VStack(spacing: s(0.5)) {
                    ForEach(places.rows("rows"), id: \.selfID) { place in
                        SpaceChoice(place: place, on: place.selfID == row.text("value")) { [self] in
                            layers.close(layer)
                            put(row, place.selfID)
                        }
                    }
                }
            }
        }
    }

    func pickSpace(_ name: String) {
        layers.dialog(name) { [self] layer in
            let spaces = shell.rows("workspaces")
            if spaces.isEmpty { Quiet(tr("ワークスペースはありません。"), size: Size.SM) }
            VStack(spacing: s(0.5)) {
                ForEach(spaces, id: \.selfID) { space in
                    SpaceChoice(place: space, on: false, trail: "chevron-right") { [self] in
                        layers.close(layer)
                        spaceSettings(space.selfID)
                    }
                }
            }
        }
    }

    func pickExcept(_ id: String) {
        let people = id == "DonePeople"
        layers.dialog(people ? tr("知らせる担当者") : tr("知らせるワークスペース")) { [self] _ in
            Reading(self, screen("settings", ["q": ""])) { [self] shown in
                let choices = settingRow(shown, id)?.rows("choices") ?? []
                VStack(alignment: .leading, spacing: s(0.5)) {
                    if choices.isEmpty { Quiet(people ? tr("ほかの担当者はいません。") : tr("ワークスペースはありません。"), size: Size.SM) }
                    ForEach(choices, id: \.selfID) { choice in
                        Excepted(choice: choice) { [self] in act(people ? "except_person" : "except_workspace", ["id": choice.selfID]) }
                    }
                }
            }
        }
    }
}

private struct Scenes: View {
    @ObservedObject var m: Mobile
    let row: Record
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        let now = Look.scene
        let own = now.hasPrefix(Scenery.own)
        Tiles(least: u(152)) {
            ForEach(row.rows("choices"), id: \.selfID) { choice in
                let id = choice.selfID
                tile(id == now, "scene:\(id)", choice.text("name"), id.isEmpty ? "x" : "", id) { put(id) }
            }
            tile(own, "scene:file", own ? now.split(separator: "/").last.map(String.init) ?? "" : tr("画像を選ぶ"), own ? "" : "upload", now, run: choose)
        }
    }

    private func tile(_ on: Bool, _ tag: String, _ label: String, _ icon: String, _ scene: String, run: @escaping () -> Void) -> some View {
        Tile(on, tag, run: run) {
            ZStack { if icon.isEmpty { ScenePicture(scene, Look.dark) } else { Icon(icon, tint: C.mutedText) } }.pictured(80, C.muted)
        } label: {
            Txt(label, lines: 1)
        }
    }

    private func put(_ scene: String) { m.act("put", ["kind": "settings", "id": "", "key": "Scene", "value": scene]) }

    private func choose() {
        Picker.photo(m) { data, name in m.run {
            let kept = try await m.keepPhoto(data, name)
            put(m.mirrored ? Scenery.own + Scenery.file(kept).path : kept)
        } }
    }
}

private struct FontPicker: View {
    private let m: Mobile
    private let row: Record
    @State private var chain: [String]
    @State private var names: [String] = []
    @State private var find = ""
    @State private var saving = 0
    @State private var held: Int?
    @State private var over: Int?
    @Environment(\.look) private var look

    init(_ m: Mobile, _ row: Record) {
        self.m = m
        self.row = row
        _chain = State(initialValue: row.strings("fonts"))
    }

    private var kept: [String] { row.strings("fonts") }

    var body: some View {
        let _ = look
        let key = find.trimmingCharacters(in: .whitespacesAndNewlines)
        let shown = names.filter { key.isEmpty || $0.localizedCaseInsensitiveContains(key) }
        VStack(alignment: .leading, spacing: s(3)) {
            VStack(spacing: s(1)) {
                ForEach(Array(chain.enumerated()), id: \.element) { ix, name in
                    link(ix, name).transition(Look.still ? .identity : .opacity.combined(with: .offset(y: -6)))
                }
            }
            Rule()
            Entry(find, hint: tr("フォントを検索"), icon: "search", clear: true) { find = $0 }
            Scroll(fill: true) {
                LazyVStack(alignment: .leading, spacing: 0) { ForEach(shown, id: \.self) { choice($0) } }
            }
            .frame(height: u(300))
            .overlay(alignment: .topLeading) { if shown.isEmpty && !key.isEmpty { Quiet(tr("見つかりません。"), size: Size.SM) } }
        }
        .onAppear { names = Fonts.names() }
        .onChange(of: kept) { if saving == 0 { chain = $0 } }
    }

    private func link(_ ix: Int, _ name: String) -> some View {
        let below = held.map { $0 < ix } ?? false
        let last = chain.count - 1
        return HStack(spacing: s(2)) {
            face(ix, name)
                .accessibilityElement(children: .ignore)
                .accessibilityLabel(Text(verbatim: Fonts.find(name, rem(1)) == nil ? tr("{n} {name}、この端末にありません", ["n": ix + 1, "name": name]) : "\(ix + 1) \(name)"))
                .accessibilityIdentifier("font-row:\(ix)")
                .accessibilityAction(named: Text(verbatim: tr("上へ"))) { if ix > 0 { move(ix, ix - 1) } }
                .accessibilityAction(named: Text(verbatim: tr("下へ"))) { if ix < last { move(ix, ix + 1) } }
            if last > 0 { RemoveX(tr("外す"), tag: "font-remove:\(ix)") { drop(name) } }
        }
        .padding(.leading, s(2) + 1).padding(.trailing, 1)
        .frame(minHeight: u(40))
        .background(RoundedRectangle(cornerRadius: Round.md, style: .circular).fill(C.raised))
        .overlay(Frame(color: C.border, corner: Round.md))
        .opacity(held == ix ? 0.4 : 1)
        .overlay(alignment: below ? .bottom : .top) {
            if over == ix && held != ix {
                Capsule(style: .circular).fill(C.ring).frame(height: u(2)).padding(.horizontal, s(2)).offset(y: below ? u(3) : -u(3)).allowsHitTesting(false)
            }
        }
    }

    private func face(_ ix: Int, _ name: String) -> some View {
        let missing = Fonts.find(name, rem(1)) == nil
        return HStack(spacing: s(2)) {
            HStack(spacing: s(2)) {
                Icon("grip-vertical", size: rem(0.875), tint: C.mutedText)
                Txt(String(ix + 1), size: Size.XS, color: C.mutedText, lines: 1).frame(width: u(16), alignment: .leading)
            }
            .frame(maxHeight: .infinity)
            .background(Grip(tag: "font-grip:\(ix)") { slide(ix, $0, $1) })
            lettered(name, missing).wide()
            if missing {
                Icon("triangle-exclamation-point", size: rem(0.875), tint: C.warning)
                    .background(Touch { m.layers.tip(tr("この端末にありません"), $0) })
            }
        }
    }

    private func lettered(_ name: String, _ missing: Bool = false) -> some View {
        Text(verbatim: name).font(Font((Fonts.find(name, rem(1)) ?? Look.face(rem(1))) as CTFont))
            .strikethrough(missing).foregroundColor(missing ? C.mutedText : C.foreground).lineLimit(1).allowsHitTesting(false)
    }

    private func choice(_ name: String) -> some View {
        let on = chain.contains(name)
        return HStack(spacing: s(2)) {
            lettered(name).wide()
            Icon(on ? "check" : "plus", size: rem(0.875), tint: on ? C.primary : C.mutedText)
        }
        .padding(.horizontal, s(3))
        .frame(minHeight: u(40))
        .press("font:\(name)", active: C.accent, corner: Round.md, on: on) { if on { drop(name) } else { set(chain + [name]) } }
    }

    private func slide(_ ix: Int, _ y: CGFloat?, _ done: Bool) {
        let at = y.map { min(chain.count - 1, max(0, ix + Int(($0 / (u(40) + s(1))).rounded(.down)))) }
        held = done ? nil : ix
        over = done ? nil : at
        if done, let at { move(ix, at) }
    }

    private func move(_ from: Int, _ to: Int) {
        var next = chain
        next.insert(next.remove(at: from), at: to)
        set(next)
    }

    private func drop(_ name: String) { set(chain.filter { $0 != name }) }

    private func set(_ next: [String]) {
        guard next != chain, !next.isEmpty else { return }
        withAnimation(quint(0.2)) { chain = next }
        saving += 1
        m.run {
            defer { saving -= 1 }
            do {
                let text = next == [row.text("stock")] ? "" : line(next)
                _ = try await m.send(edit("put", ["kind": "settings", "id": "", "key": row.selfID, "value": text]))
                try await m.load()
            } catch {
                chain = kept
                throw error
            }
        }
    }
}

struct Grip: UIViewRepresentable {
    let tag: String
    let slide: (CGFloat?, Bool) -> Void

    func makeUIView(context: Context) -> GripView { GripView() }

    func updateUIView(_ view: GripView, context: Context) {
        view.accessibilityIdentifier = tag
        view.slide = slide
    }

    func sizeThatFits(_ proposal: ProposedViewSize, uiView: GripView, context: Context) -> CGSize? {
        CGSize(width: proposal.width ?? 1, height: proposal.height ?? 1)
    }
}

final class GripView: UIView, UIGestureRecognizerDelegate {
    var slide: (CGFloat?, Bool) -> Void = { _, _ in }

    override init(frame: CGRect) {
        super.init(frame: frame)
        let pan = UIPanGestureRecognizer(target: self, action: #selector(moved))
        pan.delegate = self
        addGestureRecognizer(pan)
    }

    required init?(coder: NSCoder) { nil }

    @objc private func moved(_ pan: UIPanGestureRecognizer) {
        switch pan.state {
        case .began, .changed: slide(pan.location(in: self).y, false)
        case .ended: slide(pan.location(in: self).y, true)
        case .cancelled, .failed: slide(nil, true)
        default: break
        }
    }

    func gestureRecognizer(_ first: UIGestureRecognizer, shouldBeRequiredToFailBy other: UIGestureRecognizer) -> Bool {
        other is UIPanGestureRecognizer
    }
}

private struct AppIcons: View {
    private let m: Mobile
    @State private var icon: String
    @State private var color: String
    @State private var find = ""
    @State private var ready: [String] = []
    @Environment(\.look) private var look

    init(_ m: Mobile, _ row: Record) {
        self.m = m
        _icon = State(initialValue: row.text("value"))
        _color = State(initialValue: palette.first { $0.1 == row.text("tint") }?.0 ?? "")
    }

    private var drawn: Bool { !icon.isEmpty && !icon.hasPrefix("custom") }

    var body: some View {
        let _ = look
        Reading(m, screen("glyphs", ["q": find, "limit": 320])) { found in
            let names = found.strings("own") + Array(found.strings("icons").filter { !$0.hasPrefix("emoji-") }.prefix(160))
            VStack(alignment: .leading, spacing: s(3)) {
                Wrap(gap: s(1)) {
                    dot(NAVY, "", tr("標準"))
                    ForEach(found.rows("colors"), id: \.name) { row in dot(hex(row.text("tint")), row.text("name"), row.text("name")) }
                }
                HStack(spacing: s(2)) {
                    Entry(find, hint: tr("アイコンを検索"), tag: "icon-search", icon: "search", clear: true) { find = $0 }
                    Btn(icon: "image-plus", fill: .ghost, tip: tr("画像を追加"), run: photo)
                }
                tiles(names, Set(found.strings("home")))
            }
        }
    }

    private func dot(_ fill: Color, _ name: String, _ tip: String) -> some View {
        let on = drawn && color == name
        return Circle().fill(fill).frame(width: u(24), height: u(24)).frame(width: u(40), height: u(40)).allowsHitTesting(false)
            .press("color:\(tip)", label: tip, active: C.secondaryHover, corner: Round.md, on: on) { put(drawn ? icon : "folder", name) }
            .overlay(Frame(color: on ? C.foreground : .clear, corner: Round.md))
    }

    private func tiles(_ names: [String], _ home: Set<String>) -> some View {
        let outside = ready.filter { home.contains($0) }
        let inside = ready.filter { !home.contains($0) }
        return Scroll(fill: true) {
            VStack(alignment: .leading, spacing: s(2)) {
                if names.isEmpty { Quiet(tr("見つかりません。"), size: Size.SM) }
                if find.isEmpty || !outside.isEmpty {
                    Quiet(tr("ホーム画面とアプリの中"), size: Size.SM)
                    grid(outside, standard: find.isEmpty)
                }
                if !inside.isEmpty {
                    Quiet(tr("アプリの中だけ"), size: Size.SM)
                    grid(inside, standard: false)
                }
            }
            .wide()
        }
        .frame(height: u(320))
        .task(id: names) {
            await Art.fetch(names)
            if !Task.isCancelled { ready = names }
        }
    }

    private func grid(_ names: [String], standard: Bool) -> some View {
        let tint = drawn ? palette.first { $0.0 == color }?.1 ?? "" : ""
        return LazyVGrid(columns: [GridItem(.adaptive(minimum: u(52), maximum: u(52)), spacing: s(1), alignment: .leading)], alignment: .leading, spacing: s(1)) {
            if standard { cell("", tr("標準"), "") { put("", "") } }
            ForEach(names, id: \.self) { name in cell(name, name, tint) { put(name, name.hasPrefix("custom") || !drawn ? "" : color) } }
        }
    }

    private func cell(_ name: String, _ tip: String, _ tint: String, run: @escaping () -> Void) -> some View {
        AppFace(icon: name, color: tint, side: u(34)).frame(width: u(52), height: u(52))
            .press("app-icon:\(name)", label: tip, active: C.secondaryHover, corner: Round.md, on: icon == name, run: run)
            .overlay(Frame(color: icon == name ? C.foreground : .clear, corner: Round.md))
    }

    private func put(_ next: String, _ name: String) {
        icon = next
        color = name
        m.act("app_icon", ["icon": next.isEmpty ? nil : next, "color": name.isEmpty ? nil : name])
    }

    private func photo() {
        Picker.photo(m) { data, _ in
            m.run {
                guard let image = Shrink.image(data, 512)?.pngData() else { throw Failure(tr("画像を読み込めませんでした")) }
                let folder = try Folder.fresh()
                defer { Folder.remove(folder) }
                let file = folder.appendingPathComponent("icon.png")
                try image.write(to: file)
                let name = try await m.send(edit("add_icon", ["path": file.path])).text("name")
                await Art.fetch([name])
                put(name, "")
            }
        }
    }
}

private struct SpaceChoice: View {
    let place: Record
    let on: Bool
    var trail = "check"
    let run: () -> Void
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        HStack(spacing: s(2)) {
            Icon(place.text("icon"), size: u(16), tint: hue(place.text("tint"), C.foreground))
            Txt(place.text("name"), size: Size.BASE, lines: 1).wide()
            if on || trail != "check" { Icon(trail, size: rem(0.875), tint: on ? C.primary : C.mutedText) }
        }
        .padding(.leading, u(12) + u(16) * CGFloat(place.int("depth"))).padding(.trailing, s(3))
        .frame(minHeight: u(36))
        .press("place:\(place.selfID)", active: C.accent, corner: Round.md, run: run)
    }
}

private struct Excepted: View {
    let choice: Record
    let run: () -> Void
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        HStack(spacing: s(2)) {
            Txt(choice.text("name"), size: Size.BASE, lines: 1).wide()
            if choice.flag("on") { Icon("check", size: rem(0.875), tint: C.primary) }
        }
        .padding(.leading, u(12) + u(16) * CGFloat(choice.int("depth"))).padding(.trailing, s(3))
        .frame(minHeight: u(36))
        .press("except:\(choice.selfID)", active: C.accent, corner: Round.md, on: choice.flag("on"), state: .flips(choice.flag("on")), run: run)
    }
}

struct Slider: View {
    private let value: Int
    private let range: ClosedRange<Int>
    private let tip: String
    private let track: [Color]
    private let live: Bool
    private let change: (Int) -> Void
    @State private var held: Int?
    @Environment(\.look) private var look

    init(_ value: Int, _ range: ClosedRange<Int>, tip: String = "", track: [Color] = [], live: Bool = false, change: @escaping (Int) -> Void) {
        self.value = value
        self.range = range
        self.tip = tip
        self.track = track
        self.live = live
        self.change = change
    }

    private var span: Int { max(1, range.upperBound - range.lowerBound) }

    var body: some View {
        let _ = look
        let now = held ?? value
        GeometryReader { room in
            let far = max(0, room.size.width - 16) * CGFloat(now - range.lowerBound) / CGFloat(span)
            ZStack(alignment: .leading) {
                if track.isEmpty {
                    Capsule(style: .circular).fill(C.primary.opacity(0.2)).frame(height: 6)
                    Capsule(style: .circular).fill(C.primary).frame(width: 8 + far, height: 6)
                } else {
                    LinearGradient(colors: track, startPoint: .leading, endPoint: .trailing).frame(height: 6).clipShape(Capsule(style: .circular))
                }
                Circle().fill(C.background).overlay(Circle().strokeBorder(C.primary.opacity(0.5), lineWidth: 1)).frame(width: 16, height: 16).offset(x: far)
            }
            .frame(width: room.size.width, height: room.size.height, alignment: .leading)
        }
        .frame(height: 28)
        .allowsHitTesting(false)
        .background(Rail(tag: "slider:\(tip)", slide: slide))
        .onChange(of: value) { _ in held = nil }
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(Text(verbatim: tip))
        .accessibilityValue(Text(verbatim: String(now)))
        .accessibilityIdentifier("slider:\(tip)")
        .accessibilityAdjustableAction { way in
            let step = max(1, span / 20)
            change(min(range.upperBound, max(range.lowerBound, now + (way == .increment ? step : -step))))
        }
    }

    private func slide(_ part: CGFloat, _ done: Bool) {
        let next = range.lowerBound + Int((part * CGFloat(span)).rounded())
        held = next
        if live || done { change(next) }
        guard done else { return }
        Task {
            try? await Task.sleep(nanoseconds: 600_000_000)
            held = nil
        }
    }
}

struct Rail: UIViewRepresentable {
    let tag: String
    let slide: (CGFloat, Bool) -> Void

    func makeUIView(context: Context) -> RailView { RailView() }

    func updateUIView(_ view: RailView, context: Context) {
        view.accessibilityIdentifier = tag
        view.slide = slide
    }

    func sizeThatFits(_ proposal: ProposedViewSize, uiView: RailView, context: Context) -> CGSize? {
        CGSize(width: proposal.width ?? 1, height: proposal.height ?? 1)
    }
}

final class RailView: UIControl {
    var slide: (CGFloat, Bool) -> Void = { _, _ in }
    private var last: CGFloat = 0

    private func move(_ touch: UITouch, _ done: Bool) {
        last = min(1, max(0, (touch.location(in: self).x - 8) / max(1, bounds.width - 16)))
        slide(last, done)
    }

    override func beginTracking(_ touch: UITouch, with event: UIEvent?) -> Bool {
        move(touch, false)
        return true
    }

    override func continueTracking(_ touch: UITouch, with event: UIEvent?) -> Bool {
        move(touch, false)
        return true
    }

    override func endTracking(_ touch: UITouch?, with event: UIEvent?) { if let touch { move(touch, true) } else { slide(last, true) } }

    override func cancelTracking(with event: UIEvent?) { slide(last, true) }
}

private struct Paint: Equatable {
    var hue: Double
    var saturation: Double
    var light: Double

    init(_ hue: Double, _ saturation: Double, _ light: Double) {
        self.hue = min(360, max(0, hue))
        self.saturation = min(1, max(0, saturation))
        self.light = min(1, max(0, light))
    }

    init(_ code: String) {
        let value = Int(code.hasPrefix("#") ? String(code.dropFirst()) : code, radix: 16) ?? 0
        let red = Double((value >> 16) & 255) / 255
        let green = Double((value >> 8) & 255) / 255
        let blue = Double(value & 255) / 255
        let most = max(red, green, blue)
        let least = min(red, green, blue)
        let light = (most + least) / 2
        let span = most - least
        guard span > 0 else {
            self.init(0, 0, light)
            return
        }
        let turn: Double
        if most == red { turn = ((green - blue) / span + 6).truncatingRemainder(dividingBy: 6) }
        else if most == green { turn = (blue - red) / span + 2 }
        else { turn = (red - green) / span + 4 }
        self.init(turn * 60, span / (1 - abs(2 * light - 1)), light)
    }

    var code: String {
        let chroma = (1 - abs(2 * light - 1)) * saturation
        let sector = hue / 60
        let second = chroma * (1 - abs(sector.truncatingRemainder(dividingBy: 2) - 1))
        let base = light - chroma / 2
        let parts: (Double, Double, Double)
        switch Int(sector) {
        case 0: parts = (chroma, second, 0)
        case 1: parts = (second, chroma, 0)
        case 2: parts = (0, chroma, second)
        case 3: parts = (0, second, chroma)
        case 4: parts = (second, 0, chroma)
        default: parts = (chroma, 0, second)
        }
        func byte(_ part: Double) -> Int { Int(((part + base) * 255).rounded()) }
        return String(format: "#%02x%02x%02x", byte(parts.0), byte(parts.1), byte(parts.2))
    }

    var color: Color { hex(code) }
}

func hexText(_ color: Color) -> String {
    var red: CGFloat = 0
    var green: CGFloat = 0
    var blue: CGFloat = 0
    var alpha: CGFloat = 0
    UIColor(color).getRed(&red, green: &green, blue: &blue, alpha: &alpha)
    func byte(_ part: CGFloat) -> Int { Int((min(1, max(0, part)) * 255).rounded()) }
    return String(format: "#%02x%02x%02x", byte(red), byte(green), byte(blue))
}

struct ColorWell: View {
    private let value: String
    private let featured: [String]
    private let tip: String
    private let tag: String
    private let change: (String) -> Void
    @Environment(\.layers) private var layers
    @Environment(\.look) private var look

    init(_ value: String, _ featured: [String], _ tip: String, _ tag: String, change: @escaping (String) -> Void) {
        self.value = value
        self.featured = featured
        self.tip = tip
        self.tag = tag
        self.change = change
    }

    var body: some View {
        let _ = look
        let corner = min(4, Round.md)
        RoundedRectangle(cornerRadius: corner, style: .circular).fill(hue(value, C.foreground))
            .overlay(Frame(color: C.foreground.opacity(0.15), corner: corner))
            .padding(4)
            .frame(width: rem(1.75), height: rem(1.75))
            .allowsHitTesting(false)
            .press(tag, label: tip, base: C.raised, active: C.pressed, corner: Round.md, at: { rect in
                layers?.popup(rect) { _ in ColorPicker(value.isEmpty ? hexText(C.foreground) : value, featured, change: change) }
            })
            .overlay(Frame(color: C.input, corner: Round.md))
    }
}

private struct ColorPicker: View {
    let featured: [String]
    let change: (String) -> Void
    @State private var code: String
    @State private var paint: Paint
    @State private var kept: String
    @Environment(\.look) private var look

    init(_ first: String, _ featured: [String], change: @escaping (String) -> Void) {
        self.featured = featured
        self.change = change
        _code = State(initialValue: String(first.prefix(7)))
        _paint = State(initialValue: Paint(String(first.prefix(7))))
        _kept = State(initialValue: first.prefix(7).lowercased())
    }

    var body: some View {
        let _ = look
        Popover(width: u(236), pad: s(2)) {
            VStack(alignment: .leading, spacing: s(3)) {
                if !featured.isEmpty {
                    HStack(spacing: s(1)) {
                        ForEach(featured, id: \.self) { cell(String($0.prefix(7))) }
                        ForEach(0..<max(0, 8 - featured.count), id: \.self) { _ in Color.clear.frame(maxWidth: .infinity).frame(height: 1) }
                    }
                }
                VStack(spacing: s(1)) { ForEach([0.9, 0.75, 0.6, 0.48, 0.36, 0.22], id: \.self) { shades($0) } }
                sliders
                HStack(spacing: s(2)) {
                    Color.clear.frame(width: s(6), height: s(6)).panel(paint.color, C.border, Round.md, inset: false)
                    Entry(code, hint: "#rrggbb", tip: tr("色のコード"), tag: "color-code", small: true, mono: true, done: typed) { code = $0 }
                    Btn(icon: "check", fill: .primary, size: .s, tip: tr("決定"), tag: "color-done", enabled: fresh != nil, run: typed)
                }
            }
        }
    }

    private func shades(_ light: Double) -> some View {
        HStack(spacing: s(1)) {
            cell(Paint(0, 0, light).code)
            ForEach([0.0, 28, 48, 140, 190, 220, 270], id: \.self) { cell(Paint($0, 0.75, light).code) }
        }
    }

    private func cell(_ shade: String) -> some View {
        let on = shade == paint.code
        return Color.clear.aspectRatio(1, contentMode: .fit).frame(maxWidth: .infinity)
            .press("shade:\(shade)", label: shade, base: hex(shade), active: hex(shade).opacity(0.7), corner: 4, on: on) { set(shade) }
            .overlay(Frame(color: on ? C.foreground : C.foreground.opacity(0.1), corner: 4, width: on ? 2 : 1))
    }

    @ViewBuilder private var sliders: some View {
        Slider(Int(paint.hue.rounded()), 0...360, tip: tr("色相"), track: (0...6).map { Paint(Double($0) * 60, 1, 0.5).color }, live: true) {
            slide(Paint(Double($0), paint.saturation, paint.light))
        }
        Slider(
            Int((paint.saturation * 100).rounded()), 0...100, tip: tr("彩度"),
            track: [Paint(paint.hue, 0, paint.light).color, Paint(paint.hue, 1, paint.light).color], live: true
        ) { slide(Paint(paint.hue, Double($0) / 100, paint.light)) }
        Slider(
            Int((paint.light * 100).rounded()), 0...100, tip: tr("明るさ"), track: [.black, Paint(paint.hue, paint.saturation, 0.5).color, .white], live: true
        ) { slide(Paint(paint.hue, paint.saturation, Double($0) / 100)) }
    }

    private func slide(_ next: Paint) {
        paint = next
        code = next.code
    }

    private func set(_ shade: String) {
        paint = Paint(shade)
        code = shade
        kept = shade.lowercased()
        change(shade)
    }

    private var fresh: String? {
        let text = code.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        guard text.range(of: "^#?[0-9a-f]{6}$", options: .regularExpression) != nil else { return nil }
        let shade = text.hasPrefix("#") ? text : "#\(text)"
        return shade == kept ? nil : shade
    }

    private func typed() { if let fresh { set(fresh) } }
}
