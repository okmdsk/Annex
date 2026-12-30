import SwiftUI
import UIKit

@main
struct MillerDisplayApp: App {
    @StateObject private var state = ConnectionState()

    var body: some Scene {
        WindowGroup {
            ContentView()
                .environmentObject(state)
                .preferredColorScheme(.dark)
                .onChange(of: state.isConnected) { _, connected in
                    UIApplication.shared.isIdleTimerDisabled = connected
                }
        }
    }
}
