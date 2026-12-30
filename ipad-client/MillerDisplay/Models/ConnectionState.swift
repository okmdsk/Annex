import Combine
import Foundation
import MillerCore

enum TransportKind: String, Equatable {
    case usb = "USB-C"
    case wifi = "Wi-Fi"
}

enum ConnectionPhase: Equatable {
    case idle
    case connecting(target: String)
    case connected(transport: TransportKind, hostLabel: String)
    case failed(message: String)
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
final class ConnectionState: ObservableObject {
    @Published var phase: ConnectionPhase = .idle
    @Published var selectedProfile: DisplayProfile = .native
    @Published var streamConfig: StreamConfigPayload?
    @Published var discoveredHosts: [DiscoveredHost] = []
    @Published var manualAddress: String = ""
    @Published var manualPort: String = "\(MillerWireConstants.defaultTCPPort)"
    @Published var wifiPin: String = ""
    @Published var touchInputEnabled: Bool = true
    @Published var isUSBListenerReady: Bool = false

    // Telemetry
    @Published var rttMs: Double = 0
    @Published var fps: Double = 0
    @Published var bitrateMbps: Double = 0
    @Published var decodedFrames: UInt64 = 0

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
        streamClient.bind(state: self, renderer: metalRenderer)
        hostDiscovery.onHostsChanged = { [weak self] hosts in
            Task { @MainActor in
                self?.discoveredHosts = hosts
            }
        }
        startServices()
    }

    func startServices() {
        hostDiscovery.start()
        streamClient.startUSBListener(port: MillerWireConstants.defaultTCPPort)
    }

    func connectToWiFi(address: String, port: UInt16, label: String? = nil) {
        let trimmed = address.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else {
            phase = .failed(message: "ホストのIPアドレスを入力してください。")
            return
        }
        let pin = wifiPin.trimmingCharacters(in: .whitespacesAndNewlines)
        streamClient.connectWiFi(host: trimmed, port: port, pin: pin, profile: selectedProfile, label: label ?? trimmed)
    }

    func connectManual() {
        let port = UInt16(manualPort.trimmingCharacters(in: .whitespacesAndNewlines)) ?? MillerWireConstants.defaultTCPPort
        connectToWiFi(address: manualAddress, port: port)
    }

    func disconnect() {
        streamClient.disconnectActive()
        streamConfig = nil
        rttMs = 0
        fps = 0
        bitrateMbps = 0
        phase = .idle
    }

    func requestKeyframe() {
        streamClient.requestKeyframe()
    }

    func sendInput(_ event: InputEventPayload) {
        guard touchInputEnabled, isConnected else { return }
        streamClient.sendInput(event)
    }
}
