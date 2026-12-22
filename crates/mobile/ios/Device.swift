import LocalAuthentication
import ImageIO
import PhotosUI
import SwiftUI
import UIKit
import UniformTypeIdentifiers

@MainActor enum Owner {
    static func confirm(_ reason: String = "プロファイルのロック", _ fail: (String) -> Void) async -> Bool {
        let context = LAContext()
        guard context.canEvaluatePolicy(.deviceOwnerAuthentication, error: nil) else {
            fail("端末に画面ロックが設定されていません")
            return false
        }
        return (try? await context.evaluatePolicy(.deviceOwnerAuthentication, localizedReason: reason)) ?? false
    }
}

@MainActor enum Share {
    static func open(_ m: Mobile, _ file: URL, _ done: @escaping (Bool) -> Void) {
        let page = UIActivityViewController(activityItems: [file], applicationActivities: nil)
        page.completionWithItemsHandler = { _, kept, _, _ in done(kept) }
        m.present(page)
    }
}

@MainActor final class Picker: NSObject, UIDocumentPickerDelegate, PHPickerViewControllerDelegate, UIAdaptivePresentationControllerDelegate {
    private static var kept: [Picker] = []
    private var files: ([URL]) -> Void = { _ in }
    private var photo: (NSItemProvider) -> Void = { _ in }

    static func files(_ m: Mobile, _ types: [UTType] = [.item], many: Bool = false, folder: Bool = false, _ done: @escaping ([URL]) -> Void) {
        let keeper = Picker()
        keeper.files = done
        let page = UIDocumentPickerViewController(forOpeningContentTypes: folder ? [.folder] : types, asCopy: !folder)
        page.allowsMultipleSelection = many
        page.delegate = keeper
        page.presentationController?.delegate = keeper
        kept.append(keeper)
        m.present(page)
    }

    static func photo(_ m: Mobile, _ done: @escaping (Data, String) -> Void) {
        let keeper = Picker()
        keeper.photo = { item in
            let name = item.suggestedName ?? "画像"
            _ = item.loadDataRepresentation(forTypeIdentifier: UTType.image.identifier) { data, _ in
                Task { @MainActor in if let data { done(data, name) } else { m.fail("画像を開けませんでした") } }
            }
        }
        var setup = PHPickerConfiguration()
        setup.filter = .images
        let page = PHPickerViewController(configuration: setup)
        page.delegate = keeper
        page.presentationController?.delegate = keeper
        kept.append(keeper)
        m.present(page)
    }

    private func leave() { Picker.kept.removeAll { $0 === self } }

    func documentPicker(_ controller: UIDocumentPickerViewController, didPickDocumentsAt urls: [URL]) {
        files(urls)
        leave()
    }

    func documentPickerWasCancelled(_ controller: UIDocumentPickerViewController) { leave() }

    func presentationControllerDidDismiss(_ controller: UIPresentationController) { leave() }

    func picker(_ picker: PHPickerViewController, didFinishPicking results: [PHPickerResult]) {
        picker.dismiss(animated: true)
        if let item = results.first?.itemProvider { photo(item) }
        leave()
    }
}

enum Shrink {
    static func image(_ data: Data, _ most: CGFloat) -> UIImage? {
        guard let source = CGImageSourceCreateWithData(data as CFData, nil) else { return nil }
        let options: [CFString: Any] = [
            kCGImageSourceCreateThumbnailFromImageAlways: true, kCGImageSourceCreateThumbnailWithTransform: true,
            kCGImageSourceShouldCacheImmediately: true, kCGImageSourceThumbnailMaxPixelSize: most,
        ]
        return CGImageSourceCreateThumbnailAtIndex(source, 0, options as CFDictionary).map { UIImage(cgImage: $0) }
    }
}
