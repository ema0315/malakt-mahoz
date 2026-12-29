import ActivityKit
import SwiftUI
import UIKit
import WidgetKit

@main
struct BotWidgets: WidgetBundle {
    var body: some Widget { BotWidget() }
}

private func seed(_ size: CGFloat, bold: Bool = false) -> Font {
    .custom(bold ? "LINESeedJP-Bold" : "LINESeedJP-Regular", size: size)
}

private struct Look {
    let context: ActivityViewContext<BotActivity>

    var stale: Bool { context.isStale && context.state.phase.working }
    var label: String { stale ? context.attributes.stopped : context.state.label }
    var line: String { stale ? context.attributes.reopen : context.state.line }

    var symbol: String {
        if stale { return "pause.circle" }
        switch context.state.phase {
        case .running: return "arrow.triangle.2.circlepath"
        case .asking: return "questionmark"
        case .done: return "checkmark"
        case .failed: return "xmark"
        }
    }

    var color: Color {
        if stale { return .gray }
        switch context.state.phase {
        case .running: return .blue
        case .asking: return .orange
        case .done: return .green
        case .failed: return .red
        }
    }
}

private struct Face: View {
    let data: Data
    let size: CGFloat

    var body: some View {
        if let image = UIImage(data: data) {
            Image(uiImage: image).resizable().scaledToFill().frame(width: size, height: size).clipShape(Circle())
        }
    }
}

private struct Elapsed: View {
    let look: Look
    let size: CGFloat

    var body: some View {
        Group {
            if look.stale {
                Text(verbatim: "--:--")
            } else if look.context.state.phase.working {
                Text(timerInterval: look.context.state.since...look.context.state.since.addingTimeInterval(8 * 3600), countsDown: false)
                    .multilineTextAlignment(.trailing)
            } else {
                Text(verbatim: look.context.state.took)
            }
        }
        .font(.system(size: size, design: .monospaced))
        .frame(maxWidth: size * 4.6, alignment: .trailing)
    }
}

private struct Chip: View {
    let look: Look

    var body: some View {
        HStack(spacing: 5) {
            Image(systemName: look.symbol)
            Text(verbatim: look.label)
        }
        .font(seed(13, bold: true))
        .lineLimit(1)
        .foregroundStyle(look.color)
        .padding(.horizontal, 10)
        .padding(.vertical, 4)
        .background(look.color.opacity(0.18), in: Capsule())
    }
}

private struct Heading: View {
    let look: Look

    var body: some View {
        HStack(spacing: 8) {
            Face(data: look.context.attributes.face, size: 22)
            Text(verbatim: look.context.attributes.name).font(seed(15, bold: true)).lineLimit(1)
        }
    }
}

private struct Words: View {
    let look: Look

    var body: some View {
        Text(verbatim: look.line).font(seed(13)).lineLimit(1).contentTransition(.opacity)
    }
}

private struct Banner: View {
    let look: Look

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack {
                Heading(look: look)
                Spacer()
                if let icon = UIImage(named: "icon") {
                    Image(uiImage: icon).resizable().frame(width: 18, height: 18).clipShape(RoundedRectangle(cornerRadius: 5))
                }
            }
            HStack {
                Chip(look: look)
                Spacer()
                Elapsed(look: look, size: 28)
            }
            Words(look: look)
        }
        .padding(14)
    }
}

struct BotWidget: Widget {
    var body: some WidgetConfiguration {
        ActivityConfiguration(for: BotActivity.self) { context in
            Banner(look: Look(context: context))
        } dynamicIsland: { context in
            let look = Look(context: context)
            return DynamicIsland {
                DynamicIslandExpandedRegion(.leading) { Heading(look: look) }
                DynamicIslandExpandedRegion(.trailing) { Elapsed(look: look, size: 16) }
                DynamicIslandExpandedRegion(.bottom) {
                    HStack(spacing: 10) {
                        Chip(look: look)
                        Words(look: look)
                        Spacer()
                    }
                }
            } compactLeading: {
                HStack(spacing: 4) {
                    Image(systemName: look.symbol)
                    Text(verbatim: look.label).font(seed(12, bold: true))
                }
                .foregroundStyle(look.color)
            } compactTrailing: {
                Elapsed(look: look, size: 14)
            } minimal: {
                Image(systemName: look.symbol).foregroundStyle(look.color)
            }
        }
    }
}
