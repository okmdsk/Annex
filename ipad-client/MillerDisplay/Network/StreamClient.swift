import Foundation
import MillerCore
import Network
import UIKit

/// Dual-transport MillerWire v1 client:
/// - Listens on local TCP port 9876 for incoming USB-C (`usbmuxd`) connections from Windows.
/// - Connects outbound over Wi-Fi (LAN) to the selected Windows host.
final class StreamClient {
    private let networkQueue = DispatchQueue(label: "com.miller.display.network", qos: .userInteractive)
    private let decoder = H264HardwareDecoder()

    private weak var state: ConnectionState?
    private weak var renderer: MetalVideoRenderer?

    private var listener: NWListener?
    private var activeConnection: NWConnection?
    private var activeTransport: TransportKind?
    private var activePin: String = ""
    private var activeHostLabel: String = ""
    private var frameBuffer = PacketFrameBuffer()
    private var pingTimer: DispatchSourceTimer?

    private let sessionStartNs = DispatchTime.now().uptimeNanoseconds
    private var lastFrameCount: UInt64 = 0
    private var bytesInWindow: UInt64 = 0
    private var framesInWindow: UInt64 = 0
    private var statsWindowStart = DispatchTime.now().uptimeNanoseconds

    init() {
        decoder.onKeyframeRequested = { [weak self] in
            self?.requestKeyframe()
        }
    }

    func bind(state: ConnectionState, renderer: MetalVideoRenderer) {
        self.state = state
        self.renderer = renderer
        decoder.onFrameDecoded = { [weak self] pixelBuffer in
            self?.renderer?.enqueue(pixelBuffer: pixelBuffer)
            self?.lastFrameCount &+= 1
        }
    }

    private func makeTCPParameters() -> NWParameters {
        let tcp = NWProtocolTCP.Options()
        tcp.noDelay = true
        tcp.connectionTimeout = 5
        let params = NWParameters(tls: nil, tcp: tcp)
        params.serviceClass = .interactiveVideo
        return params
    }

    private func makeUSBListenerParameters(port: NWEndpoint.Port) -> NWParameters {
        let params = makeTCPParameters()
        params.allowLocalEndpointReuse = true
        params.acceptLocalOnly = true
        params.requiredLocalEndpoint = NWEndpoint.hostPort(
            host: .ipv4(.loopback),
            port: port
        )
        return params
    }

    func startUSBListener(port: UInt16 = MillerWireConstants.defaultTCPPort) {
        networkQueue.async { [weak self] in
            guard let self, self.listener == nil else { return }
            do {
                guard let nwPort = NWEndpoint.Port(rawValue: port) else { return }
                let params = self.makeUSBListenerParameters(port: nwPort)
                let listener = try NWListener(using: params)
                listener.stateUpdateHandler = { [weak self] newState in
                    switch newState {
                    case .ready:
                        Task { @MainActor in
                            self?.state?.isUSBListenerReady = true
                        }
                    case .failed, .cancelled:
                        self?.listener = nil
                        Task { @MainActor in
                            self?.state?.isUSBListenerReady = false
                        }
                    default:
                        Task { @MainActor in
                            self?.state?.isUSBListenerReady = false
                        }
                    }
                }
                listener.newConnectionHandler = { [weak self] conn in
                    self?.handleIncomingUSBConnection(conn)
                }
                listener.start(queue: self.networkQueue)
                self.listener = listener
            } catch {
                Task { @MainActor in
                    self.state?.isUSBListenerReady = false
                }
            }
        }
    }

    private func handleIncomingUSBConnection(_ conn: NWConnection) {
        // USB-C takes priority if a new cable connection arrives while idle or on Wi-Fi
        if activeConnection != nil && activeTransport == .usb {
            conn.cancel()
            return
        }
        teardownActiveConnection()
        activeTransport = .usb
        Task { @MainActor in
            self.state?.phase = .connecting(target: "Windows PC (USB-C)")
        }
        attach(connection: conn, transport: .usb, hostLabel: "Windows PC (USB-C)", pin: "")
    }

