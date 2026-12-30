import ImageIO
import SwiftUI
import UIKit
import UniformTypeIdentifiers
import Vision
import WebKit

@MainActor enum Report {
    static let tile: CGFloat = 10
    private static let pageTile: CGFloat = 24
    private static let band: CGFloat = 32

    static func writing(_ view: UIView) -> Bool {
        if view.isFirstResponder { return view is UIKeyInput }
        return view.subviews.contains(where: writing)
    }

    static func copy(_ window: UIWindow, _ m: Mobile) {
        guard let data = picture(window, about(window, m)) else {
            m.fail(tr("画面の画像をコピーできませんでした"), aloud: true)
            return
        }
        UIPasteboard.general.setData(data, forPasteboardType: UTType.png.identifier)
        UINotificationFeedbackGenerator().notificationOccurred(.success)
        m.layers.tip(tr("コピーしました"), CGRect(x: window.bounds.midX, y: window.bounds.maxY - 120, width: 0, height: 0))
    }

    private static func about(_ window: UIWindow, _ m: Mobile) -> String {
        var screen = [m.locked ? "locked" : m.window.place.kind]
        if !m.window.task.isEmpty { screen.append("task") }
        if m.window.listing { screen.append("chats") }
        if m.window.menu { screen.append("menu") }
        if m.layers.stack.contains(where: { $0 is DialogLayer && !$0.leaving }) { screen.append("dialog") }
        if m.layers.stack.contains(where: { $0 is MenuLayer && !$0.leaving }) { screen.append("popup") }
        var system = utsname()
        uname(&system)
        let machine = withUnsafeBytes(of: &system.machine) { String(decoding: $0.prefix { $0 != 0 }, as: UTF8.self) }
        let version = Bundle.main.infoDictionary?["CFBundleShortVersionString"] as? String ?? ""
        let tone = window.traitCollection.userInterfaceStyle == .dark ? "dark" : "light"
        let size = "\(Int(window.bounds.width))×\(Int(window.bounds.height))"
        return [screen.joined(separator: "."), "v\(version)", "iOS \(UIDevice.current.systemVersion)", machine, size, tone].joined(separator: " · ")
    }

    private static func picture(_ window: UIWindow, _ about: String) -> Data? {
        let bounds = window.bounds
        let format = UIGraphicsImageRendererFormat()
        format.scale = window.screen.scale
        format.opaque = true
        format.preferredRange = .standard
        let shot = UIGraphicsImageRenderer(size: bounds.size, format: format).image { _ in
            window.drawHierarchy(in: bounds, afterScreenUpdates: false)
        }
        let fine = blocks(shot, tile)
        let coarse = blocks(shot, pageTile)
        let webs = pages(window).map { $0.convert($0.bounds, to: window) }
        let whole = CGSize(width: bounds.width, height: bounds.height + band)
        let areas = written(shot, window).map { $0.insetBy(dx: -2, dy: -2) }
        let hidden = UIGraphicsImageRenderer(size: whole, format: format).image { context in
            UIColor.black.setFill()
            context.fill(CGRect(origin: .zero, size: whole))
            shot.draw(in: bounds)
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
            let words: [NSAttributedString.Key: Any] = [.font: UIFont.monospacedSystemFont(ofSize: 10, weight: .regular), .foregroundColor: UIColor.white]
            (about as NSString).draw(in: CGRect(x: 8, y: bounds.height + 4, width: bounds.width - 16, height: band - 4), withAttributes: words)
        }
        guard let image = hidden.cgImage else { return nil }
        let data = NSMutableData()
        guard let file = CGImageDestinationCreateWithData(data, UTType.png.identifier as CFString, 1, nil) else { return nil }
        let told = [kCGImagePropertyPNGDictionary: [kCGImagePropertyPNGDescription: about]]
        CGImageDestinationAddImage(file, image, told as CFDictionary)
        return CGImageDestinationFinalize(file) ? data as Data : nil
    }

    private static func written(_ shot: UIImage, _ window: UIWindow) -> [CGRect] {
        let look = VNDetectTextRectanglesRequest()
        guard let image = shot.cgImage, (try? VNImageRequestHandler(cgImage: image).perform([look])) != nil else { return [window.bounds] }
        let size = window.bounds.size
        let seen = (look.results ?? []).map { found in
            let box = found.boundingBox
            return CGRect(x: box.minX * size.width, y: (1 - box.maxY) * size.height, width: box.width * size.width, height: box.height * size.height)
        }
        return seen + drawn(window.layer, window.layer)
    }

    private static func drawn(_ layer: CALayer, _ root: CALayer) -> [CGRect] {
        guard !layer.isHidden, layer.opacity > 0.01 else { return [] }
        let kind = String(describing: type(of: layer))
        let pictured = layer.contents != nil && layer.contentsCenter == CGRect(x: 0, y: 0, width: 1, height: 1)
        let painted = pictured || layer is CATextLayer || layer is CAMetalLayer || kind.contains("Drawing")
        let own = painted ? [layer.convert(layer.bounds, to: root)] : []
        return own + (layer.sublayers ?? []).flatMap { drawn($0, root) }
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
