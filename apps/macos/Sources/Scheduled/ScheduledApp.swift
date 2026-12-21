import SwiftUI

@main
struct ScheduledApp: App {
    var body: some Scene {
        WindowGroup("Scheduled") {
            ContentUnavailableView(
                "No workspace connected",
                systemImage: "rectangle.stack",
                description: Text("Connect to a Scheduled installation to begin.")
            )
        }
    }
}
