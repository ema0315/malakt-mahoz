import CoreImage
import SwiftUI
import UIKit

private var clear: Double { 1 - Look.data.num("clear", 40) / 100 }

func glass(_ color: Color) -> Color { Look.scene.isEmpty ? color : color.opacity(clear) }

struct Backdrop: View {
    @Environment(\.look) private var look
    @State private var picture: UIImage?

    var body: some View {
        let _ = look
        let scene = Look.scene
        let blur = Look.data.num("blur", 30)
        ZStack {
            if !scene.isEmpty {
                if let picture { Filled(picture: picture) }
                C.background.opacity(clear * 0.45)
            }
        }
        .allowsHitTesting(false)
        .accessibilityHidden(true)
        .task(id: "\(scene)|\(Look.dark)|\(blur)") {
            let dark = Look.dark
            picture = scene.isEmpty ? nil : await Scenery.soft(scene, dark, blur * 0.12)
        }
    }
}

struct Filled: View {
    let picture: UIImage

    var body: some View {
        GeometryReader { room in
            Image(uiImage: picture).resizable().aspectRatio(contentMode: .fill)
                .frame(width: room.size.width, height: room.size.height).clipped()
        }
        .allowsHitTesting(false)
    }
}

enum Scenery {
    static let own = "file:"

    static func file(_ scene: String) -> URL { Folder.support.appendingPathComponent(String(scene.dropFirst(own.count))) }

    static func read(_ scene: String, _ dark: Bool, _ most: CGFloat) -> UIImage? {
        let url = scene.hasPrefix(own) ? file(scene) : Bundle.main.url(forResource: "\(scene)-\(dark ? "dark" : "light")", withExtension: "jpg")
        guard let url, let data = try? Data(contentsOf: url) else { return nil }
        return Shrink.image(data, most)
    }

    static func picture(_ scene: String, _ dark: Bool, _ most: CGFloat) async -> UIImage? {
        await Task.detached(priority: .userInitiated) { read(scene, dark, most) }.value
    }

    static func soft(_ scene: String, _ dark: Bool, _ sigma: Double) async -> UIImage? {
        await Task.detached(priority: .userInitiated) { () -> UIImage? in
            guard let image = read(scene, dark, 960).map({ fit($0, 480) }) else { return nil }
            guard sigma >= 0.5, let source = image.cgImage else { return image }
            let input = CIImage(cgImage: source)
            let blurred = input.clampedToExtent().applyingGaussianBlur(sigma: sigma).cropped(to: input.extent)
            guard let made = CIContext().createCGImage(blurred, from: input.extent) else { return image }
            return UIImage(cgImage: made)
        }.value
    }

    private static func fit(_ image: UIImage, _ width: CGFloat) -> UIImage {
        let wide = min(width, image.size.width)
        let size = CGSize(width: wide, height: max(1, (image.size.height * wide / image.size.width).rounded()))
        let format = UIGraphicsImageRendererFormat()
        format.scale = 1
        format.opaque = true
        return UIGraphicsImageRenderer(size: size, format: format).image { _ in image.draw(in: CGRect(origin: .zero, size: size)) }
    }
}

struct EdgePan: UIViewRepresentable {
    var edge: UIRectEdge = .left
    var enabled = true
    var drag: (CGFloat) -> Void = { _ in }
    let release: (CGFloat, CGFloat) -> Void

    func makeUIView(context: Context) -> EdgeView { EdgeView() }

    func updateUIView(_ view: EdgeView, context: Context) {
        view.edge = edge
        view.enabled = enabled
        view.drag = drag
        view.release = release
        view.arrange()
    }
}

final class EdgeView: UIView, UIGestureRecognizerDelegate {
    var edge: UIRectEdge = .left
    var enabled = true
    var drag: (CGFloat) -> Void = { _ in }
    var release: (CGFloat, CGFloat) -> Void = { _, _ in }
    private var pan: UIScreenEdgePanGestureRecognizer?

    override init(frame: CGRect) {
        super.init(frame: frame)
        isUserInteractionEnabled = false
    }

    required init?(coder: NSCoder) { nil }

    override func willMove(toWindow next: UIWindow?) {
        super.willMove(toWindow: next)
        if let pan { pan.view?.removeGestureRecognizer(pan) }
        pan = nil
        guard let next else { return }
        let made = UIScreenEdgePanGestureRecognizer(target: self, action: #selector(moved))
        made.edges = edge
        made.delegate = self
        next.addGestureRecognizer(made)
        pan = made
        arrange()
    }

    func arrange() { pan?.isEnabled = enabled }

    @objc private func moved(_ pan: UIScreenEdgePanGestureRecognizer) {
        let across = pan.translation(in: pan.view).x
        switch pan.state {
        case .changed: drag(across)
        case .ended: release(across, pan.velocity(in: pan.view).x)
        case .cancelled, .failed: release(0, 0)
        default: break
        }
    }

    func gestureRecognizer(_ first: UIGestureRecognizer, shouldBeRequiredToFailBy other: UIGestureRecognizer) -> Bool {
        other is UIPanGestureRecognizer
    }
}

private struct NavigationGlass: ViewModifier {
    let color: Color
    let radius: CGFloat
    @Environment(\.accessibilityReduceTransparency) private var solid

    func body(content: Content) -> some View {
        let shape = RoundedRectangle(cornerRadius: radius, style: .continuous)
        if solid {
            content.background(color, in: shape).clipShape(shape)
        } else if #available(iOS 26.0, *) {
            content.clipShape(shape).glassEffect(.regular, in: shape)
        } else {
            content.background(.regularMaterial, in: shape).clipShape(shape)
        }
    }
}

extension View {
    func navigationGlass(_ color: Color, radius: CGFloat) -> some View {
        modifier(NavigationGlass(color: color, radius: radius))
    }
}
