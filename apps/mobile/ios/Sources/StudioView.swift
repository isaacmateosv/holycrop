import PhotosUI
import SwiftUI

struct StudioView: View {
    @Environment(Studio.self) private var studio
    @Environment(\.scenePhase) private var phase
    @State private var picked: PhotosPickerItem?

    var body: some View {
        GeometryReader { space in
            let wide = space.size.width > space.size.height
            let layout =
                wide
                ? AnyLayout(HStackLayout(spacing: 0)) : AnyLayout(VStackLayout(spacing: 0))
            layout {
                VStack(spacing: 8) {
                    StatusBar()
                    Pictures(wide: wide)
                    ModelCard()
                }
                .padding(.horizontal, 12)
                .padding(.bottom, 12)
                Controls(wide: wide, picked: $picked)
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

// MARK: Pictures

/// The whole picture with the moving frame, and the vertical result.
private struct Pictures: View {
    @Environment(Studio.self) private var studio
    let wide: Bool

    var body: some View {
        switch studio.source {
        case .none, .starting:
            ProgressView().frame(maxWidth: .infinity, maxHeight: .infinity)
        case .problem(let problem):
            ProblemView(problem: problem)
        case .camera, .clip:
            if let canvas = studio.frame?.canvas, let pipeline = studio.pipeline {
                let upright = canvas.height > canvas.width
                if upright && !wide {
                    StageView(surface: pipeline.stage)
                        .frame(maxWidth: .infinity, maxHeight: .infinity)
                        .overlay(alignment: .bottomTrailing) {
                            result(pipeline).frame(height: 200).padding(10)
                        }
                } else {
                    let layout =
                        wide
                        ? AnyLayout(HStackLayout(spacing: 12))
                        : AnyLayout(VStackLayout(spacing: 12))
                    layout {
                        StageView(surface: pipeline.stage)
                        result(pipeline)
                    }
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
                }
            } else {
                ProgressView().frame(maxWidth: .infinity, maxHeight: .infinity)
            }
        }
    }

    private func result(_ pipeline: LivePipeline) -> some View {
        let size = studio.aspect.outputSize
        return VideoSurfaceView(surface: pipeline.output)
            .aspectRatio(size.width / size.height, contentMode: .fit)
            .clipShape(.rect(cornerRadius: 10))
            .overlay(RoundedRectangle(cornerRadius: 10).stroke(Color.frameGreen, lineWidth: 2))
            .accessibilityElement()
            .accessibilityLabel("Vertical video")
    }
}

/// The source picture. Tap a person to follow them.
private struct StageView: View {
    @Environment(Studio.self) private var studio
    let surface: VideoSurface

    var body: some View {
        if let frame = studio.frame {
            VideoSurfaceView(surface: surface)
                .overlay {
                    Canvas { context, size in draw(frame, in: context, size: size) }
                }
                .overlay {
                    GeometryReader { space in
                        Color.clear.contentShape(.rect).onTapGesture { point in
                            studio.tap(
                                CGPoint(
                                    x: point.x / space.size.width, y: point.y / space.size.height))
                        }
                    }
                }
                .aspectRatio(frame.canvas.width / frame.canvas.height, contentMode: .fit)
                .clipShape(.rect(cornerRadius: 8))
                .accessibilityElement()
                .accessibilityLabel("Whole picture. Tap a person to follow them.")
                .accessibilityAddTraits(.isButton)
        }
    }

    private func draw(_ frame: LivePipeline.Frame, in context: GraphicsContext, size: CGSize) {
        func place(_ r: CGRect) -> CGRect {
            CGRect(
                x: r.minX * size.width, y: r.minY * size.height,
                width: r.width * size.width, height: r.height * size.height)
        }
        let crop = place(frame.viewport)
        var outside = Path(CGRect(origin: .zero, size: size))
        outside.addRect(crop)
        context.fill(outside, with: .color(.black.opacity(0.5)), style: FillStyle(eoFill: true))
        for person in frame.snapshot.people {
            context.stroke(
                Path(roundedRect: place(person.rect), cornerRadius: 5),
                with: .color(person.isTarget ? .frameGreen : .white.opacity(0.75)),
                lineWidth: person.isTarget ? 2.5 : 1.5)
        }
        context.stroke(
            Path(roundedRect: crop.insetBy(dx: 1, dy: 1), cornerRadius: 4),
            with: .color(.frameGreen), lineWidth: 2)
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

// MARK: Status and model

private struct StatusBar: View {
    @Environment(Studio.self) private var studio

    var body: some View {
        HStack(spacing: 8) {
            Circle().fill(color).frame(width: 9, height: 9)
            Text(text).font(.subheadline.weight(.medium)).lineLimit(1).minimumScaleFactor(0.8)
            Spacer()
            if case .recording(let start) = studio.job {
                Circle().fill(Color.zoneRed).frame(width: 9, height: 9)
                Text(start, style: .timer).font(.subheadline.monospacedDigit())
            }
        }
        .frame(minHeight: 30)
        .accessibilityElement(children: .combine)
    }

    private var status: Engine.Status { studio.frame?.snapshot.status ?? .idle }

    private var color: Color {
        guard studio.model == .ready else { return .gray }
        if studio.frame?.snapshot.aiOK == false { return .zoneRed }
        switch status {
        case .locked: return .frameGreen
        case .searching, .fallback: return .ledAmber
        case .idle: return .gray
        }
    }

    private var text: LocalizedStringKey {
        guard studio.model == .ready else { return "Fixed frame: no AI model yet" }
        if studio.frame?.snapshot.aiOK == false { return "The AI model failed on this picture" }
        switch status {
        case .locked: return studio.followsTap ? "Following your choice" : "Following automatically"
        case .searching, .fallback: return "Looking for the person"
        case .idle: return "Nobody in the picture yet"
        }
    }
}

/// Offers the AI model in one tap, from the first launch until it is loaded.
private struct ModelCard: View {
    @Environment(Studio.self) private var studio

    var body: some View {
        switch studio.model {
        case .ready:
            EmptyView()
        case .missing:
            card {
                Text("Holy Crop needs its AI model to follow people.")
                Button {
                    studio.downloadModel()
                } label: {
                    Text("Get the AI model (\(studio.modelMegabytes) MB)")
                        .frame(maxWidth: .infinity)
                }
                .buttonStyle(.borderedProminent)
                .foregroundStyle(.black)
            }
        case .downloading(let done):
            card {
                ProgressView(value: done) { Text("Downloading the AI model…") }
            }
        case .loading:
            card {
                HStack(spacing: 10) {
                    ProgressView()
                    Text("Preparing the AI model…")
                }
            }
        case .failed(let reason):
            card {
                Text("The AI model is not ready.")
                Text(reason).font(.caption).foregroundStyle(.secondary).lineLimit(3)
                Button("Try again") { studio.downloadModel() }.buttonStyle(.bordered)
            }
        }
    }

    private func card(@ViewBuilder _ content: () -> some View) -> some View {
        VStack(alignment: .leading, spacing: 10, content: content)
            .font(.subheadline)
            .padding(12)
            .frame(maxWidth: 460, alignment: .leading)
            .background(Color.panel, in: .rect(cornerRadius: 12))
    }
}

// MARK: Controls

private struct Controls: View {
    @Environment(Studio.self) private var studio
    let wide: Bool
    @Binding var picked: PhotosPickerItem?

    var body: some View {
        let progress: Double? = if case .exporting(let done) = studio.job { done } else { nil }
        VStack(spacing: 12) {
            framing
            buttons
        }
        // Keeps its place, so the pictures do not jump when an export starts.
        .opacity(progress == nil ? 1 : 0)
        .allowsHitTesting(progress == nil)
        .accessibilityHidden(progress != nil)
        .overlay {
            if let progress { exporting(progress) }
        }
        .padding(12)
        .frame(width: wide ? 230 : nil)
        .frame(maxWidth: wide ? nil : .infinity, maxHeight: wide ? .infinity : nil)
        .background(Color.panel.ignoresSafeArea())
    }

    private var framing: some View {
        VStack(spacing: 10) {
            Picker("Shape", selection: binding(studio.aspect, studio.setAspect)) {
                ForEach(Aspect.allCases) { Text($0.label).tag($0) }
            }
            .disabled(studio.job != .idle)
            Picker("Zoom", selection: binding(studio.zoom, studio.setZoom)) {
                Text("1×").tag(1.0)
                Text("1.5×").tag(1.5)
                Text("2×").tag(2.0)
            }
            Button {
                studio.followAutomatically()
            } label: {
                Label("Follow automatically", systemImage: "person.fill.viewfinder")
                    .lineLimit(1)
                    .minimumScaleFactor(0.7)
                    .frame(maxWidth: .infinity)
            }
            .buttonStyle(.bordered)
            .disabled(!studio.followsTap)
        }
        .pickerStyle(.segmented)
        .controlSize(.large)
        .font(.subheadline)
        .frame(maxWidth: 460)
    }

    private var buttons: some View {
        HStack {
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
        .frame(maxWidth: 360)
    }

    @ViewBuilder private var main: some View {
        if studio.job == .saving {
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
                .font(.headline).padding(.horizontal, 6).frame(height: 48)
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

    private func exporting(_ done: Double) -> some View {
        VStack(spacing: 12) {
            ProgressView(value: done) { Text("Making your vertical video…") }
            Button("Cancel", role: .cancel, action: studio.cancelExport).buttonStyle(.bordered)
        }
        .font(.subheadline)
        .frame(maxWidth: 460)
    }

    private func round(_ symbol: String) -> some View {
        Image(systemName: symbol)
            .font(.title3)
            .foregroundStyle(.white)
            .frame(width: 50, height: 50)
            .background(.white.opacity(0.12), in: .circle)
    }

    private func binding<T>(_ value: T, _ set: @escaping (T) -> Void) -> Binding<T> {
        Binding(get: { value }, set: { set($0) })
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
                .padding(.top, 36)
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
