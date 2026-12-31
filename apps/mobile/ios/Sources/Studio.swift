import AVFoundation
import Observation
import UIKit

/// App state: what is on screen, the AI model, recording and export.
@MainActor
@Observable
final class Studio {
    enum Source: Equatable {
        case none, starting, camera, clip
        case problem(Problem)
    }

    enum Problem: Equatable {
        case noCamera, noPermission, cameraFailed, clipFailed
    }

    enum Model: Equatable {
        case missing, downloading(Double), loading, ready
        case failed(String)
    }

    enum Job: Equatable {
        case idle, recording(Date), saving, exporting(Double)
    }

    private(set) var source = Source.none
    private(set) var model = Model.missing
    private(set) var job = Job.idle
    private(set) var frame: LivePipeline.Frame?
    private(set) var aspect = Aspect.tall
    private(set) var followsTap = false
    private(set) var toast: String?
    /// A finished video the photo library did not take.
    private(set) var unsaved: URL?
    /// The last video saved, offered for watching until something else starts.
    private(set) var saved: URL?
    /// Shows everything the camera sees instead of the finished picture.
    private(set) var showsAll = false
    private var setupDone = false
    /// Nil picks a zoom that leaves room to follow.
    private(set) var chosenZoom: Double?

    let pipeline: LivePipeline?
    let modelMegabytes: String

    private let queue = DispatchQueue(label: "holycrop.video", qos: .userInteractive)
    private let engine: Engine?
    private let camera: Camera
    private var position = AVCaptureDevice.Position.back
    private var player: ClipPlayer?
    private var clipURL: URL?
    private var recorder: Recorder?
    private var exportTask: Task<Void, Never>?
    private var toastTask: Task<Void, Never>?
    private var missedTaps: UInt64 = 0

    init() {
        let folder = URL.applicationSupportDirectory.appending(path: "HolyCrop")
        engine = try? Engine(dataFolder: folder)
        camera = Camera(queue: queue)
        modelMegabytes = (Double(engine?.modelBytes ?? 0) / 1_000_000)
            .formatted(.number.precision(.fractionLength(1)))
        if let engine {
            let pipeline = LivePipeline(engine: engine, queue: queue)
            self.pipeline = pipeline
            camera.onVideo = { [pipeline] in pipeline.process($0, at: $1) }
            camera.onAudio = { [pipeline] in pipeline.process(audio: $0) }
        } else {
            pipeline = nil
            model = .failed(String(localized: "There is no room to store the app's data."))
        }
        pipeline?.onFrame = { [weak self] in self?.show($0) }
        Self.removeLeftovers()
        if engine?.isModelInstalled == true {
            setupDone = true
            loadModel()
        }
    }

    /// Videos the app was still holding when it was last closed.
    private static func removeLeftovers() {
        let files = FileManager.default
        let folder = files.temporaryDirectory
        for name in (try? files.contentsOfDirectory(atPath: folder.path)) ?? []
        where name.hasPrefix("import-") || name.hasPrefix("HolyCrop-") {
            try? files.removeItem(at: folder.appending(path: name))
        }
    }

    // MARK: First launch

    /// The welcome screen shows until the AI model works or the person goes on without it.
    var needsSetup: Bool { !setupDone }

    func setUp() {
        downloadModel()
        if source == .none { startCamera() }
    }

    func skipSetup() {
        setupDone = true
        if source == .none { startCamera() }
    }

    func reopenSetup() {
        setupDone = false
    }

    // MARK: Picture

    private func show(_ new: LivePipeline.Frame) {
        // A late picture of the previous source.
        guard source == .camera || source == .clip else { return }
        let shapeChanged = frame?.canvas != new.canvas
        frame = new
        if shapeChanged { applyFraming() }
        if new.snapshot.missedTaps > missedTaps {
            say(String(localized: "Nobody found there. Tap on a person."))
            followsTap = false
        }
        missedTaps = new.snapshot.missedTaps
    }