    func connectWiFi(host: String, port: UInt16, pin: String, profile: DisplayProfile, label: String) {
        networkQueue.async { [weak self] in
            guard let self, let nwPort = NWEndpoint.Port(rawValue: port) else { return }
            self.teardownActiveConnection()
            Task { @MainActor in
                self.state?.phase = .connecting(target: label)
            }
            let conn = NWConnection(
                host: NWEndpoint.Host(host),
                port: nwPort,
                using: self.makeTCPParameters()
            )
            self.activeTransport = .wifi
            self.attach(connection: conn, transport: .wifi, hostLabel: label, pin: pin, explicitProfile: profile)
        }
    }

    func disconnectActive() {
        networkQueue.async { [weak self] in
            self?.teardownActiveConnection()
        }
    }

    func requestKeyframe() {
        networkQueue.async { [weak self] in
            guard let self else { return }
            let pkt = MillerPacket(msgType: .requestKeyframe, timestampUs: self.monotonicUs())
            self.send(packet: pkt)
        }
    }

    func sendInput(_ event: InputEventPayload) {
        networkQueue.async { [weak self] in
            guard let self else { return }
            let pkt = MillerPacket(
                msgType: .inputEvent,
                timestampUs: self.monotonicUs(),
                payload: event.encode()
            )
            self.send(packet: pkt)
        }
    }

    private func attach(
        connection: NWConnection,
        transport: TransportKind,
        hostLabel: String,
        pin: String,
        explicitProfile: DisplayProfile? = nil
    ) {
        activeConnection = connection
        activePin = pin
        activeHostLabel = hostLabel
        frameBuffer.reset()
        decoder.reset()
        framesInWindow = 0
        bytesInWindow = 0
        statsWindowStart = DispatchTime.now().uptimeNanoseconds

        connection.stateUpdateHandler = { [weak self] newState in
            guard let self else { return }
            switch newState {
            case .ready:
                let profile = explicitProfile ?? self.readCurrentProfile()
                self.sendHello(profile: profile)
                self.receiveNext(on: connection)
            case .failed(let error):
                self.teardownActiveConnection()
                Task { @MainActor in
                    self.state?.streamConfig = nil
                    self.state?.phase = .failed(message: "接続に失敗しました: \(error.localizedDescription)")
                }
            case .cancelled:
                break
            default:
                break
            }
        }
        connection.start(queue: networkQueue)
    }

    private func readCurrentProfile() -> DisplayProfile {
        var profile = DisplayProfile.native
        let sem = DispatchSemaphore(value: 0)
        Task { @MainActor in
            if let s = self.state {
                profile = s.selectedProfile
            }
            sem.signal()
        }
        _ = sem.wait(timeout: .now() + 0.1)
        return profile
    }

    private func teardownActiveConnection() {
        pingTimer?.cancel()
        pingTimer = nil
        if let conn = activeConnection {
            conn.stateUpdateHandler = nil
            conn.cancel()
        }
        activeConnection = nil
        activeTransport = nil
        activePin = ""
        activeHostLabel = ""
        frameBuffer.reset()
        decoder.reset()
    }

    private func sendHello(profile: DisplayProfile) {
        let deviceName = UIDevice.current.name
        let hello = HelloPayload(
            width: profile.width,
            height: profile.height,
            fps: profile.fps,
            deviceName: deviceName
        )
        if let payload = try? hello.encode() {
            let pkt = MillerPacket(msgType: .hello, timestampUs: monotonicUs(), payload: payload)
            send(packet: pkt)
        }
    }

    private func startPingTimer() {
        pingTimer?.cancel()
        let timer = DispatchSource.makeTimerSource(queue: networkQueue)
        timer.schedule(deadline: .now() + 1.0, repeating: 1.0)
        timer.setEventHandler { [weak self] in
            guard let self else { return }
            let ping = MillerPacket(msgType: .ping, timestampUs: self.monotonicUs())
            self.send(packet: ping)
        }
        timer.resume()
        pingTimer = timer
    }

    private func send(packet: MillerPacket) {
        guard let conn = activeConnection, let data = try? packet.encode() else { return }
        conn.send(content: data, completion: .contentProcessed { _ in })
    }

