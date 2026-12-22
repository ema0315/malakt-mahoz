import SwiftUI
import UIKit

private let moving: Set<String> = ["sparkle", "float", "spin", "fall"]

struct Scene: View {
    let look: Record

    init(_ look: Record) { self.look = look }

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
        else if moving.contains(kind) { if !Look.still && !colors.isEmpty { Motes(kind: kind, layer: layer, colors: colors) } }
        else if !colors.isEmpty {
            Canvas { context, size in paint(kind, colors, context, size) }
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

    @ViewBuilder private func shown(_ picture: UIImage) -> some View {
        switch layer.text("fit") {
        case "contain": Image(uiImage: picture).resizable().aspectRatio(contentMode: .fit).frame(maxWidth: .infinity, maxHeight: .infinity)
        case "fill": Image(uiImage: picture).resizable()
        case "none": Color.clear.overlay(Image(uiImage: picture)).clipped()
        default: Filled(picture: picture)
        }
    }
}

private struct Mote {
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

private struct Motes: View {
    let kind: String
    let colors: [Color]
    private let shape: String
    private let motes: [Mote]
    @State private var start = Date()

    init(kind: String, layer: Record, colors: [Color]) {
        self.kind = kind
        self.colors = colors
        shape = layer.text("shape")
        motes = layer.rows("motes").map(Mote.init)
    }

    var body: some View {
        let drawing = Art.drawing(shape)
        TimelineView(.animation(minimumInterval: 0.05, paused: false)) { now in
            let time = now.date.timeIntervalSince(start)
            Canvas { context, size in
                guard let drawing else { return }
                for (index, mote) in motes.enumerated() { paint(mote, colors[index % colors.count], drawing, time, context, size) }
            }
        }
    }

    private func paint(_ mote: Mote, _ color: Color, _ drawing: Drawing, _ time: Double, _ context: GraphicsContext, _ size: CGSize) {
        let still = mote.period == 0
        let turns = still ? 0 : time / abs(mote.period)
        let swing = still ? (kind == "sparkle" ? 1 : 0) : (1 - cos(Double.pi * turns)) / 2
        let part = turns.truncatingRemainder(dividingBy: 1)
        var alpha = mote.alpha
        var grow = 1.0
        var turn = mote.turn
        var far = 0.0
        switch kind {
        case "sparkle":
            alpha *= 0.1 + 0.9 * swing
            grow = 0.25 + 0.75 * swing
        case "float": far = swing
        case "spin":
            grow = 1.8
            turn += 2 * Double.pi * part * (mote.period < 0 ? -1 : 1)
        default: far = part * Double(hypot(size.width, size.height) + mote.size)
        }
        var inner = context
        inner.translateBy(x: mote.x * size.width + mote.dx * CGFloat(far), y: mote.y * size.height + mote.dy * CGFloat(far))
        inner.rotate(by: .radians(turn))
        inner.scaleBy(x: CGFloat(grow), y: CGFloat(grow))
        inner.translateBy(x: -mote.size / 2, y: -mote.size / 2)
        drawing.stamp(inner, mote.size, color.opacity(min(1, max(0, alpha))))
    }
}

extension Drawing {
    func stamp(_ context: GraphicsContext, _ size: CGFloat, _ color: Color) {
        var inner = context
        inner.scaleBy(x: size / box, y: size / box)
        for line in outlines {
            let path = Path(line.path)
            if line.fill { inner.fill(path, with: .color(color)) }
            if line.stroke > 0 { inner.stroke(path, with: .color(color), style: StrokeStyle(lineWidth: line.stroke, lineCap: .round, lineJoin: .round)) }
        }
    }
}