    /// An upright picture already has the shape of the crop: tighten it, or nothing could move.
    var zoom: Double {
        if let chosenZoom { return chosenZoom }
        guard let canvas = frame?.canvas else { return 1 }
        return canvas.width / canvas.height > aspect.outputSize.width / aspect.outputSize.height * 1.2
            ? 1 : 1.5
    }

    func setZoom(_ zoom: Double) {
        chosenZoom = zoom
        applyFraming()
    }

    func setAspect(_ aspect: Aspect) {
        guard job == .idle else { return }
        self.aspect = aspect
        pipeline?.setAspect(aspect)
        applyFraming()
    }

    private func applyFraming() {
        engine?.setFraming(aspect, zoom: zoom)
    }

    func toggleShowsAll() {
        showsAll.toggle()
    }

    /// A tap on the picture on screen, 0...1 from its top left.
    func tap(_ point: CGPoint) {
        guard let crop = frame?.viewport else { return }
        let point =
            showsAll
            ? point
            : CGPoint(x: crop.minX + point.x * crop.width, y: crop.minY + point.y * crop.height)
        guard model == .ready else {
            say(String(localized: "Get the AI model first, then tap a person."))
            return
        }
        engine?.tap(point)
        followsTap = true
    }

    func followAutomatically() {
        engine?.followAutomatically()
        followsTap = false
    }

    // MARK: Sources

    func startCamera() {
        guard source != .camera, source != .starting else { return }
        closeClip()
        begin(.starting, clip: false)
        Task {
            do {
                try await camera.start(position: position)
                source = .camera
                UIApplication.shared.isIdleTimerDisabled = true
            } catch Camera.Failure.noCamera {
                source = .problem(.noCamera)
            } catch Camera.Failure.noPermission {
                source = .problem(.noPermission)
            } catch {
                source = .problem(.cameraFailed)
            }
        }
    }

    func flipCamera() {
        guard source == .camera, job == .idle else { return }
        position = position == .back ? .front : .back
        begin(.starting, clip: false)
        Task {
            do {
                try await camera.start(position: position)
                source = .camera
            } catch {
                source = .problem(.cameraFailed)
            }
        }
    }

    func open(clip url: URL) {
        camera.stop()
        closeClip()
        begin(.starting, clip: true)
        Task {
            do {
                let player = try await ClipPlayer(url: url, queue: queue)
                player.onVideo = { [pipeline] in pipeline?.process($0, at: $1) }
                self.player = player
                clipURL = url
                source = .clip
                try? AVAudioSession.sharedInstance().setCategory(.playback)
                player.play()
            } catch {
                source = .problem(.clipFailed)
            }
        }
    }

    func importFailed() {
        say(String(localized: "This video could not be opened."))
    }

    private func begin(_ new: Source, clip: Bool) {
        source = new
        frame = nil
        discardSaved()
        showsAll = false
        followsTap = false
        chosenZoom = nil
        pipeline?.reset(clip: clip)
        pipeline?.stage.clear()
        pipeline?.output.clear()
    }

    private func closeClip() {
        player?.close()
        player = nil
        if let clipURL { try? FileManager.default.removeItem(at: clipURL) }
        clipURL = nil
    }

    func enteredBackground() {
        if case .recording = job { stopRecording() }
        player?.pause()
    }

    func becameActive() {
        if source == .none, !needsSetup { startCamera() }
        if job == .idle { player?.play() }
    }

    // MARK: Model

    func downloadModel() {
        guard let engine else { return }
        model = .downloading(0)
        let total = Double(max(engine.modelBytes, 1))
        Task {
            do {
                try await Self.inBackground {
                    try engine.downloadModel { bytes in
                        Task { @MainActor in
                            if case .downloading = self.model {
                                self.model = .downloading(min(Double(bytes) / total, 1))
                            }
                        }
                    }
                }
                loadModel()
            } catch {
                model = .failed(error.localizedDescription)
            }
        }
    }

