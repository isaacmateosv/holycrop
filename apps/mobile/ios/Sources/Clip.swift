import AVFoundation
import CoreTransferable
import QuartzCore
import UniformTypeIdentifiers

/// A video picked from the photo library, copied to a temporary file.
struct PickedVideo: Transferable {
    let url: URL

    static var transferRepresentation: some TransferRepresentation {
        FileRepresentation(importedContentType: .movie) { received in
            let copy = FileManager.default.temporaryDirectory
                .appendingPathComponent("import-\(UUID().uuidString)")
                .appendingPathExtension(received.file.pathExtension)
            try FileManager.default.copyItem(at: received.file, to: copy)
            return PickedVideo(url: copy)
        }
    }
}

struct NoVideoTrack: Error {}

/// Turns pictures upright and maps HDR to standard colours.
private func uprightComposition(for asset: AVAsset) async throws -> AVMutableVideoComposition {
    guard try await !asset.loadTracks(withMediaType: .video).isEmpty else { throw NoVideoTrack() }
    let composition = try await AVMutableVideoComposition.videoComposition(
        withPropertiesOf: asset)
    composition.colorPrimaries = AVVideoColorPrimaries_ITU_R_709_2
    composition.colorTransferFunction = AVVideoTransferFunction_ITU_R_709_2
    composition.colorYCbCrMatrix = AVVideoYCbCrMatrix_ITU_R_709_2
    return composition
}

private let pictureSettings: [String: Any] = [
    kCVPixelBufferPixelFormatTypeKey as String: kCVPixelFormatType_32BGRA,
    kCVPixelBufferMetalCompatibilityKey as String: true,
]

/// Plays a clip in a loop and hands out its pictures.
@MainActor
final class ClipPlayer {
    /// Runs on `queue`.
    var onVideo: ((CVPixelBuffer, CMTime) -> Void)?

    private let queue: DispatchQueue
    private let player: AVPlayer
    private let output = AVPlayerItemVideoOutput(pixelBufferAttributes: pictureSettings)
    private var link: CADisplayLink?
    private var loop: NSObjectProtocol?

    init(url: URL, queue: DispatchQueue) async throws {
        self.queue = queue
        let asset = AVURLAsset(url: url)
        let item = AVPlayerItem(asset: asset)
        item.videoComposition = try await uprightComposition(for: asset)
        item.add(output)
        player = AVPlayer(playerItem: item)
        player.actionAtItemEnd = .pause
        loop = NotificationCenter.default.addObserver(
            forName: AVPlayerItem.didPlayToEndTimeNotification, object: item, queue: .main
        ) { [player] _ in
            player.seek(to: .zero, toleranceBefore: .zero, toleranceAfter: .zero) { _ in
                player.play()
            }
        }
    }

