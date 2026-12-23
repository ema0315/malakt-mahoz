import pathlib


def edit(name, pairs):
    path = pathlib.Path("crates/mobile/ios") / name
    text = path.read_text()
    for old, new in pairs:
        assert text.count(old) == 1, (name, old, text.count(old))
        text = text.replace(old, new)
    path.write_text(text)


edit("Look.swift", [("enum Look {\n", 'let TRY = ProcessInfo.processInfo.environment["TRY"] ?? ""\n\nenum Look {\n')])
edit("Glass.swift", [
    ("if #available(iOS 26.0, *) { safeAreaBar", 'if #available(iOS 26.0, *), !TRY.contains("b") { safeAreaBar'),
    ("safeAreaBar(edge: edge, spacing: 0) { GlassEffectContainer(spacing: 0) { content() } }", 'safeAreaBar(edge: edge, spacing: 0) { if TRY.contains("t") { content() } else { GlassEffectContainer(spacing: 0) { content() } } }'),
    ("} else if #available(iOS 26.0, *) {\n            shape", '} else if #available(iOS 26.0, *), !TRY.contains("g") {\n            shape'),
    ("if long && !inside", 'if long && !TRY.contains("l") && !inside'),
])
edit("Dock.swift", [("if #available(iOS 26.0, *) { SystemStops", 'if #available(iOS 26.0, *), !TRY.contains("d") { SystemStops')])
edit("Kit.swift", [("let floats = !glazed", 'let floats = !TRY.contains("a") && !glazed')])
edit("Backdrop.swift", [("if !Look.solid { Glow() }", 'if !Look.solid && !TRY.contains("w") { Glow() }')])
edit("Shell.swift", [
    ("Look.foot = m.stage?", 'if !TRY.contains("f") { Look.foot = m.stage?'),
    ("safeAreaInsets.bottom ?? Look.foot", "safeAreaInsets.bottom ?? Look.foot }"),
    (".bar(.bottom) { Dock(m: m, window: m.window) }", '.bar(.bottom) { if !TRY.contains("k") { Dock(m: m, window: m.window) } }'),
    ("                    HeaderBar(m: m, window: m.window)\n", '                    if !TRY.contains("h") { HeaderBar(m: m, window: m.window) }\n'),
    ("        switch place.kind {\n        case \"list\": ListPage", '        if TRY.contains("p") { Color.clear } else { switch place.kind {\n        case "list": ListPage'),
    ("default: HomePage(m: m, window: window)\n        }", "default: HomePage(m: m, window: window)\n        } }"),
    ("C.deep ? .dark : .light)", 'TRY.contains("c") ? scheme : C.deep ? .dark : .light)'),
    ("    @State private var ground: Double = 0\n", "    @State private var ground: Double = 0\n    @Environment(\\.colorScheme) private var scheme\n"),
    (".background(GeometryReader { room in Color.clear.onChange(of: room.size) { _ in m.objectWillChange.send() } }.ignoresSafeArea())", '.background { if !TRY.contains("r") { GeometryReader { room in Color.clear.onChange(of: room.size) { _ in m.objectWillChange.send() } }.ignoresSafeArea() } }'),
])
