import SwiftUI

@main
struct HolyCropApp: App {
    @State private var studio = Studio()

    var body: some Scene {
        WindowGroup {
            StudioView()
                .environment(studio)
                .preferredColorScheme(.dark)
                .tint(.frameGreen)
        }
    }
}

extension Color {
    static let studio = Color(red: 0.043, green: 0.051, blue: 0.063)
    static let panel = Color(red: 0.082, green: 0.098, blue: 0.125)
    static let frameGreen = Color(red: 0.133, green: 0.898, blue: 0.518)
    static let zoneRed = Color(red: 1, green: 0.302, blue: 0.31)
    static let ledAmber = Color(red: 1, green: 0.69, blue: 0.125)
}
