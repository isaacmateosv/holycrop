import CoreVideo
import Foundation

/// Crop shapes, with the codes `hc_set_framing` expects.
enum Aspect: Int32, CaseIterable, Identifiable {
    case tall = 0, portrait = 1, square = 2

    var id: Int32 { rawValue }
    var label: String { ["9:16", "4:5", "1:1"][Int(rawValue)] }
    /// Size of the finished video.
    var outputSize: CGSize {
        switch self {
        case .tall: CGSize(width: 1080, height: 1920)
        case .portrait: CGSize(width: 1080, height: 1350)
        case .square: CGSize(width: 1080, height: 1080)
        }
    }
}

struct EngineError: LocalizedError {
    let errorDescription: String?
}

/// Swift face of the Rust engine (`crates/holycrop-mobile`). Thread safe: the engine does its own
/// locking, and `viewport` never waits for the AI.
final class Engine: @unchecked Sendable {
    enum Status: Int32 {
        case idle = 0, locked, searching, fallback
    }

    struct Person: Identifiable {
        let id: UInt64
        let rect: CGRect
        let isTarget: Bool
    }

    struct Snapshot {
        var status = Status.idle
        var people: [Person] = []
        var missedTaps: UInt64 = 0
        var aiOK = true
    }

    private let raw: OpaquePointer

    private init(raw: OpaquePointer) {
        self.raw = raw
    }

    convenience init(dataFolder: URL) throws {
        guard let raw = hc_session_new(dataFolder.path) else { throw Self.lastError() }
        self.init(raw: raw)
    }

    deinit {
        hc_session_free(raw)
    }

    /// A separate session for exporting the open clip: same model, framing and taps.
    func forkForExport() -> Engine? {
        hc_session_fork(raw).map(Engine.init(raw:))
    }

    private static func lastError() -> EngineError {
        EngineError(errorDescription: hc_last_error().map { String(cString: $0) })
    }

    // MARK: Model

    var isModelInstalled: Bool { hc_model_installed(raw) }
    var modelBytes: UInt64 { hc_model_bytes(raw) }

    /// Blocks until the model is downloaded and verified.
    func downloadModel(progress: @escaping (UInt64) -> Void) throws {
        final class Box {
            let call: (UInt64) -> Void
            init(_ call: @escaping (UInt64) -> Void) { self.call = call }
        }
        let box = Box(progress)
        let done = withExtendedLifetime(box) {
            hc_model_download(raw, { context, bytes in
                guard let context else { return }
                Unmanaged<Box>.fromOpaque(context).takeUnretainedValue().call(bytes)
            }, Unmanaged.passUnretained(box).toOpaque())
        }
        if !done { throw Self.lastError() }
    }

    /// Blocks while the model loads into the running session.
    func loadModel() throws {
        if !hc_model_load(raw) { throw Self.lastError() }
    }

    // MARK: Frames

    static func analysisSize(width: Int, height: Int) -> (width: Int, height: Int) {
        var w: UInt32 = 0
        var h: UInt32 = 0
        hc_analysis_size(UInt32(width), UInt32(height), &w, &h)
        return (Int(w), Int(h))
    }

    func wantsFrame(at pts: Double) -> Bool { hc_wants_frame(raw, pts) }

    /// Runs the AI on a BGRA picture of `analysisSize`.
    func analyze(_ buffer: CVPixelBuffer, at pts: Double) {
        CVPixelBufferLockBaseAddress(buffer, .readOnly)
        defer { CVPixelBufferUnlockBaseAddress(buffer, .readOnly) }
        guard let base = CVPixelBufferGetBaseAddress(buffer) else { return }
        _ = hc_analyze(
            raw, base.assumingMemoryBound(to: UInt8.self),
            UInt32(CVPixelBufferGetWidth(buffer)), UInt32(CVPixelBufferGetHeight(buffer)),
            CVPixelBufferGetBytesPerRow(buffer), pts)
    }

    /// The crop for the picture at `pts`, in `0...1` coordinates with the origin at the top left.
    func viewport(width: Int, height: Int, at pts: Double) -> CGRect? {
        var r = HcRect()
        guard hc_viewport(raw, UInt32(width), UInt32(height), pts, &r) else { return nil }
        return CGRect(x: r.x, y: r.y, width: r.w, height: r.h)
    }

    func snapshot() -> Snapshot {
        var s = HcSnapshot()
        hc_snapshot(raw, &s)
        let people = withUnsafeBytes(of: &s.people) { bytes in
            bytes.bindMemory(to: HcPerson.self).prefix(Int(s.people_count)).map {
                Person(
                    id: $0.id,
                    rect: CGRect(x: $0.rect.x, y: $0.rect.y, width: $0.rect.w, height: $0.rect.h),
                    isTarget: $0.is_target)
            }
        }
        return Snapshot(
            status: Status(rawValue: s.status) ?? .idle, people: people,
            missedTaps: s.missed_taps, aiOK: s.ai_ok)
    }

    // MARK: Controls

    func tap(_ point: CGPoint) { hc_tap(raw, point.x, point.y) }
    func followAutomatically() { hc_follow_auto(raw) }
    func setFraming(_ aspect: Aspect, zoom: Double) { hc_set_framing(raw, aspect.rawValue, zoom) }
    func reset(clip: Bool) { hc_reset(raw, clip) }
}