    /// Loads into the running session, so following starts without restarting the camera.
    private func loadModel() {
        guard let engine else { return }
        model = .loading
        Task {
            do {
                try await Self.inBackground { try engine.loadModel() }
                model = .ready
                setupDone = true
            } catch {
                model = .failed(error.localizedDescription)
            }
        }
    }

    private nonisolated static func inBackground(_ work: @escaping () throws -> Void) async throws {
        try await withCheckedThrowingContinuation { (done: CheckedContinuation<Void, Error>) in
            DispatchQueue.global(qos: .userInitiated).async {
                done.resume(with: Result(catching: work))
            }
        }
    }

    // MARK: Recording and export

    func toggleRecording() {
        if case .recording = job { stopRecording() } else { startRecording() }
    }

    private func startRecording() {
        guard source == .camera, job == .idle else { return }
        discardSaved()
        job = .recording(.now)
        camera.lockRotation(true)
        Task {
            let hasSound = await camera.enableMicrophone()
            guard case .recording = job else { return }
            do {
                let recorder = try Recorder(size: aspect.outputSize, audio: hasSound, live: true)
                self.recorder = recorder
                pipeline?.setRecorder(recorder)
                job = .recording(.now)
                if !hasSound {
                    say(String(localized: "Recording without sound: the microphone is not allowed."))
                }
            } catch {
                camera.lockRotation(false)
                job = .idle
                say(String(localized: "The recording could not start."))
            }
        }
    }

    private func stopRecording() {
        guard case .recording = job else { return }
        pipeline?.setRecorder(nil)
        camera.lockRotation(false)
        guard let recorder else {
            job = .idle
            return
        }
        self.recorder = nil
        job = .saving
        // Lets the file finish when the app is being closed.
        let background = UIApplication.shared.beginBackgroundTask()
        Task {
            // Pictures already queued still belong to the recording.
            await withCheckedContinuation { done in queue.async { done.resume() } }
            await save { try await recorder.finish() }
            UIApplication.shared.endBackgroundTask(background)
        }
    }

    func exportClip() {
        guard job == .idle, let clipURL, let fork = engine?.forkForExport() else { return }
        player?.pause()
        discardSaved()
        job = .exporting(0)
        let aspect = aspect
        UIApplication.shared.isIdleTimerDisabled = true
        exportTask = Task {
            await save {
                var shown = 0.0
                // Nonisolated async: the work itself runs off the main thread.
                return try await ClipExporter.export(clipURL, engine: fork, aspect: aspect) { done in
                    guard done - shown >= 0.01 else { return }
                    shown = done
                    Task { @MainActor in
                        if case .exporting = self.job { self.job = .exporting(done) }
                    }
                }
            }
            exportTask = nil
            player?.play()
        }
    }

    func cancelExport() {
        exportTask?.cancel()
    }

    private func save(_ make: () async throws -> URL) async {
        do {
            let url = try await make()
            job = .saving
            do {
                try await PhotoLibrary.save(url)
                saved = url
            } catch {
                // Never lose a finished video: offer it through the share sheet.
                unsaved = url
            }
        } catch is CancellationError {
            say(String(localized: "Cancelled"))
        } catch {
            say(String(localized: "The video could not be saved."))
        }
        job = .idle
    }

    func discardSaved() {
        if let saved { try? FileManager.default.removeItem(at: saved) }
        saved = nil
    }

    /// While a saved video plays on top, an opened one waits.
    func watching(_ active: Bool) {
        if active { player?.pause() } else if job == .idle { player?.play() }
    }

    func discardUnsaved() {
        if let unsaved { try? FileManager.default.removeItem(at: unsaved) }
        unsaved = nil
    }

    private func say(_ text: String) {
        toast = text
        toastTask?.cancel()
        toastTask = Task {
            try? await Task.sleep(for: .seconds(3.5))
            if !Task.isCancelled { toast = nil }
        }
    }
}
