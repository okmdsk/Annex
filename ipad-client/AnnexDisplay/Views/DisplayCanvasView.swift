import AnnexCore
import SwiftUI

struct DisplayCanvasView: View {
    @EnvironmentObject private var state: ConnectionState
    @State private var hudExpanded = false
    private let appVersion = AppVersion.current

    private var videoSize: CGSize {
        if let cfg = state.streamConfig {
            return CGSize(width: CGFloat(cfg.width), height: CGFloat(cfg.height))
        }
        return CGSize(width: CGFloat(state.selectedProfile.width), height: CGFloat(state.selectedProfile.height))
    }

    var body: some View {
        ZStack(alignment: .topTrailing) {
            Color.black.ignoresSafeArea()

            MetalVideoView(renderer: state.metalRenderer)
                .ignoresSafeArea()

            if state.touchInputEnabled {
                TouchOverlayView(videoSize: videoSize) { event in
                    state.sendInput(event)
                }
                .ignoresSafeArea()
            }

            floatingHUD
                .padding(.top, 12)
                .padding(.trailing, 14)
        }
        .statusBarHidden(true)
        .persistentSystemOverlays(.hidden)
    }

    private var floatingHUD: some View {
        let s = state.strings
        return HStack(spacing: 10) {
            if hudExpanded {
                HStack(spacing: 12) {
                    // Transport badge
                    Label(
                        state.activeTransport?.rawValue ?? s.hudConnectedFallback,
                        systemImage: state.activeTransport == .usb ? "cable.connector" : "wifi"
                    )
                    .font(.caption.weight(.semibold))
                    .padding(.horizontal, 8)
                    .padding(.vertical, 4)
                    .background(state.activeTransport == .usb ? Color.green.opacity(0.28) : Color.blue.opacity(0.28))
                    .clipShape(Capsule())

                    // Resolution & stats
                    if let cfg = state.streamConfig {
                        Text("\(cfg.width)×\(cfg.height)")
                            .font(.caption.monospacedDigit())
                            .lineLimit(1)
                            .fixedSize()
                        Text(cfg.codec == AnnexWireConstants.codecHEVCAnnexB ? "HEVC" : "H.264")
                            .font(.caption2.monospaced().weight(.semibold))
                            .foregroundStyle(.secondary)
                            .lineLimit(1)
                            .fixedSize()
                    }
                    HUDTelemetryView(telemetry: state.telemetry)

                    Text(appVersion.displayString)
                        .font(.caption2.monospaced())
                        .foregroundStyle(.secondary)
                        .lineLimit(1)
                        .fixedSize()

                    Divider().frame(height: 16)

                    // Force keyframe
                    Button {
                        state.requestKeyframe()
                    } label: {
                        Image(systemName: "arrow.clockwise")
                    }
                    .help(s.hudRequestKeyframe)

                    // Toggle touch input
                    Button {
                        state.touchInputEnabled.toggle()
                    } label: {
                        Image(systemName: state.touchInputEnabled ? "hand.tap.fill" : "hand.raised.slash")
                            .foregroundStyle(state.touchInputEnabled ? .white : .secondary)
                    }
                    .help(s.hudToggleTouchInput)

                    // Toggle language
                    Button {
                        state.language = state.language.toggled
                    } label: {
                        Text(state.language.shortLabel)
                            .font(.caption2.weight(.semibold))
                            .lineLimit(1)
                            .fixedSize()
                            .padding(.horizontal, 6)
                            .padding(.vertical, 3)
                            .background(Color.white.opacity(0.14), in: Capsule())
                    }
                    .help(s.hudToggleLanguage)

                    // Disconnect
                    Button(role: .destructive) {
                        state.disconnect()
                    } label: {
                        Image(systemName: "xmark.circle.fill")
                            .foregroundStyle(.red)
                    }
                    .help(s.hudDisconnect)
                }
                .transition(.move(edge: .trailing).combined(with: .opacity))
            }

            Button {
                withAnimation(.spring(response: 0.28, dampingFraction: 0.8)) {
                    hudExpanded.toggle()
                }
            } label: {
                HStack(spacing: 4) {
                    Circle()
                        .fill(state.activeTransport == .usb ? Color.green : Color.blue)
                        .frame(width: 7, height: 7)
                    Image(systemName: hudExpanded ? "chevron.right" : "slider.horizontal.3")
                        .font(.caption.weight(.semibold))
                }
                .padding(.horizontal, 10)
                .padding(.vertical, 6)
            }
        }
        .foregroundStyle(.white)
        .padding(.horizontal, hudExpanded ? 12 : 4)
        .padding(.vertical, hudExpanded ? 6 : 2)
        .background(.ultraThinMaterial, in: Capsule())
        .overlay(Capsule().strokeBorder(Color.white.opacity(0.16), lineWidth: 0.5))
    }
}

private struct HUDTelemetryView: View {
    @ObservedObject var telemetry: StreamTelemetry

    var body: some View {
        HStack(spacing: 12) {
            Text(String(format: "%.0f fps", telemetry.fps))
                .font(.caption.monospacedDigit())
                .lineLimit(1)
                .fixedSize()
            Text(String(format: "%.1f ms", telemetry.rttMs))
                .font(.caption.monospacedDigit())
                .foregroundStyle(telemetry.rttMs < 15 ? .green : (telemetry.rttMs < 35 ? .yellow : .orange))
                .lineLimit(1)
                .fixedSize()
        }
    }
}
