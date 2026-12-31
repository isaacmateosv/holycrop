import AVFoundation

/// The phone's camera and microphone, always delivering upright pictures.
final class Camera: NSObject, @unchecked Sendable {
    enum Failure: Error {
        case noCamera, noPermission, setup
    }

    /// Both run on `queue`.
    var onVideo: ((CVPixelBuffer, CMTime) -> Void)?
    var onAudio: ((CMSampleBuffer) -> Void)?

    private let queue: DispatchQueue
    private let session = AVCaptureSession()
    private let videoOutput = AVCaptureVideoDataOutput()
    private let audioOutput = AVCaptureAudioDataOutput()
    // Used on `queue` only.
    private var videoInput: AVCaptureDeviceInput?
    private var rotation: AVCaptureDevice.RotationCoordinator?
    private var rotationObserver: NSKeyValueObservation?
    private var rotationLocked = false
    private var hasMicrophone = false

    init(queue: DispatchQueue) {
        self.queue = queue
        super.init()
        videoOutput.setSampleBufferDelegate(self, queue: queue)
        audioOutput.setSampleBufferDelegate(self, queue: queue)
    }

    static var isAvailable: Bool {
        AVCaptureDevice.default(for: .video) != nil
    }

    func start(position: AVCaptureDevice.Position) async throws {
        guard Self.isAvailable else { throw Failure.noCamera }
        guard await AVCaptureDevice.requestAccess(for: .video) else { throw Failure.noPermission }
        try await withCheckedThrowingContinuation { (done: CheckedContinuation<Void, Error>) in
            queue.async {
                do {
                    try self.configure(position)
                    if !self.session.isRunning { self.session.startRunning() }
                    done.resume()
                } catch {
                    done.resume(throwing: error)
                }
            }
        }
    }

    func stop() {
        queue.async { self.session.stopRunning() }
    }

    /// Adds the microphone on the first recording. False when the user said no.
    func enableMicrophone() async -> Bool {
        guard await AVCaptureDevice.requestAccess(for: .audio) else { return false }
        return await withCheckedContinuation { done in
            queue.async {
                if !self.hasMicrophone, let mic = AVCaptureDevice.default(for: .audio),
                    let input = try? AVCaptureDeviceInput(device: mic)
                {
                    self.session.beginConfiguration()
                    if self.session.canAddInput(input), self.session.canAddOutput(self.audioOutput) {
                        self.session.addInput(input)
                        self.session.addOutput(self.audioOutput)
                        self.hasMicrophone = true
                    }
                    self.session.commitConfiguration()
                }
                done.resume(returning: self.hasMicrophone)
            }
        }
    }

    /// A recording keeps the orientation it started with.
    func lockRotation(_ locked: Bool) {
        queue.async {
            self.rotationLocked = locked
            if !locked { self.applyRotation() }
        }
    }

    private func configure(_ position: AVCaptureDevice.Position) throws {
        if videoInput?.device.position == position { return }
        guard
            let device = AVCaptureDevice.default(
                .builtInWideAngleCamera, for: .video, position: position)
                ?? AVCaptureDevice.default(for: .video)
        else { throw Failure.noCamera }
        let input = try AVCaptureDeviceInput(device: device)

        session.beginConfiguration()
        defer { session.commitConfiguration() }
        session.automaticallyConfiguresCaptureDeviceForWideColor = false
        if let old = videoInput { session.removeInput(old) }
        videoInput = nil
        guard session.canAddInput(input) else { throw Failure.setup }
        session.addInput(input)
        videoInput = input
        // A vertical slice of a 1080p picture is only 607 pixels wide, so film in 4K if possible.
        session.sessionPreset =
            [.hd4K3840x2160, .hd1920x1080, .high].first(where: session.canSetSessionPreset) ?? .high
        if !session.outputs.contains(videoOutput) {
            videoOutput.alwaysDiscardsLateVideoFrames = true
            videoOutput.videoSettings = [
                kCVPixelBufferPixelFormatTypeKey as String:
                    kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange
            ]
            guard session.canAddOutput(videoOutput) else { throw Failure.setup }
            session.addOutput(videoOutput)
        }
        let connection = videoOutput.connection(with: .video)
        if connection?.isVideoStabilizationSupported == true {
            connection?.preferredVideoStabilizationMode = .standard
        }
        let coordinator = AVCaptureDevice.RotationCoordinator(device: device, previewLayer: nil)
        rotation = coordinator
        rotationObserver = coordinator.observe(\.videoRotationAngleForHorizonLevelCapture) {
            [weak self] _, _ in
            self?.queue.async { self?.applyRotation() }
        }
        applyRotation()
    }

    private func applyRotation() {
        guard !rotationLocked, let angle = rotation?.videoRotationAngleForHorizonLevelCapture,
            let connection = videoOutput.connection(with: .video),
            connection.isVideoRotationAngleSupported(angle)
        else { return }
        connection.videoRotationAngle = angle
    }
}

extension Camera: AVCaptureVideoDataOutputSampleBufferDelegate,
    AVCaptureAudioDataOutputSampleBufferDelegate
{
    func captureOutput(
        _ output: AVCaptureOutput, didOutput sample: CMSampleBuffer,
        from connection: AVCaptureConnection
    ) {
        if output === audioOutput {
            onAudio?(sample)
        } else if let picture = CMSampleBufferGetImageBuffer(sample) {
            onVideo?(picture, CMSampleBufferGetPresentationTimeStamp(sample))
        }
    }
}
