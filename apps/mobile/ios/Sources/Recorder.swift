import AVFoundation
import Photos

/// Writes the vertical video to a temporary file. Call `append` from one queue.
final class Recorder: @unchecked Sendable {
    let url: URL
    private let writer: AVAssetWriter
    private let video: AVAssetWriterInput
    private let audio: AVAssetWriterInput?
    private let adaptor: AVAssetWriterInputPixelBufferAdaptor
    private var started = false
    private(set) var frames = 0

    init(size: CGSize, audio withAudio: Bool, live: Bool) throws {
        url = FileManager.default.temporaryDirectory
            .appendingPathComponent("HolyCrop-\(UUID().uuidString).mp4")
        writer = try AVAssetWriter(outputURL: url, fileType: .mp4)
        writer.shouldOptimizeForNetworkUse = true
        video = AVAssetWriterInput(
            mediaType: .video,
            outputSettings: [
                AVVideoCodecKey: AVVideoCodecType.h264,
                AVVideoWidthKey: Int(size.width),
                AVVideoHeightKey: Int(size.height),
                AVVideoCompressionPropertiesKey: [
                    AVVideoAverageBitRateKey: 12_000_000,
                    AVVideoProfileLevelKey: AVVideoProfileLevelH264HighAutoLevel,
                ],
                AVVideoColorPropertiesKey: [
                    AVVideoColorPrimariesKey: AVVideoColorPrimaries_ITU_R_709_2,
                    AVVideoTransferFunctionKey: AVVideoTransferFunction_ITU_R_709_2,
                    AVVideoYCbCrMatrixKey: AVVideoYCbCrMatrix_ITU_R_709_2,
                ],
            ])
        video.expectsMediaDataInRealTime = live
        adaptor = AVAssetWriterInputPixelBufferAdaptor(assetWriterInput: video)
        writer.add(video)
        if withAudio {
            let input = AVAssetWriterInput(
                mediaType: .audio,
                outputSettings: [
                    AVFormatIDKey: kAudioFormatMPEG4AAC,
                    AVSampleRateKey: 48_000,
                    AVNumberOfChannelsKey: 2,
                    AVEncoderBitRateKey: 192_000,
                ])
            input.expectsMediaDataInRealTime = live
            writer.add(input)
            audio = input
        } else {
            audio = nil
        }
        guard writer.startWriting() else {
            throw writer.error ?? CocoaError(.fileWriteUnknown)
        }
    }

    var error: Error? { writer.error }
    var videoIsReady: Bool { video.isReadyForMoreMediaData }
    var audioIsReady: Bool { audio?.isReadyForMoreMediaData ?? false }

    /// The first picture starts the video; sound before it is dropped.
    @discardableResult
    func append(video picture: CVPixelBuffer, at time: CMTime) -> Bool {
        if !started {
            writer.startSession(atSourceTime: time)
            started = true
        }
        guard video.isReadyForMoreMediaData, adaptor.append(picture, withPresentationTime: time)
        else { return false }
        frames += 1
        return true
    }

    @discardableResult
    func append(audio sample: CMSampleBuffer) -> Bool {
        guard started, let audio, audio.isReadyForMoreMediaData else { return false }
        return audio.append(sample)
    }

    func finishVideo() { video.markAsFinished() }
    func finishAudio() { audio?.markAsFinished() }

    /// Completes the file and returns it.
    func finish() async throws -> URL {
        guard started, writer.status == .writing else {
            let reason = writer.error
            cancel()
            throw reason ?? CocoaError(.fileWriteUnknown)
        }
        await writer.finishWriting()
        if writer.status != .completed { throw writer.error ?? CocoaError(.fileWriteUnknown) }
        return url
    }

    func cancel() {
        if writer.status == .writing { writer.cancelWriting() }
        try? FileManager.default.removeItem(at: url)
    }
}

enum PhotoLibrary {
    struct Denied: Error {}

    /// Copies a finished video into the photo library, then deletes the file.
    static func save(_ url: URL) async throws {
        let status = await PHPhotoLibrary.requestAuthorization(for: .addOnly)
        guard status == .authorized || status == .limited else { throw Denied() }
        try await PHPhotoLibrary.shared().performChanges {
            let options = PHAssetResourceCreationOptions()
            options.shouldMoveFile = false
            PHAssetCreationRequest.forAsset().addResource(with: .video, fileURL: url, options: options)
        }
        try? FileManager.default.removeItem(at: url)
    }
}
