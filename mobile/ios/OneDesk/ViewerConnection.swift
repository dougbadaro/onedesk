import CoreGraphics
import Foundation

final class ViewerConnection: @unchecked Sendable {
    private let lock = NSLock()
    private var viewer: OpaquePointer?
    private var cancelled = false
    private let receiveFrame: @Sendable (CGImage, Int32) -> Void
    private let finish: @Sendable (String) -> Void

    init(receiveFrame: @escaping @Sendable (CGImage, Int32) -> Void,
         finish: @escaping @Sendable (String) -> Void) {
        self.receiveFrame = receiveFrame
        self.finish = finish
    }

    func start(invite: String, saved: Bool) {
        DispatchQueue.global(qos: .userInitiated).async {
            self.run(invite: invite, saved: saved)
        }
    }

    func cancel() {
        lock.lock()
        cancelled = true
        if let viewer { onedesk_viewer_interrupt(viewer) }
        lock.unlock()
    }

    private func run(invite: String, saved: Bool) {
        var error = [CChar](repeating: 0, count: 1024)
        let capacity = error.count
        guard let opened = invite.withCString({
            onedesk_viewer_open($0, saved, &error, capacity)
        }) else {
            finish(Self.message(error))
            return
        }

        defer {
            lock.lock()
            viewer = nil
            lock.unlock()
            onedesk_viewer_close(opened)
        }
        lock.lock()
        if cancelled {
            lock.unlock()
            return
        }
        viewer = opened
        lock.unlock()

        let context = Unmanaged.passUnretained(self).toOpaque()
        while autoreleasepool(invoking: {
            onedesk_viewer_receive(opened, context, { context, pixels, width, height, route in
                guard let context, let pixels else { return }
                let connection = Unmanaged<ViewerConnection>.fromOpaque(context).takeUnretainedValue()
                connection.draw(pixels, width: Int(width), height: Int(height), route: route)
            }, &error, capacity)
        }) {}
        finish(Self.message(error))
    }

    private func draw(_ pixels: UnsafePointer<UInt32>, width: Int, height: Int, route: Int32) {
        let stride = width * MemoryLayout<UInt32>.stride
        let bytes = Data(bytes: pixels, count: stride * height)
        guard let provider = CGDataProvider(data: bytes as CFData),
              let image = CGImage(
                width: width, height: height, bitsPerComponent: 8, bitsPerPixel: 32,
                bytesPerRow: stride, space: CGColorSpaceCreateDeviceRGB(),
                bitmapInfo: [.byteOrder32Little,
                             CGBitmapInfo(rawValue: CGImageAlphaInfo.noneSkipFirst.rawValue)],
                provider: provider, decode: nil, shouldInterpolate: true, intent: .defaultIntent
              ) else { return }
        receiveFrame(image, route)
    }

    private static func message(_ error: [CChar]) -> String {
        let detail = String(decoding: error.prefix { $0 != 0 }.map { UInt8(bitPattern: $0) }, as: UTF8.self)
        return detail.isEmpty ? "A conexão foi encerrada." : detail
    }
}
