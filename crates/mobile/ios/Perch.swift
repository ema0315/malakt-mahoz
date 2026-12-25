import SwiftUI
import UIKit

struct Held: Equatable {
    let row: Int
    let below: CGFloat
}

@MainActor final class Perch: ObservableObject {
    @Published private(set) var away = false
    private(set) var held: Held?
    private var rows: [Int: Anchor] = [:]
    private weak var page: UIScrollView?
    private var watch: NSKeyValueObservation?
    private var rest: Task<Void, Never>?
    private(set) var lifts = 0
    private var last = CGPoint.zero
    private var high: CGFloat = 0
    private var chat = ""
    private var key = ""
    private var prefs: UserDefaults?

    func open(_ chat: String, _ key: String, _ prefs: UserDefaults) -> Bool {
        guard chat != self.chat else { return false }
        rest?.cancel()
        self.chat = chat
        self.key = key
        self.prefs = prefs
        let kept = (prefs.string(forKey: key) ?? "").split(separator: ".").compactMap { Int($0) }
        held = kept.count == 2 ? Held(row: kept[0], below: CGFloat(kept[1])) : nil
        return true
    }

    func end() { held = nil }

    var unmoved: Bool { page.map { $0.contentOffset.y <= 1 - $0.adjustedContentInset.top } ?? false }

    func recheck() { if away { moved() } }

    func leave() {
        chat = ""
        key = ""
        held = nil
        if away { away = false }
    }

    func anchor(_ at: Int) -> Anchor {
        if let kept = rows[at] { return kept }
        let made = Anchor()
        rows[at] = made
        return made
    }

    func find(_ view: UIView) {
        var above = view.superview
        while let now = above, !(now is UIScrollView) { above = now.superview }
        guard let found = above as? UIScrollView, found !== page else { return }
        page = found
        last = found.contentOffset
        high = found.contentSize.height
        watch = found.observe(\.contentOffset) { [weak self] _, _ in
            MainActor.assumeIsolated {
                self?.lifted()
                self?.moved()
            }
        }
    }

    private func top(_ page: UIScrollView) -> CGFloat {
        page.convert(page.bounds, to: nil).minY + page.adjustedContentInset.top
    }

    private func onPage(_ at: Int) -> CGRect? {
        guard let view = rows[at]?.view, view.window != nil else { return nil }
        return view.convert(view.bounds, to: nil)
    }

    func sees(_ at: Int) -> Bool { onPage(at) != nil }

    func place(_ kept: Held) {
        guard let page, let rect = onPage(kept.row) else { return }
        let move = rect.minY + kept.below - top(page)
        if abs(move) > 0.5 { page.contentOffset.y += move }
    }

    private func left(_ page: UIScrollView) -> CGFloat {
        page.contentSize.height + page.adjustedContentInset.bottom - page.bounds.height - page.contentOffset.y
    }

    private func lifted() {
        guard let page else { return }
        if page.contentSize.height == high, page.contentOffset.y < last.y - 1, left(page) > s(6) { lifts += 1 }
        last = page.contentOffset
        high = page.contentSize.height
    }

    private func moved() {
        rest?.cancel()
        rest = Task { [weak self] in
            try? await Task.sleep(nanoseconds: 300_000_000)
            guard !Task.isCancelled else { return }
            self?.rested()
        }
    }

    private func rested() {
        guard let page, page.window != nil, !key.isEmpty else { return }
        let next = left(page) > s(6)
        if away != next { away = next }
        guard next else {
            held = nil
            prefs?.removeObject(forKey: key)
            return
        }
        let edge = top(page)
        let seen = rows.keys.sorted().first { (onPage($0)?.maxY ?? 0) > edge }
        guard let seen, let rect = onPage(seen) else { return }
        prefs?.set("\(seen).\(Int(max(0, edge - rect.minY)))", forKey: key)
    }
}

struct PerchRow: View {
    let spot: Perch
    let at: Int

    var body: some View { Pin(anchor: spot.anchor(at)) }
}

struct PerchFinder: UIViewRepresentable {
    let spot: Perch

    func makeUIView(context: Context) -> UIView { Finder(spot) }
    func updateUIView(_ view: UIView, context: Context) {}

    private final class Finder: UIView {
        private let spot: Perch

        init(_ spot: Perch) {
            self.spot = spot
            super.init(frame: .zero)
            isUserInteractionEnabled = false
        }

        required init?(coder: NSCoder) { nil }

        override func didMoveToWindow() {
            super.didMoveToWindow()
            if window != nil { spot.find(self) }
        }
    }
}
