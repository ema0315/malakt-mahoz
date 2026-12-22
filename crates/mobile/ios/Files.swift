import QuickLook
import UIKit

@MainActor final class Files: NSObject, QLPreviewControllerDataSource, @preconcurrency QLPreviewControllerDelegate {
    private static var kept: [Files] = []
    private let url: URL
    private let closed: () -> Void

    private init(_ url: URL, _ closed: @escaping () -> Void) {
        self.url = url
        self.closed = closed
    }

    static func open(_ m: Mobile, _ url: URL, _ closed: @escaping () -> Void) {
        let keeper = Files(url, closed)
        let page = QLPreviewController()
        page.dataSource = keeper
        page.delegate = keeper
        kept.append(keeper)
        m.present(page)
    }

    func numberOfPreviewItems(in controller: QLPreviewController) -> Int { 1 }

    func previewController(_ controller: QLPreviewController, previewItemAt index: Int) -> QLPreviewItem { url as NSURL }

    func previewControllerDidDismiss(_ controller: QLPreviewController) {
        closed()
        Files.kept.removeAll { $0 === self }
    }
}
