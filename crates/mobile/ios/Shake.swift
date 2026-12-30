import ImageIO
import SwiftUI
import UIKit
import UniformTypeIdentifiers
import Vision
import WebKit

struct Shot {
    let picture: UIImage
    let data: Data
}

@MainActor enum Report {
    static let tile: CGFloat = 10
    private static let pageTile: CGFloat = 24

    static func writing(_ view: UIView) -> Bool {
        if view.isFirstResponder { return view is UIKeyInput }
        return view.subviews.contains(where: writing)
    }

    nonisolated static let off = "report.still"
    private static weak var sheet: DialogLayer?

    nonisolated static var shakes: Bool { !UserDefaults.standard.bool(forKey: off) }

    static func open(_ window: UIWindow, _ m: Mobile) {
        if let sheet, !sheet.leaving, m.layers.stack.contains(where: { $0 === sheet }) { return }
        guard let pictures = pictures(window, about(window, m)) else {
            m.fail(tr("画面の画像をコピーできませんでした"), aloud: true)
            return
        }
        m.layers.closeMenus()
        m.layers.sheet(fit: true) { layer in ReportSheet(masked: pictures.masked, plain: pictures.plain) { m.layers.close(layer) } }
        sheet = m.layers.stack.last as? DialogLayer
    }

    private static func about(_ window: UIWindow, _ m: Mobile) -> String {
        var screen = [m.locked ? "locked" : place(m.window)]
        if !m.window.task.isEmpty { screen.append("task") }
        if m.window.listing { screen.append("chats") }
        if m.window.menu { screen.append("menu") }
        if !pages(window).isEmpty { screen.append("web") }
        for layer in m.layers.stack where !layer.leaving {
            let paged = layer.from == "Settings.settings" ? m.settingsShown : ""
            screen.append("\(layer is MenuLayer ? "popup" : "dialog"):\(layer.from)\(paged.isEmpty ? "" : ".\(paged)")")
        }
        var system = utsname()
        uname(&system)
        let machine = withUnsafeBytes(of: &system.machine) { String(decoding: $0.prefix { $0 != 0 }, as: UTF8.self) }
        let tone = window.traitCollection.userInterfaceStyle == .dark ? "dark" : "light"
        let size = "\(Int(window.bounds.width))×\(Int(window.bounds.height))"
        return [screen.joined(separator: " "), scrolled(window), "v\(Mobile.version)", "iOS \(UIDevice.current.systemVersion)", machine, size, tone].filter { !$0.isEmpty }.joined(separator: " · ")
    }

    private static func place(_ window: Window) -> String {
        let at = window.place
        guard at.kind == "list" else { return at.kind }
        let scope = ["all", "unfiled"].contains(at.id) ? at.id : "workspace"
        let tab = window.query(at.id).text("tab")
        return "list.\(scope).\(tab.isEmpty ? "open" : tab)"
    }

    private static func scrolled(_ window: UIWindow) -> String {
        let found = scrolls(window, window).max { $0.bounds.width * $0.bounds.height < $1.bounds.width * $1.bounds.height }
        guard let found else { return "" }
        let inset = found.adjustedContentInset
        let at = found.contentOffset.y + inset.top
        let whole = found.contentSize.height + inset.top + inset.bottom - found.bounds.height
        return "scroll \(Int(at.rounded()))pt \(Int((min(1, max(0, at / whole)) * 100).rounded()))%"
    }

    private static func scrolls(_ view: UIView, _ window: UIWindow) -> [UIScrollView] {
        guard !view.isHidden, view.alpha > 0.01 else { return [] }
        let below = view.subviews.flatMap { scrolls($0, window) }
        guard let page = view as? UIScrollView, !(page is UITextView),
              page.contentSize.height > page.bounds.inset(by: page.adjustedContentInset).height + 1,
              window.hitTest(page.convert(CGPoint(x: page.bounds.midX, y: page.bounds.midY), to: window), with: nil)?.isDescendant(of: page) == true
        else { return below }
        return [page] + below
    }