    private func receiveNext(on connection: NWConnection) {
        connection.receive(minimumIncompleteLength: 1, maximumLength: 256 * 1024) { [weak self] data, _, isComplete, error in
            guard let self, self.activeConnection === connection else { return }

            if let data, !data.isEmpty {
                self.frameBuffer.append(data)
                do {
                    while let pkt = try self.frameBuffer.nextPacket() {
                        self.handlePacket(pkt)
                    }
                } catch {
                    self.teardownActiveConnection()
                    Task { @MainActor in
                        self.state?.streamConfig = nil
                        self.state?.phase = .failed(message: "プロトコルエラーで切断しました。")
                    }
                    return
                }
            }

            if isComplete || error != nil {
                self.teardownActiveConnection()
                Task { @MainActor in
                    self.state?.streamConfig = nil
                    self.state?.phase = .idle
                }
                return
            }

            self.receiveNext(on: connection)
        }
    }

    private func handlePacket(_ packet: MillerPacket) {
        switch packet.msgType {
        case .authChallenge:
            guard packet.payload.count == MillerWireConstants.authNonceLength else {
                teardownActiveConnection()
                Task { @MainActor in
                    self.state?.streamConfig = nil
                    self.state?.phase = .failed(message: "認証チャレンジの形式が不正です。")
                }
                return
            }
            guard !activePin.isEmpty else {
                teardownActiveConnection()
                Task { @MainActor in
                    self.state?.streamConfig = nil
                    self.state?.phase = .failed(message: "ホストが Wi-Fi PIN 認証を要求しています。Windows ホストに表示された PIN を入力してから再接続してください。")
                }
                return
            }
            let digest = MillerAuth.computeResponse(pin: activePin, nonce: packet.payload)
            let resp = MillerPacket(msgType: .authResponse, timestampUs: monotonicUs(), payload: digest)
            send(packet: resp)
        case .authResult:
            guard let result = try? AuthResultPayload.decode(from: packet.payload),
                  result.status == MillerWireConstants.authStatusOK
            else {
                teardownActiveConnection()
                Task { @MainActor in
                    self.state?.streamConfig = nil
                    self.state?.phase = .failed(message: "PIN 認証に失敗しました。Windows ホストに表示されている PIN を確認してください。")
                }
                return
            }
        case .streamConfig:
            if let cfg = try? StreamConfigPayload.decode(from: packet.payload) {
                renderer?.setVideoSize(CGSize(width: CGFloat(cfg.width), height: CGFloat(cfg.height)))
                if pingTimer == nil {
                    startPingTimer()
                }
                let transport = activeTransport ?? .wifi
                let label = activeHostLabel
                Task { @MainActor in
                    self.state?.streamConfig = cfg
                    self.state?.phase = .connected(transport: transport, hostLabel: label)
                }
            }
        case .videoFrame:
            bytesInWindow &+= UInt64(packet.payload.count)
            framesInWindow &+= 1
            decoder.decode(annexB: packet.payload, timestampUs: packet.timestampUs)
            updateStatsIfNeeded()
        case .ping:
            let pong = MillerPacket(msgType: .pong, timestampUs: packet.timestampUs)
            send(packet: pong)
        case .pong:
            let nowUs = monotonicUs()
            if nowUs >= packet.timestampUs {
                let rtt = Double(nowUs - packet.timestampUs) / 1000.0
                Task { @MainActor in
                    self.state?.rttMs = rtt
                }
            }
        case .hello, .inputEvent, .requestKeyframe, .authResponse:
            break
        }
    }

    private func updateStatsIfNeeded() {
        let nowNs = DispatchTime.now().uptimeNanoseconds
        let elapsedSec = Double(nowNs - statsWindowStart) / 1_000_000_000.0
        guard elapsedSec >= 1.0 else { return }

        let fps = Double(framesInWindow) / elapsedSec
        let mbps = (Double(bytesInWindow) * 8.0) / (elapsedSec * 1_000_000.0)
        let decoded = lastFrameCount

        framesInWindow = 0
        bytesInWindow = 0
        statsWindowStart = nowNs

        Task { @MainActor in
            self.state?.fps = fps
            self.state?.bitrateMbps = mbps
            self.state?.decodedFrames = decoded
        }
    }

    private func monotonicUs() -> UInt64 {
        (DispatchTime.now().uptimeNanoseconds - sessionStartNs) / 1_000
    }
}
