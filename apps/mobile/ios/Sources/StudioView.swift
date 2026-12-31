import AVKit
import PhotosUI
import SwiftUI

/// One picture, one big button. The picture is the video that gets saved.
struct StudioView: View {
    @Environment(Studio.self) private var studio
    @Environment(\.scenePhase) private var phase
    @State private var picked: PhotosPickerItem?

    var body: some View {
        GeometryReader { space in
            let wide = space.size.width > space.size.height
            if studio.needsSetup {
                Welcome()
            } else {
                let layout =
                    wide
                    ? AnyLayout(HStackLayout(spacing: 0)) : AnyLayout(VStackLayout(spacing: 0))
                layout {
                    PictureArea()
                    Buttons(wide: wide, picked: $picked)
                }
            }
        }
        .background(Color.studio)
        .overlay(alignment: .top) { Toast() }
        .onChange(of: phase, initial: true) { _, new in
            switch new {
            case .active: studio.becameActive()
            case .background: studio.enteredBackground()
            default: break
            }
        }
        .onChange(of: picked) { _, item in
            guard let item else { return }
            picked = nil
            Task {
                if let video = try? await item.loadTransferable(type: PickedVideo.self) {
                    studio.open(clip: video.url)
                } else {
                    studio.importFailed()
                }
            }
        }
        .sheet(
            isPresented: Binding(
                get: { studio.unsaved != nil },
                set: { if !$0 { studio.discardUnsaved() } })
        ) {
            if let url = studio.unsaved { UnsavedVideo(url: url) }
        }
    }
}

// MARK: First launch

/// Says what the app does and gets the AI model with one button.
private struct Welcome: View {
    @Environment(Studio.self) private var studio

    var body: some View {
        ScrollView {
            VStack(spacing: 18) {
                Image(systemName: "person.fill.viewfinder")
                    .font(.system(size: 54))
                    .foregroundStyle(Color.frameGreen)
                    .accessibilityHidden(true)
                Text("Film people. They stay in the picture.").font(.title2.bold())
                switch studio.model {
                case .missing:
                    Text("Needs a one-time \(studio.modelMegabytes) MB download.")
                        .foregroundStyle(.secondary)
                    start("Start")
                case .failed(let reason):
                    Text("The AI model is not ready.").foregroundStyle(.secondary)
                    Text(reason).font(.caption).foregroundStyle(.secondary).lineLimit(3)
                    start("Try again")
                case .downloading(let done):
                    Text("Getting ready…").foregroundStyle(.secondary)
                    ProgressView(value: done)
                case .loading, .ready:
                    Text("Getting ready…").foregroundStyle(.secondary)
                    ProgressView()
                }
            }
            .multilineTextAlignment(.center)
            .frame(maxWidth: 320)
            .padding(24)
            .frame(maxWidth: .infinity)
        }
        .defaultScrollAnchor(.center)
        .scrollBounceBehavior(.basedOnSize)
    }

    @ViewBuilder private func start(_ title: LocalizedStringKey) -> some View {
        Button(action: studio.setUp) {
            Text(title).font(.headline).frame(maxWidth: .infinity, minHeight: 36)
        }
        .buttonStyle(.borderedProminent)
        .foregroundStyle(.black)
        Button("Continue without following", action: studio.skipSetup)
    }
}

// MARK: Picture

private struct PictureArea: View {
    @Environment(Studio.self) private var studio
    @State private var options = false

