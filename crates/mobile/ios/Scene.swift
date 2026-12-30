import SwiftUI
import UIKit

private let moving: Set<String> = ["sparkle", "float", "spin", "fall"]

struct Scene: View, Equatable {
    let look: Record
    private let mark: String?

    init(_ look: Record, mark: String? = nil) {
        self.look = look
        self.mark = mark
    }

    nonisolated static func == (a: Scene, b: Scene) -> Bool { a.mark != nil && a.mark == b.mark }

    var body: some View {
        let layers = look.rows("layers")
        ZStack {
            ForEach(Array(layers.indices), id: \.self) { index in Painted(layer: layers[index]) }
        }
        .clipped()
        .allowsHitTesting(false)
        .accessibilityHidden(true)
    }
}

private func toward(_ angle: Double, _ stops: [(Double, Color)], _ size: CGSize) -> GraphicsContext.Shading {
    let turn = angle * Double.pi / 180
    let x = CGFloat(sin(turn))
    let y = CGFloat(-cos(turn))
    let half = (abs(size.width * x) + abs(size.height * y)) / 2
    let middle = CGPoint(x: size.width / 2, y: size.height / 2)
    let gradient = Gradient(stops: stops.map { Gradient.Stop(color: $0.1, location: CGFloat($0.0)) })
    return .linearGradient(
        gradient, startPoint: CGPoint(x: middle.x - x * half, y: middle.y - y * half), endPoint: CGPoint(x: middle.x + x * half, y: middle.y + y * half)
    )
}

private func even(_ colors: [Color], _ alpha: Double) -> [(Double, Color)] {
    let last = Double(max(colors.count - 1, 1))
    return colors.enumerated().map { (Double($0.offset) / last, $0.element.opacity(alpha)) }
}

private struct Painted: View {
    let layer: Record
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        let kind = layer.text("kind")
        let colors = layer.strings("colors").map { hue($0, C.foreground) }
        if kind == "image" { Photo(layer: layer) }
        else if kind == "veil" { C.background.opacity(layer.num(Look.dark ? "dark" : "light")) }
        else if moving.contains(kind) { if !Look.still && !colors.isEmpty { Motes(kind: kind, layer: layer, colors: colors) } }
        else if !colors.isEmpty {
            Canvas { context, size in paint(kind, colors, context, size) }.background(Bare())
        }
    }

    private func blend(_ colors: [Color], _ alpha: Double, _ context: GraphicsContext, _ size: CGSize) {
        let whole = Path(CGRect(origin: .zero, size: size))
        if colors.count == 1 { context.fill(whole, with: .color(colors[0].opacity(alpha))) }
        else { context.fill(whole, with: toward(180, even(colors, alpha), size)) }
    }

    private func paint(_ kind: String, _ colors: [Color], _ context: GraphicsContext, _ size: CGSize) {
        let alpha = layer.num("alpha", 1)
        let whole = Path(CGRect(origin: .zero, size: size))
        switch kind {
        case "tint": blend(colors, alpha, context, size)
        case "fade":
            let stops = colors.count == 1 ? [(0, colors[0].opacity(alpha)), (0.7, colors[0].opacity(0))] : even(colors, alpha)
            context.fill(whole, with: toward(layer.num("angle"), stops, size))
        case "lines":
            blend(colors.count > 1 ? Array(colors.dropFirst()) : colors, layer.num("base"), context, size)
            let wide = CGFloat(layer.num("width"))
            let step = wide + CGFloat(layer.num("gap"))
            guard step > 0 else { return }
            var path = Path()
            var x = -size.height
            while x < size.width {
                path.move(to: CGPoint(x: x, y: size.height))
                path.addLine(to: CGPoint(x: x + size.height, y: 0))
                x += step
            }
            context.stroke(path, with: .color(colors[0].opacity(alpha)), lineWidth: wide * 0.7071)
        default: break
        }
    }
}

private struct Photo: View {
    let layer: Record
    @State private var picture: UIImage?
    @Environment(\.look) private var look

    var body: some View {
        let _ = look
        ZStack {
            if let picture { shown(picture).opacity(layer.num("alpha", 1)) }
            C.background.opacity(layer.num("veil"))
        }
        .task(id: layer.text("bitmap").hashValue) {
            picture = Data(base64Encoded: layer.text("bitmap")).flatMap { UIImage(data: $0) }
        }
    }

    @ViewBuilder private func shown(_ raw: UIImage) -> some View {
        let picture = Scenery.wall(raw, own: true)
        switch layer.text("fit") {
        case "contain": Image(uiImage: picture).resizable().aspectRatio(contentMode: .fit).frame(maxWidth: .infinity, maxHeight: .infinity)
        case "fill": Image(uiImage: picture).resizable()
        case "none": Color.clear.overlay(Image(uiImage: picture)).clipped()
        default: Filled(picture: picture)
        }
    }
}

private struct Mote: Equatable {
    let x: CGFloat
    let y: CGFloat
    let size: CGFloat
    let period: Double
    let alpha: Double
    let turn: Double
    let dx: CGFloat
    let dy: CGFloat

