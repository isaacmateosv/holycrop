import AVFoundation
import SwiftUI

/// A layer that shows pictures as they arrive.
final class VideoSurface: @unchecked Sendable {
    let layer = AVSampleBufferDisplayLayer()

    init() {
        layer.videoGravity = .resizeAspect
    }

    func show(_ picture: CVPixelBuffer) {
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
        let renderer = layer.sampleBufferRenderer
        // The system stops the layer in the background; start again with this picture.
        if renderer.status == .failed || renderer.requiresFlushToResumeDecoding {
            renderer.flush()
        }
        if renderer.isReadyForMoreMediaData {
            renderer.enqueue(sample)
        }
    }

    func clear() {
        layer.sampleBufferRenderer.flush(removingDisplayedImage: true)
    }
}

struct VideoSurfaceView: UIViewRepresentable {
    let surface: VideoSurface

    final class Host: UIView {
        var video: CALayer? {
            didSet {
                oldValue?.removeFromSuperlayer()
                if let video { layer.addSublayer(video) }
            }
        }

        override func layoutSubviews() {
            super.layoutSubviews()
            CATransaction.begin()
            CATransaction.setDisableActions(true)
            video?.frame = bounds
            CATransaction.commit()
        }
    }

    func makeUIView(context: Context) -> Host {
        let host = Host()
        host.isUserInteractionEnabled = false
        host.video = surface.layer
        return host
    }

    func updateUIView(_ host: Host, context: Context) {
        // The layer moves with the layout when the phone turns.
        if surface.layer.superlayer !== host.layer {
            host.video = surface.layer
            host.setNeedsLayout()
        }
    }
}
