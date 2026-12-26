import AVFoundation
import SwiftUI
import UIKit

struct CodeScanner: View {
    let found: (String) -> Void
    @State private var allowed = AVCaptureDevice.authorizationStatus(for: .video) == .authorized
    @State private var fault = ""
    @Environment(\.look) private var look

    init(found: @escaping (String) -> Void) { self.found = found }

    var body: some View {
        let _ = look
        Rectangle().fill(Look.solid ? hex("1b1d22") : C.inner).aspectRatio(1, contentMode: .fit)
            .overlay { inside }
            .clipShape(RoundedRectangle(cornerRadius: Round.lg, style: .circular))
            .accessibilityElement(children: .contain)
            .accessibilityIdentifier("scanner")
            .task { await prepare() }
            .onReceive(NotificationCenter.default.publisher(for: UIApplication.didBecomeActiveNotification)) { _ in
                allowed = AVCaptureDevice.authorizationStatus(for: .video) == .authorized
            }
    }

    private func prepare() async {
        guard AVCaptureDevice.default(for: .video) != nil else {
            fault = tr("カメラを使えません")
            return
        }
        if AVCaptureDevice.authorizationStatus(for: .video) == .notDetermined { allowed = await AVCaptureDevice.requestAccess(for: .video) }
    }

    @ViewBuilder private var inside: some View {
        if !fault.isEmpty { Txt(fault, color: Look.solid ? .white : C.foreground).padding(s(4)) }
        else if allowed {
            Camera(found: found) { fault = tr("カメラを使えません") }
            GeometryReader { room in
                RoundedRectangle(cornerRadius: s(5), style: .circular).strokeBorder(Color.white, lineWidth: 3)
                    .frame(width: room.size.width * 0.62, height: room.size.height * 0.62)
                    .position(x: room.size.width / 2, y: room.size.height / 2)
            }
            .allowsHitTesting(false)
        } else {
            Btn(tr("カメラを許可"), "camera", tag: "camera-allow") {
                if let place = URL(string: UIApplication.openSettingsURLString) { UIApplication.shared.open(place) }
            }
        }
    }
}

private struct Camera: UIViewRepresentable {
    let found: (String) -> Void
    let failed: () -> Void

    func makeCoordinator() -> Reader { Reader() }

    func makeUIView(context: Context) -> Film {
        let view = Film()
        if !context.coordinator.start(view.film) { DispatchQueue.main.async(execute: failed) }
        return view
    }

    func updateUIView(_ view: Film, context: Context) { context.coordinator.found = found }

    static func dismantleUIView(_ view: Film, coordinator: Reader) { coordinator.stop() }
}

private final class Film: UIView {
    let film = AVCaptureVideoPreviewLayer()

    override func layoutSubviews() {
        super.layoutSubviews()
        if film.superlayer == nil { layer.addSublayer(film) }
        film.frame = bounds
        guard let connection = film.connection, connection.isVideoOrientationSupported,
              let turn = window?.windowScene?.interfaceOrientation, let side = AVCaptureVideoOrientation(rawValue: turn.rawValue) else { return }
        connection.videoOrientation = side
    }
}

private final class Reader: NSObject, AVCaptureMetadataOutputObjectsDelegate {
    private let session = AVCaptureSession()
    private let queue = DispatchQueue(label: "app.malakt.mobile.camera")
    var found: (String) -> Void = { _ in }

    func start(_ film: AVCaptureVideoPreviewLayer) -> Bool {
        film.session = session
        film.videoGravity = .resizeAspectFill
        let output = AVCaptureMetadataOutput()
        guard let camera = AVCaptureDevice.default(for: .video), let input = try? AVCaptureDeviceInput(device: camera),
              session.canAddInput(input), session.canAddOutput(output) else { return false }
        session.addInput(input)
        session.addOutput(output)
        guard output.availableMetadataObjectTypes.contains(.qr) else { return false }
        output.setMetadataObjectsDelegate(self, queue: .main)
        output.metadataObjectTypes = [.qr]
        queue.async { [session] in session.startRunning() }
        return true
    }

    func stop() { queue.async { [session] in session.stopRunning() } }

    func metadataOutput(_ output: AVCaptureMetadataOutput, didOutput objects: [AVMetadataObject], from connection: AVCaptureConnection) {
        for object in objects {
            guard let text = (object as? AVMetadataMachineReadableCodeObject)?.stringValue, text.hasPrefix(linkCode) else { continue }
            found(text)
        }
    }
}