    func play() {
        if link == nil {
            let link = CADisplayLink(target: self, selector: #selector(tick))
            link.add(to: .main, forMode: .common)
            self.link = link
        }
        player.play()
    }

    func pause() {
        player.pause()
    }

    func close() {
        player.pause()
        link?.invalidate()
        link = nil
        if let loop { NotificationCenter.default.removeObserver(loop) }
        loop = nil
    }

    @objc private func tick() {
        let time = output.itemTime(forHostTime: CACurrentMediaTime())
        guard output.hasNewPixelBuffer(forItemTime: time) else { return }
        var shown = CMTime.invalid
        guard let picture = output.copyPixelBuffer(forItemTime: time, itemTimeForDisplay: &shown)
        else { return }
        let onVideo = onVideo
        queue.async { onVideo?(picture, shown.isValid ? shown : time) }
    }
}

/// Makes the vertical version of a clip, as fast as the phone can.
enum ClipExporter {
    static func export(
        _ url: URL, engine: Engine, aspect: Aspect, progress: @escaping (Double) -> Void
    ) async throws -> URL {
        let asset = AVURLAsset(url: url)
        let composition = try await uprightComposition(for: asset)
        let videoTracks = try await asset.loadTracks(withMediaType: .video)
        let audioTracks = try await asset.loadTracks(withMediaType: .audio)
        let duration = try await asset.load(.duration).seconds

        let reader = try AVAssetReader(asset: asset)
        let video = AVAssetReaderVideoCompositionOutput(
            videoTracks: videoTracks, videoSettings: pictureSettings)
        video.videoComposition = composition
        video.alwaysCopiesSampleData = false
        reader.add(video)
        var audio: AVAssetReaderAudioMixOutput?
        if !audioTracks.isEmpty {
            let output = AVAssetReaderAudioMixOutput(
                audioTracks: audioTracks,
                audioSettings: [
                    AVFormatIDKey: kAudioFormatLinearPCM,
                    AVSampleRateKey: 48_000,
                    AVNumberOfChannelsKey: 2,
                    AVLinearPCMBitDepthKey: 16,
                    AVLinearPCMIsFloatKey: false,
                    AVLinearPCMIsBigEndianKey: false,
                    AVLinearPCMIsNonInterleaved: false,
                ])
            reader.add(output)
            audio = output
        }
        let recorder = try Recorder(size: aspect.outputSize, audio: audio != nil, live: false)
        guard reader.startReading() else {
            recorder.cancel()
            throw reader.error ?? CocoaError(.fileReadCorruptFile)
        }

        do {
            let reframer = Reframer()
            var videoDone = false
            var audioDone = audio == nil
            // One loop feeds both tracks, so neither can block the other in the writer.
            while !(videoDone && audioDone) {
                try Task.checkCancellation()
                var worked = false
                if !videoDone, recorder.videoIsReady {
                    worked = true
                    if let sample = video.copyNextSampleBuffer() {
                        guard let picture = CMSampleBufferGetImageBuffer(sample) else { continue }
                        let time = CMSampleBufferGetPresentationTimeStamp(sample)
                        try autoreleasepool {
                            try reframe(picture, time, engine, reframer, aspect, recorder)
                        }
                        progress(duration > 0 ? min(time.seconds / duration, 1) : 0)
                    } else {
                        videoDone = true
                        recorder.finishVideo()
                    }
                }
                if !audioDone, let audio, recorder.frames > 0, recorder.audioIsReady {
                    worked = true

                    if let sample = audio.copyNextSampleBuffer() {
                        guard recorder.append(audio: sample) else {
                            throw recorder.error ?? CocoaError(.fileWriteUnknown)
                        }
                    } else {
                        audioDone = true
                        recorder.finishAudio()
                    }
                }
                if !worked {
                    if let error = recorder.error { throw error }
                    try await Task.sleep(for: .milliseconds(3))
                }
            }
            if reader.status == .failed {
                throw reader.error ?? CocoaError(.fileReadCorruptFile)
            }
            return try await recorder.finish()
        } catch {
            reader.cancelReading()
            recorder.cancel()
            throw error
        }
    }

    private static func reframe(
        _ picture: CVPixelBuffer, _ time: CMTime, _ engine: Engine, _ reframer: Reframer,
        _ aspect: Aspect, _ recorder: Recorder
    ) throws {
        let (w, h) = (CVPixelBufferGetWidth(picture), CVPixelBufferGetHeight(picture))
        let pts = time.seconds
        if engine.wantsFrame(at: pts) {
            let small = Engine.analysisSize(width: w, height: h)
            if let copy = reframer.render(
                picture, crop: CGRect(x: 0, y: 0, width: 1, height: 1),
                to: CGSize(width: small.width, height: small.height))
            {
                engine.analyze(copy, at: pts)
            }
        }
        guard let viewport = engine.viewport(width: w, height: h, at: pts),
            let vertical = reframer.render(picture, crop: viewport, to: aspect.outputSize),
            recorder.append(video: vertical, at: time)
        else { throw recorder.error ?? CocoaError(.fileWriteUnknown) }
    }
}