    init(_ row: Record) {
        x = CGFloat(row.num("x"))
        y = CGFloat(row.num("y"))
        size = CGFloat(row.num("size"))
        period = row.num("period")
        alpha = row.num("alpha")
        turn = row.num("turn")
        dx = CGFloat(row.num("dx"))
        dy = CGFloat(row.num("dy"))
    }
}

private struct Motes: UIViewRepresentable {
    let kind: String
    let colors: [Color]
    private let shape: String
    private let motes: [Mote]
    private let turn = Art.turn

    init(kind: String, layer: Record, colors: [Color]) {
        self.kind = kind
        self.colors = colors
        shape = layer.text("shape")
        motes = layer.rows("motes").map(Mote.init)
    }

    func makeUIView(context: Context) -> MotesView { MotesView() }

    func updateUIView(_ view: MotesView, context: Context) { view.show(kind, shape, colors.map { UIColor($0) }, motes, turn) }

    func sizeThatFits(_ proposal: ProposedViewSize, uiView: MotesView, context: Context) -> CGSize? {
        CGSize(width: proposal.width ?? 1, height: proposal.height ?? 1)
    }
}

final class MotesView: UIView {
    static let pace: Float = 20
    private var kind = ""
    private var shape = ""
    private var colors: [UIColor] = []
    private var motes: [Mote] = []
    private var turn = 0
    private var room = CGSize.zero

    override init(frame: CGRect) {
        super.init(frame: frame)
        isUserInteractionEnabled = false
        clipsToBounds = true
    }

    required init?(coder: NSCoder) { nil }

    fileprivate func show(_ kind: String, _ shape: String, _ colors: [UIColor], _ motes: [Mote], _ turn: Int) {
        guard (kind, shape) != (self.kind, self.shape) || colors != self.colors || motes != self.motes || turn != self.turn else { return }
        (self.kind, self.shape, self.colors, self.motes, self.turn) = (kind, shape, colors, motes, turn)
        room = .zero
        setNeedsLayout()
    }

    override func layoutSubviews() {
        super.layoutSubviews()
        guard room != bounds.size, bounds.width > 0, bounds.height > 0 else { return }
        room = bounds.size
        layer.sublayers?.forEach { $0.removeFromSuperlayer() }
        guard let drawing = Art.drawing(shape), !colors.isEmpty else { return }
        for (index, mote) in motes.enumerated() where mote.size > 0 { layer.addSublayer(piece(mote, drawing, colors[index % colors.count])) }
    }

    private func piece(_ mote: Mote, _ drawing: Drawing, _ color: UIColor) -> CALayer {
        let still = mote.period == 0
        let grown: CGFloat = kind == "spin" ? 1.8 : 1
        let side = mote.size * grown
        let made = CALayer()
        made.contents = MotesView.picture(drawing, min(side, 480), color).cgImage
        made.bounds = CGRect(x: 0, y: 0, width: side, height: side)
        made.position = CGPoint(x: mote.x * room.width, y: mote.y * room.height)
        made.opacity = Float(min(1, max(0, mote.alpha)))
        made.transform = CATransform3DMakeRotation(CGFloat(mote.turn), 0, 0, 1)
        guard !still else { return made }
        let time = abs(mote.period)
        func slid(_ far: CGFloat) -> CGPoint { CGPoint(x: made.position.x + mote.dx * far, y: made.position.y + mote.dy * far) }
        switch kind {
        case "sparkle":
            swing(made, "opacity", made.opacity * 0.1, made.opacity, time)
            swing(made, "transform.scale", 0.25, 1, time)
        case "float": swing(made, "position", made.position, slid(1), time)
        case "spin": pass(made, "transform.rotation.z", mote.turn, mote.turn + (mote.period < 0 ? -2 : 2) * Double.pi, time)
        default: pass(made, "position", made.position, slid(hypot(room.width, room.height) + mote.size), time)
        }
        return made
    }

    private func swing(_ piece: CALayer, _ path: String, _ from: Any, _ to: Any, _ time: Double) {
        let move = moved(path, from, to, time)
        move.autoreverses = true
        move.timingFunction = CAMediaTimingFunction(controlPoints: 0.37, 0, 0.63, 1)
        piece.add(move, forKey: path)
    }

    private func pass(_ piece: CALayer, _ path: String, _ from: Any, _ to: Any, _ time: Double) {
        piece.add(moved(path, from, to, time), forKey: path)
    }

    private func moved(_ path: String, _ from: Any, _ to: Any, _ time: Double) -> CABasicAnimation {
        let move = CABasicAnimation(keyPath: path)
        move.fromValue = from
        move.toValue = to
        move.duration = time
        move.repeatCount = .infinity
        move.isRemovedOnCompletion = false
        move.timingFunction = CAMediaTimingFunction(name: .linear)
        move.preferredFrameRateRange = CAFrameRateRange(minimum: 10, maximum: MotesView.pace, preferred: MotesView.pace)
        return move
    }

    private static func picture(_ drawing: Drawing, _ side: CGFloat, _ color: UIColor) -> UIImage {
        UIGraphicsImageRenderer(size: CGSize(width: side, height: side)).image { drawing.paint($0.cgContext, side, color.cgColor) }
    }
}