    var body: some View {
        Group {
            switch studio.source {
            case .none, .starting:
                ProgressView()
            case .problem(let problem):
                ProblemView(problem: problem)
            case .camera, .clip:
                if let frame = studio.frame, let pipeline = studio.pipeline {
                    Picture(frame: frame, pipeline: pipeline)
                        .frame(maxWidth: .infinity, maxHeight: .infinity)
                        .overlay(alignment: .top) {
                            if !waiting { Hints().padding(10) }
                        }
                        .overlay(alignment: .bottom) { bottom.padding(10) }
                } else {
                    ProgressView()
                }
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }

    /// The preview waits while a video is being made, so there is nothing to say about it.
    private var waiting: Bool {
        guard studio.source == .clip else { return false }
        return studio.job != .idle
    }

    private var bottom: some View {
        VStack(spacing: 10) {
            if case .exporting(let done) = studio.job {
                ExportCard(done: done)
            } else if let saved = studio.saved {
                SavedCard(url: saved)
            }
            if options { Options() }
            HStack(spacing: 8) {
                Button {
                    options.toggle()
                } label: {
                    Pill {
                        Text(studio.aspect.label)
                        Image(systemName: options ? "xmark" : "chevron.down").font(.caption.bold())
                    }
                }
                .accessibilityLabel("Shape and zoom")
                Button(action: studio.toggleShowsAll) {
                    Pill { Text(studio.showsAll ? "See the video" : "See everything") }
                }
            }
            .buttonStyle(.plain)
        }
        .frame(maxWidth: 420)
        .onChange(of: waiting) { options = false }
    }
}

/// The picture. Tap a person to follow them.
private struct Picture: View {
    @Environment(Studio.self) private var studio
    let frame: LivePipeline.Frame
    let pipeline: LivePipeline

    var body: some View {
        let all = studio.showsAll
        let size = all ? frame.canvas : studio.aspect.outputSize
        VideoSurfaceView(surface: all ? pipeline.stage : pipeline.output)
            .id(all)
            .overlay {
                Canvas { context, size in draw(in: context, size: size, all: all) }
            }
            .overlay {
                GeometryReader { space in
                    Color.clear.contentShape(.rect).onTapGesture { point in
                        studio.tap(
                            CGPoint(x: point.x / space.size.width, y: point.y / space.size.height))
                    }
                }
            }
            .aspectRatio(size.width / size.height, contentMode: .fit)
            .clipShape(.rect(cornerRadius: 12))
            .accessibilityElement()
            .accessibilityLabel("Your video. Tap a person to follow them.")
            .accessibilityAddTraits(.isButton)
    }

    /// A ring at the feet of everyone who can be followed, green for the person being followed.
    private func draw(in context: GraphicsContext, size: CGSize, all: Bool) {
        let shown = all ? CGRect(x: 0, y: 0, width: 1, height: 1) : frame.viewport
        guard shown.width > 0, shown.height > 0 else { return }
        func place(_ r: CGRect) -> CGRect {
            CGRect(
                x: (r.minX - shown.minX) / shown.width * size.width,
                y: (r.minY - shown.minY) / shown.height * size.height,
                width: r.width / shown.width * size.width,
                height: r.height / shown.height * size.height)
        }
        if all {
            let crop = place(frame.viewport)
            var outside = Path(CGRect(origin: .zero, size: size))
            outside.addRect(crop)
            context.fill(
                outside, with: .color(.black.opacity(0.5)), style: FillStyle(eoFill: true))
            context.stroke(
                Path(roundedRect: crop.insetBy(dx: 1, dy: 1), cornerRadius: 4),
                with: .color(.white), lineWidth: 2)
        }
        for person in frame.snapshot.people {
            let box = place(person.rect)
            let width = box.width * 1.2
            let ring = CGRect(
                x: box.midX - width / 2, y: box.maxY - width * 0.14,
                width: width, height: width * 0.28)
            context.stroke(
                Path(ellipseIn: ring),
                with: .color(person.isTarget ? .frameGreen : .white.opacity(0.6)),
                lineWidth: person.isTarget ? 3 : 1.5)
        }
    }
}

/// What is going on, in one short line.
private struct Hints: View {
    @Environment(Studio.self) private var studio

    var body: some View {
        let snapshot = studio.frame?.snapshot ?? Engine.Snapshot()
        HStack(spacing: 8) {
            if case .recording(let start) = studio.job {
                Pill {
                    Circle().fill(Color.zoneRed).frame(width: 9, height: 9)
                    Text(start, style: .timer).monospacedDigit()
                }
            }
            if studio.model == .loading {
                Pill { Text("Getting ready…") }
            } else if studio.model != .ready {
                Button(action: studio.reopenSetup) {
                    Pill {
                        Text("Following is off")
                        Text("Turn on").foregroundStyle(Color.frameGreen)
                    }
                }
            } else if !snapshot.aiOK {
                Pill { Text("The AI model failed on this picture") }
            } else if studio.followsTap {
                Button(action: studio.followAutomatically) {
                    Pill {
                        Text(
                            snapshot.status == .locked
                                ? "Following your choice" : "Looking for the person")
                        Image(systemName: "xmark").font(.caption.bold())
                    }
                }
                .accessibilityHint("Follow automatically")
            } else if snapshot.status == .idle {
                Pill { Text("Nobody in the picture yet") }
            } else if studio.job == .idle {
                // Once filming, the picture says enough.
                Pill { Text("Tap a person to follow them") }
            }
        }
        .buttonStyle(.plain)
    }
}

private struct Pill<Content: View>: View {
    @ViewBuilder let content: Content

    var body: some View {
        HStack(spacing: 8) { content }
            .font(.subheadline.weight(.medium))
            .lineLimit(1)
            .minimumScaleFactor(0.8)
            .foregroundStyle(.white)
            .padding(.horizontal, 14)
            .frame(minHeight: 44)
            .background(Color.panel.opacity(0.85), in: .capsule)
            .contentShape(.capsule)
    }
}

private struct Options: View {
    @Environment(Studio.self) private var studio

    var body: some View {
        Card {
            VStack(alignment: .leading, spacing: 8) {
                Text("Shape")
                Picker("Shape", selection: binding(studio.aspect, studio.setAspect)) {
                    ForEach(Aspect.allCases) { Text($0.label).tag($0) }
                }
                .disabled(studio.job != .idle)
                Text("Zoom")
                Picker("Zoom", selection: binding(studio.zoom, studio.setZoom)) {
                    Text("1×").tag(1.0)
                    Text("1.5×").tag(1.5)
                    Text("2×").tag(2.0)
                }
            }
            .pickerStyle(.segmented)
        }
    }

    private func binding<T>(_ value: T, _ set: @escaping (T) -> Void) -> Binding<T> {
        Binding(get: { value }, set: { set($0) })
    }
}

private struct SavedCard: View {
    @Environment(Studio.self) private var studio
    @State private var watching = false
    let url: URL

    var body: some View {
        Card {
            HStack {
                Text("Saved to Photos")
                Spacer()
                Button("Watch") { watching = true }
                    .buttonStyle(.borderedProminent)
                    .foregroundStyle(.black)
                Button(action: studio.discardSaved) {
                    Image(systemName: "xmark").frame(width: 40, height: 40).contentShape(.rect)
                }
                .buttonStyle(.plain)
                .accessibilityLabel("Close")
            }
        }
        .onAppear {
            AccessibilityNotification.Announcement(String(localized: "Saved to Photos")).post()
        }
        .sheet(isPresented: $watching) { SavedVideo(url: url) }
        .onChange(of: watching) { _, now in studio.watching(now) }
    }
}

private struct SavedVideo: View {
    @State private var player: AVPlayer

    init(url: URL) {
        _player = State(initialValue: AVPlayer(url: url))
    }

    var body: some View {
        VideoPlayer(player: player)
            .ignoresSafeArea()
            .presentationDragIndicator(.visible)
            .onAppear { player.play() }
            .onDisappear { player.pause() }
    }
}

private struct ExportCard: View {
    @Environment(Studio.self) private var studio
    let done: Double

    var body: some View {
        Card {
            HStack(spacing: 14) {
                ProgressView(value: done) { Text("Making your vertical video…") }
                Button("Cancel", role: .cancel, action: studio.cancelExport).buttonStyle(.bordered)
            }
        }
    }
}

private struct Card<Content: View>: View {
    @ViewBuilder let content: Content

    var body: some View {
        content
            .font(.subheadline)
            .padding(12)
            .frame(maxWidth: .infinity)
            .background(Color.panel.opacity(0.9), in: .rect(cornerRadius: 16))
    }
}

private struct ProblemView: View {
    @Environment(Studio.self) private var studio
    @Environment(\.openURL) private var openURL
    let problem: Studio.Problem

    var body: some View {
        ContentUnavailableView {
            Label(title, systemImage: "video.slash")
        } description: {
            Text(hint)
        } actions: {
            if problem == .noPermission, let url = URL(string: UIApplication.openSettingsURLString) {
                Button("Open Settings") { openURL(url) }.buttonStyle(.bordered)
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }

    private var title: LocalizedStringKey {
        switch problem {
        case .noCamera: "No camera here"
        case .noPermission: "The camera is not allowed"
        case .cameraFailed: "The camera did not start"
        case .clipFailed: "This video could not be opened"
        }
    }

    private var hint: LocalizedStringKey {
        switch problem {
        case .noPermission: "Allow the camera in Settings, or open a video from your photo library."
        default: "Open a video from your photo library instead."
        }
    }
}

// MARK: Buttons

private struct Buttons: View {
    @Environment(Studio.self) private var studio
    let wide: Bool
    @Binding var picked: PhotosPickerItem?

    var body: some View {
        let layout = wide ? AnyLayout(VStackLayout()) : AnyLayout(HStackLayout())
        layout {
            PhotosPicker(selection: $picked, matching: .videos, preferredItemEncoding: .current) {
                round("photo.on.rectangle")
            }
            .accessibilityLabel("Open a video")
            .disabled(studio.job != .idle)
            Spacer(minLength: 4)
            main
            Spacer(minLength: 4)
            if studio.source == .clip {
                Button(action: studio.startCamera) { round("camera") }
                    .accessibilityLabel("Use the camera")
                    .disabled(studio.job != .idle)
            } else {
                Button(action: studio.flipCamera) { round("arrow.triangle.2.circlepath.camera") }
                    .accessibilityLabel("Switch camera")
                    .disabled(studio.job != .idle || studio.source != .camera)
            }
        }
        .frame(maxWidth: wide ? nil : 340, maxHeight: wide ? 320 : nil)
        .frame(width: wide ? 96 : nil, height: wide ? nil : 100)
        .frame(maxWidth: wide ? nil : .infinity, maxHeight: wide ? .infinity : nil)
    }

    @ViewBuilder private var main: some View {
        let exporting = if case .exporting = studio.job { true } else { false }
        if studio.job == .saving || exporting {
            ProgressView().frame(width: 72, height: 72)
        } else if studio.source == .clip {
            Button(action: studio.exportClip) {
                Group {
                    if wide {
                        Image(systemName: "square.and.arrow.down")
                    } else {
                        Label("Save", systemImage: "square.and.arrow.down").lineLimit(1)
                    }
                }
                .font(.headline).padding(.horizontal, 6).frame(height: 40)
            }
            .buttonStyle(.borderedProminent)
            .foregroundStyle(.black)
            .frame(height: 72)
            .accessibilityLabel("Save the vertical video")
        } else {
            let recording = if case .recording = studio.job { true } else { false }
            Button(action: studio.toggleRecording) {
                ZStack {
                    Circle().stroke(.white, lineWidth: 4)
                    RoundedRectangle(cornerRadius: recording ? 7 : 30)
                        .fill(Color.zoneRed)
                        .frame(width: recording ? 30 : 58, height: recording ? 30 : 58)
                }
                .frame(width: 72, height: 72)
            }
            .accessibilityLabel(recording ? "Stop recording" : "Record")
            .disabled(studio.source != .camera)
            .opacity(studio.source == .camera ? 1 : 0.4)
        }
    }

    private func round(_ symbol: String) -> some View {
        RoundIcon(symbol: symbol)
    }
}

private struct RoundIcon: View {
    @Environment(\.isEnabled) private var enabled
    let symbol: String

    var body: some View {
        Image(systemName: symbol)
            .font(.title3)
            .foregroundStyle(.white)
            .frame(width: 52, height: 52)
            .background(.white.opacity(0.12), in: .circle)
            .opacity(enabled ? 1 : 0.4)
    }
}

private struct Toast: View {
    @Environment(Studio.self) private var studio

    var body: some View {
        if let text = studio.toast {
            Text(text)
                .font(.subheadline.weight(.medium))
                .padding(.horizontal, 16)
                .padding(.vertical, 10)
                .background(.thinMaterial, in: .capsule)
                .padding(.top, 60)
                .allowsHitTesting(false)
                .onAppear { AccessibilityNotification.Announcement(text).post() }
        }
    }
}

/// Shown when the photo library is not allowed: the video is finished and can still be kept.
private struct UnsavedVideo: View {
    let url: URL

    var body: some View {
        VStack(spacing: 16) {
            Text("Your video is ready").font(.title2.bold())
            Text(
                "It could not be added to Photos. Share or save it now, or allow Photos in Settings for next time."
            )
            .multilineTextAlignment(.center)
            ShareLink(item: url) { Label("Share or save", systemImage: "square.and.arrow.up") }
                .buttonStyle(.borderedProminent)
                .foregroundStyle(.black)
        }
        .padding(24)
        .presentationDetents([.medium])
    }
}
