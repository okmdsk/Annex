import SwiftUI
import UIKit

@main
struct AnnexDisplayApp: App {
    @Environment(\.scenePhase) private var scenePhase
    @StateObject private var state = ConnectionState()

    var body: some Scene {
        WindowGroup {
            ContentView()
                .environmentObject(state)
                .preferredColorScheme(.dark)
                .onChange(of: state.isConnected) { _, connected in
                    UIApplication.shared.isIdleTimerDisabled = connected
                }
                .onChange(of: scenePhase) { _, newPhase in
                    if newPhase == .active {
                        state.handleBecameActive()
                    }
                }
        }
    }
}