    private static func pictures(_ window: UIWindow, _ about: String) -> (masked: Shot, plain: Shot)? {
        let bounds = window.bounds
        let format = UIGraphicsImageRendererFormat()
        format.scale = window.screen.scale
        format.opaque = true
        format.preferredRange = .standard
        func taken(_ updated: Bool) -> UIImage {
            UIGraphicsImageRenderer(size: bounds.size, format: format).image { _ in
                window.drawHierarchy(in: bounds, afterScreenUpdates: updated)
            }
        }
        let shot = taken(false)
        let photos = holding(window.layer, Set(Scenery.personal().map { ObjectIdentifier($0) }))
        var bare = shot
        if !photos.isEmpty {
            put(photos, away: true)
            bare = taken(true)
            put(photos, away: false)
        }
        let fine = blocks(bare, tile)
        let coarse = blocks(bare, pageTile)
        let webs = pages(window).map { $0.convert($0.bounds, to: window) }
        let areas = hidden(bare, window)
        let words: [NSAttributedString.Key: Any] = [.font: UIFont.monospacedSystemFont(ofSize: 10, weight: .regular), .foregroundColor: UIColor.white]
        let room = CGSize(width: bounds.width - 16, height: .greatestFiniteMagnitude)
        let told = (about as NSString).boundingRect(with: room, options: .usesLineFragmentOrigin, attributes: words, context: nil)
        let band = ceil(told.height) + 8
        let whole = CGSize(width: bounds.width, height: bounds.height + band)
        func framed(hiding: Bool) -> Shot? {
            let image = UIGraphicsImageRenderer(size: whole, format: format).image { context in
                UIColor.black.setFill()
                context.fill(CGRect(origin: .zero, size: whole))
                (hiding ? bare : shot).draw(in: bounds)
                if hiding {
                    context.cgContext.saveGState()
                    context.cgContext.clip(to: bounds)
                    context.cgContext.interpolationQuality = .none
                    if !areas.isEmpty {
                        context.cgContext.saveGState()
                        context.cgContext.clip(to: areas)
                        spread(fine, tile)
                        context.cgContext.restoreGState()
                    }
                    for page in webs {
                        context.cgContext.saveGState()
                        context.cgContext.clip(to: page)
                        spread(coarse, pageTile)
                        context.cgContext.restoreGState()
                    }
                    context.cgContext.restoreGState()
                }
                (about as NSString).draw(in: CGRect(x: 8, y: bounds.height + 4, width: bounds.width - 16, height: band - 4), withAttributes: words)
            }
            return encoded(image, about)
        }
        guard let masked = framed(hiding: true), let plain = framed(hiding: false) else { return nil }
        return (masked, plain)
    }

    private static func holding(_ layer: CALayer, _ pictures: Set<ObjectIdentifier>) -> [CALayer] {
        guard !layer.isHidden else { return [] }
        let own = layer.contents.map { pictures.contains(ObjectIdentifier($0 as AnyObject)) } == true ? [layer] : []
        return own + (layer.sublayers ?? []).flatMap { holding($0, pictures) }
    }

    private static func put(_ layers: [CALayer], away: Bool) {
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        for layer in layers { layer.isHidden = away }
        CATransaction.commit()
    }

    private static func encoded(_ picture: UIImage, _ about: String) -> Shot? {
        guard let image = picture.cgImage else { return nil }
        let data = NSMutableData()
        guard let file = CGImageDestinationCreateWithData(data, UTType.png.identifier as CFString, 1, nil) else { return nil }
        let told = [kCGImagePropertyPNGDictionary: [kCGImagePropertyPNGDescription: about]]
        CGImageDestinationAddImage(file, image, told as CFDictionary)
        return CGImageDestinationFinalize(file) ? Shot(picture: picture, data: data as Data) : nil
    }

    static func hidden(_ shot: UIImage, _ window: UIWindow) -> [CGRect] {
        let look = VNDetectTextRectanglesRequest()
        guard let image = shot.cgImage, (try? VNImageRequestHandler(cgImage: image).perform([look])) != nil else { return [window.bounds] }
        let size = window.bounds.size
        let seen = (look.results ?? []).map { found in
            let box = found.boundingBox
            return CGRect(x: box.minX * size.width, y: (1 - box.maxY) * size.height, width: box.width * size.width, height: box.height * size.height)
        }
        return (seen + drawn(window.layer, window.layer)).map { $0.insetBy(dx: -2, dy: -2) }
    }

    static func drawn(_ layer: CALayer, _ root: CALayer) -> [CGRect] {
        let harmless = Set((Art.symbols() + Scenery.shown()).map { ObjectIdentifier($0) })
        return painted(layer, root, harmless, bare(layer, root))
    }

