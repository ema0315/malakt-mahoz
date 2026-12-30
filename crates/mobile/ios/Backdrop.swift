import CoreImage
import SwiftUI
import UIKit

private var clear: Double { 1 - Look.data.num("clear", 40) / 100 }

struct Backdrop: View {
    @Environment(\.look) private var look
    @State private var picture: UIImage?

    var body: some View {
        let _ = look
        let scene = Look.scene
        let blur = Look.data.num("blur", 30)
        ZStack {
            if !scene.isEmpty {
                if let picture = Scenery.kept(scene, Look.dark, blur) ?? picture { wall(picture, own: scene.hasPrefix(Scenery.own)) }
                C.background.opacity(clear * 0.45)
            }
        }
        .allowsHitTesting(false)
        .accessibilityHidden(true)
        .task(id: "\(scene)|\(Look.dark)|\(blur)") {
            let dark = Look.dark
            if let kept = Scenery.kept(scene, dark, blur) { picture = kept } else { picture = scene.isEmpty ? nil : await Scenery.soft(scene, dark, blur * 0.12) }
        }
    }

    private func wall(_ picture: UIImage, own: Bool) -> Filled {
        Filled(picture: Scenery.wall(picture, own: own), plain: !own)
    }
}

struct Filled: View {
    let picture: UIImage
    var plain = false

    var body: some View {
        GeometryReader { room in
            Image(uiImage: picture).resizable().aspectRatio(contentMode: .fill)
                .background { if plain { Bare() } }
                .frame(width: room.size.width, height: room.size.height).clipped()
        }
        .allowsHitTesting(false)
    }
}

enum Scenery {
    static let own = "file:"

    @MainActor private static var ready: (String, UIImage)?
    @MainActor private static let walls = NSHashTable<UIImage>.weakObjects()
    @MainActor private static let photos = NSHashTable<UIImage>.weakObjects()

    @MainActor static func wall(_ picture: UIImage, own: Bool) -> UIImage {
        (own ? photos : walls).add(picture)
        return picture
    }

    @MainActor static func shown() -> [CGImage] { (walls.allObjects + photos.allObjects).compactMap(\.cgImage) }

    @MainActor static func personal() -> [CGImage] { photos.allObjects.compactMap(\.cgImage) }

    static func file(_ scene: String) -> URL {
        let path = String(scene.dropFirst(own.count))
        return path.hasPrefix("/") ? URL(fileURLWithPath: path) : Folder.support.appendingPathComponent(path)
    }

    private static func key(_ scene: String, _ dark: Bool, _ blur: Double) -> String { "\(scene)|\(dark)|\(blur)" }

    @MainActor static func kept(_ scene: String, _ dark: Bool, _ blur: Double) -> UIImage? {
        ready?.0 == key(scene, dark, blur) ? ready?.1 : nil
    }

    @MainActor static func prepare(_ look: Record) async {
        let scene = look.text("scene")
        guard !scene.isEmpty else { return }
        let theme = look.text("theme")
        let dark = theme == "dark" || (theme != "light" && UIScreen.main.traitCollection.userInterfaceStyle == .dark)
        let blur = look.num("blur", 30)
        if let made = await soft(scene, dark, blur * 0.12) { ready = (key(scene, dark, blur), made) }
    }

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
