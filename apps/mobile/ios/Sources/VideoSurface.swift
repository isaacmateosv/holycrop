import AVFoundation
import SwiftUI

/// Shows pictures as they arrive, on whichever view currently displays this surface. The layout
/// swaps views when the phone turns; the newest one takes over and starts with the last picture.
final class VideoSurface: @unchecked Sendable {
    private let lock = NSLock()
    private var layer: AVSampleBufferDisplayLayer?
    private var last: CVPixelBuffer?

    func attach(_ new: AVSampleBufferDisplayLayer) {
        lock.lock()
        defer { lock.unlock() }
        layer = new
        if let last { enqueue(last) }
    }

    func show(_ picture: CVPixelBuffer) {
        lock.lock()
        defer { lock.unlock() }
        last = picture
        enqueue(picture)
    }

    func clear() {
        lock.lock()
        defer { lock.unlock() }
        last = nil
        layer?.sampleBufferRenderer.flush(removingDisplayedImage: true)
    }

    private func enqueue(_ picture: CVPixelBuffer) {
        guard let renderer = layer?.sampleBufferRenderer else { return }
        var format: CMVideoFormatDescription?
        CMVideoFormatDescriptionCreateForImageBuffer(
            allocator: nil, imageBuffer: picture, formatDescriptionOut: &format)
        guard let format else { return }
        var timing = CMSampleTimingInfo(
            duration: .invalid, presentationTimeStamp: .invalid, decodeTimeStamp: .invalid)
        var sample: CMSampleBuffer?
        CMSampleBufferCreateReadyWithImageBuffer(
            allocator: nil, imageBuffer: picture, formatDescription: format,
            sampleTiming: &timing, sampleBufferOut: &sample)
        guard let sample else { return }
        if let attachments = CMSampleBufferGetSampleAttachmentsArray(
            sample, createIfNecessary: true) as? [NSMutableDictionary]
        {
            attachments.first?[kCMSampleAttachmentKey_DisplayImmediately] = true
        }
        // The system stops the layer in the background; start again with this picture.
        if renderer.status == .failed || renderer.requiresFlushToResumeDecoding {
            renderer.flush()
        }
        if renderer.isReadyForMoreMediaData {
            renderer.enqueue(sample)
        }
    }
}

struct VideoSurfaceView: UIViewRepresentable {
    let surface: VideoSurface

    final class Host: UIView {
        override class var layerClass: AnyClass { AVSampleBufferDisplayLayer.self }
    }

    func makeUIView(context: Context) -> Host {
        let host = Host()
        host.isUserInteractionEnabled = false
        if let layer = host.layer as? AVSampleBufferDisplayLayer {
            layer.videoGravity = .resizeAspect
            surface.attach(layer)
        }
        return host
    }

    func updateUIView(_ host: Host, context: Context) {}
}