    private static func painted(_ layer: CALayer, _ root: CALayer, _ harmless: Set<ObjectIdentifier>, _ grounds: [CGRect]) -> [CGRect] {
        guard !layer.isHidden, layer.opacity > 0.01, !(layer.delegate is MotesView) else { return [] }
        let below = (layer.sublayers ?? []).flatMap { painted($0, root, harmless, grounds) }
        let kind = String(describing: type(of: layer))
        let contents = layer.contents.map { $0 as AnyObject }
        let pictured = contents != nil && layer.contentsCenter == CGRect(x: 0, y: 0, width: 1, height: 1)
        guard pictured || layer is CATextLayer || layer is CAMetalLayer || kind.contains("Drawing") else { return below }
        let place = layer.convert(layer.bounds, to: root)
        if let contents, CFGetTypeID(contents) == CGImage.typeID {
            if harmless.contains(ObjectIdentifier(contents)) { return below }
        } else if grounds.contains(where: { same($0, place) }) {
            return below
        }
        return [place] + below
    }

    private static func bare(_ layer: CALayer, _ root: CALayer) -> [CGRect] {
        let own = layer.delegate is BareView ? [layer.convert(layer.bounds, to: root)] : []
        return own + (layer.sublayers ?? []).flatMap { bare($0, root) }
    }

    private static func same(_ a: CGRect, _ b: CGRect) -> Bool {
        abs(a.minX - b.minX) < 1 && abs(a.minY - b.minY) < 1 && abs(a.width - b.width) < 1 && abs(a.height - b.height) < 1
    }

    private static func blocks(_ image: UIImage, _ tile: CGFloat) -> UIImage {
        let format = UIGraphicsImageRendererFormat()
        format.scale = 1
        format.opaque = true
        format.preferredRange = .standard
        let size = CGSize(width: ceil(image.size.width / tile), height: ceil(image.size.height / tile))
        return UIGraphicsImageRenderer(size: size, format: format).image { context in
            context.cgContext.interpolationQuality = .medium
            image.draw(in: CGRect(x: 0, y: 0, width: image.size.width / tile, height: image.size.height / tile))
        }
    }

    private static func spread(_ small: UIImage, _ tile: CGFloat) {
        small.draw(in: CGRect(x: 0, y: 0, width: small.size.width * tile, height: small.size.height * tile))
    }

    private static func pages(_ view: UIView) -> [UIView] {
        guard !view.isHidden, view.alpha > 0.01 else { return [] }
        if view is WKWebView { return [view] }
        return view.subviews.flatMap(pages)
    }
}

final class BareView: UIView {}

struct Bare: UIViewRepresentable {
    func makeUIView(context: Context) -> BareView {
        let view = BareView()
        view.isUserInteractionEnabled = false
        return view
    }

    func updateUIView(_ view: BareView, context: Context) {}
}

private struct ReportSheet: View {
    let masked: Shot
    let plain: Shot
    let close: () -> Void
    @State private var hides = true
    @State private var shakes = Report.shakes
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        VStack(spacing: s(3)) {
            ZStack(alignment: .trailing) {
                Txt(tr("スクショ"), size: Size.BASE, bold: true).frame(maxWidth: .infinity)
                RemoveX(tr("閉じる"), tag: "report-close", run: close)
            }
            Image(uiImage: shown.picture).resizable().scaledToFit().frame(maxHeight: Look.tall * 0.45)
                .clipShape(RoundedRectangle(cornerRadius: Round.menu, style: .circular))
                .accessibilityHidden(true)
            HStack {
                Txt(tr("文字情報を隠す")).wide()
                Toggle(hides, tip: tr("文字情報を隠す"), tag: "report-hide") { hides = $0 }
            }
            .modifier(SwitchRow())
            HStack {
                Txt(tr("iPhoneを振ってスクショ")).wide()
                Toggle(shakes, tip: tr("iPhoneを振ってスクショ"), tag: "report-shake") {
                    shakes = $0
                    UserDefaults.standard.set(!$0, forKey: Report.off)
                }
            }
            .modifier(SwitchRow())
            Btn(tr("コピー"), "copy", fill: .primary, tag: "report-copy", wide: true) {
                UIPasteboard.general.setData(shown.data, forPasteboardType: UTType.png.identifier)
            }
            .ticking()
        }
        .padding(.horizontal, s(4))
        .padding(.bottom, s(4))
    }

    private var shown: Shot { hides ? masked : plain }
}

extension Mobile {
    func report() {
        window.menu = false
        Task { @MainActor [self] in
            try? await Task.sleep(nanoseconds: 300_000_000)
            if let stage { Report.open(stage, self) }
        }
    }
}

private struct SwitchRow: ViewModifier {
    func body(content: Content) -> some View {
        content.padding(.horizontal, s(3)).padding(.vertical, s(2))
            .background(RoundedRectangle(cornerRadius: Round.menu, style: .circular).fill(C.secondary.opacity(0.5)))
    }
}
