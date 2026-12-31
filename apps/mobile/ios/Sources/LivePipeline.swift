import CoreMedia
import Foundation

/// Takes pictures from the camera or a playing clip, sends small copies to the AI, and draws the
/// vertical crop of every picture. The AI runs on its own queue and skips pictures while busy, so
/// it can never hold up the video.
final class LivePipeline: @unchecked Sendable {
    struct Frame {
        var canvas: CGSize
        var viewport: CGRect
        var snapshot: Engine.Snapshot
    }

    let engine: Engine
    let stage = VideoSurface()
    let output = VideoSurface()
    /// Called on the main thread after each picture.
    var onFrame: ((Frame) -> Void)?

    private let queue: DispatchQueue
    private let analysisQueue = DispatchQueue(label: "holycrop.analysis", qos: .userInitiated)
    private let reframer = Reframer()
    // Used on `queue` only.
    private var aspect = Aspect.tall
    private var recorder: Recorder?

    init(engine: Engine, queue: DispatchQueue) {
        self.engine = engine
        self.queue = queue
    }

    func setAspect(_ aspect: Aspect) {
        queue.async { self.aspect = aspect }
    }

    func setRecorder(_ recorder: Recorder?) {
        queue.async { self.recorder = recorder }
    }

    /// Forgets the previous source.
    func reset(clip: Bool) {
        queue.async {
            // Waits for the picture being analysed, so nothing of the old source remains.
            self.analysisQueue.sync { self.engine.reset(clip: clip) }
        }
    }

    /// Must run on `queue`.
    func process(_ picture: CVPixelBuffer, at time: CMTime) {
        let pts = time.seconds
        let (w, h) = (CVPixelBufferGetWidth(picture), CVPixelBufferGetHeight(picture))
        if engine.wantsFrame(at: pts) {
            let small = Engine.analysisSize(width: w, height: h)
            let size = CGSize(width: small.width, height: small.height)
            if let copy = reframer.render(
                picture, crop: CGRect(x: 0, y: 0, width: 1, height: 1), to: size)
            {
                analysisQueue.async { [engine] in engine.analyze(copy, at: pts) }
            }
        }
        guard let viewport = engine.viewport(width: w, height: h, at: pts),
            let vertical = reframer.render(picture, crop: viewport, to: aspect.outputSize)
        else { return }
        recorder?.append(video: vertical, at: time)
        stage.show(picture)
        output.show(vertical)
        let frame = Frame(
            canvas: CGSize(width: w, height: h), viewport: viewport, snapshot: engine.snapshot())
        DispatchQueue.main.async { self.onFrame?(frame) }
    }

    /// Must run on `queue`.
    func process(audio: CMSampleBuffer) {
        recorder?.append(audio: audio)
    }
}
