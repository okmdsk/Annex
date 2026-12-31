import Combine
import Foundation
import AnnexCore

enum TransportKind: String, Equatable {
    case usb = "USB-C"
    case wifi = "Wi-Fi"
}

enum ConnectionError: Equatable {
    case emptyHostAddress
    case connectionFailed(detail: String)
    case protocolError
    case invalidAuthChallenge
    case pinRequired
    case pinAuthFailed

    func localizedMessage(using strings: AppStrings) -> String {
        switch self {
        case .emptyHostAddress:
            return strings.errorEmptyHostAddress
        case .connectionFailed(let detail):
            return strings.errorConnectionFailed(detail)
        case .protocolError:
            return strings.errorProtocolError
        case .invalidAuthChallenge:
            return strings.errorInvalidAuthChallenge
        case .pinRequired:
            return strings.errorPinRequired
        case .pinAuthFailed:
            return strings.errorPinAuthFailed
        }
    }
}

enum ConnectionPhase: Equatable {
    case idle
    case connecting(target: String)
    case connected(transport: TransportKind, hostLabel: String)
    case failed(ConnectionError)
}

struct DiscoveredHost: Identifiable, Equatable, Hashable {
    var id: String { "\(address):\(port)" }
    let hostname: String
    let address: String
    let port: UInt16
    let resolution: String
    var lastSeen: Date
}

@MainActor
final class StreamTelemetry: ObservableObject {
    @Published var rttMs: Double = 0
    @Published var fps: Double = 0
    @Published var bitrateMbps: Double = 0
    @Published var decodedFrames: UInt64 = 0

    func reset() {
        rttMs = 0
        fps = 0
        bitrateMbps = 0
        decodedFrames = 0
    }
}

@MainActor
final class ConnectionState: ObservableObject {
    @Published var phase: ConnectionPhase = .idle {
        didSet {
            updateDiscoveryState()
        }
    }
    @Published var selectedProfile: DisplayProfile = .native
    @Published var streamConfig: StreamConfigPayload?
    @Published var discoveredHosts: [DiscoveredHost] = []
    @Published var manualAddress: String = ""
    @Published var manualPort: String = "\(AnnexWireConstants.defaultTCPPort)"
    @Published var wifiPin: String = ""
    @Published var touchInputEnabled: Bool = true
    @Published var isUSBListenerReady: Bool = false
    @Published var language: AppLanguage = AppLanguage.load() {
        didSet {
            language.save()
        }
    }

    var strings: AppStrings {
        AppStrings(language: language)
    }

    let telemetry = StreamTelemetry()
    let streamClient = StreamClient()
    let hostDiscovery = HostDiscovery()
    let metalRenderer = MetalVideoRenderer()

    private var cancellables = Set<AnyCancellable>()

    var isConnected: Bool {
        if case .connected = phase { return true }
        return false
    }

    var activeTransport: TransportKind? {
        if case .connected(let transport, _) = phase { return transport }
        return nil
    }

    init() {
        streamClient.bind(state: self, telemetry: telemetry, renderer: metalRenderer)
        hostDiscovery.onHostsChanged = { [weak self] hosts in
            Task { @MainActor in
                self?.discoveredHosts = hosts
            }
        }
        startServices()
    }

    func startServices() {
        updateDiscoveryState()
        streamClient.startUSBListener(port: AnnexWireConstants.defaultTCPPort)
    }

    private func updateDiscoveryState() {
        switch phase {
        case .connecting, .connected:
            hostDiscovery.stop()
        case .idle, .failed:
            hostDiscovery.start()
        }
    }

    func connectToWiFi(address: String, port: UInt16, label: String? = nil) {
        let trimmed = address.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else {
            phase = .failed(.emptyHostAddress)
            return
        }
        let pin = wifiPin.trimmingCharacters(in: .whitespacesAndNewlines)
        streamClient.connectWiFi(host: trimmed, port: port, pin: pin, profile: selectedProfile, label: label ?? trimmed)
    }

    func connectManual() {
        let port = UInt16(manualPort.trimmingCharacters(in: .whitespacesAndNewlines)) ?? AnnexWireConstants.defaultTCPPort
        connectToWiFi(address: manualAddress, port: port)
    }

    func disconnect() {
        streamClient.disconnectActive()
        streamConfig = nil
        telemetry.reset()
        phase = .idle
    }

    func requestKeyframe() {
        streamClient.requestKeyframe(force: true)
    }

    func handleBecameActive() {
        streamClient.ensureUSBListenerRunning()
    }

    func sendInput(_ event: InputEventPayload) {
        guard touchInputEnabled, isConnected else { return }
        streamClient.sendInput(event)
    }
}
