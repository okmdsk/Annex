import Foundation
import AnnexCore
import Network
import UIKit

private struct PendingVideoFrame {
    let data: Data
    let timestampUs: UInt64
    let codec: UInt8
}

/// Dual-transport AnnexWire v1 client with separated receive, decode, and input-send queues:
/// - Listens on local TCP port 9876 for incoming USB-C (`usbmuxd`) connections from Windows.
/// - Connects outbound over Wi-Fi (LAN) to the selected Windows host.
final class StreamClient {
    private static let livenessTimeoutNs: UInt64 = 5_000_000_000 // 5 seconds
    private static let keyframeDebounceNs: UInt64 = 250_000_000 // 250 ms

    private let networkQueue = DispatchQueue(label: "com.annex.display.network", qos: .userInteractive)
    private let decodeQueue = DispatchQueue(label: "com.annex.display.decode", qos: .userInteractive)
    private let sendQueue = DispatchQueue(label: "com.annex.display.send", qos: .userInteractive)
    private let decoder = H264HardwareDecoder()

    private weak var state: ConnectionState?
    private weak var telemetry: StreamTelemetry?
    private weak var renderer: MetalVideoRenderer?

    private var listener: NWListener?
    private var usbListenerPort: UInt16 = AnnexWireConstants.defaultTCPPort
    private var listenerRestartScheduled = false

    private var activeConnection: NWConnection?
    private let connectionLock = NSLock()
    private var outboundConnection: NWConnection?

    private let decodeLock = NSLock()
    private var pendingFrames: [PendingVideoFrame] = []
    private var pendingFrameHead = 0
    private var decodeScheduled = false
    private var decodeGeneration: UInt64 = 0

    private let statsLock = NSLock()
    private var lastFrameCount: UInt64 = 0
    private var lastInboundActivityNs: UInt64 = DispatchTime.now().uptimeNanoseconds

    private var activeTransport: TransportKind?
    private var activeCodec: UInt8 = AnnexWireConstants.codecH264AnnexB
    private var activePin: String = ""
    private var activeHostLabel: String = ""
    private var frameBuffer = PacketFrameBuffer()
    private var pingTimer: DispatchSourceTimer?
    private var lastKeyframeRequestNs: UInt64 = 0

    private let sessionStartNs = DispatchTime.now().uptimeNanoseconds
    private var bytesInWindow: UInt64 = 0
    private var framesInWindow: UInt64 = 0
    private var statsWindowStart = DispatchTime.now().uptimeNanoseconds

    init() {
        decoder.onKeyframeRequested = { [weak self] in
            self?.requestKeyframe()
        }
    }

    func bind(state: ConnectionState, telemetry: StreamTelemetry, renderer: MetalVideoRenderer) {
        self.state = state
        self.telemetry = telemetry
        self.renderer = renderer
        decoder.onFrameDecoded = { [weak self] pixelBuffer in
            guard let self else { return }
            self.renderer?.enqueue(pixelBuffer: pixelBuffer)
            self.statsLock.lock()
            self.lastFrameCount &+= 1
            self.statsLock.unlock()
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

    func startUSBListener(port: UInt16 = AnnexWireConstants.defaultTCPPort) {
        networkQueue.async { [weak self] in
            guard let self else { return }
            self.usbListenerPort = port
            guard self.listener == nil else { return }
            self.startUSBListenerOnNetworkQueue(port: port)
        }
    }

    func ensureUSBListenerRunning() {
        networkQueue.async { [weak self] in
            guard let self else { return }
            if self.listener == nil {
                self.startUSBListenerOnNetworkQueue(port: self.usbListenerPort)
            }
            if self.activeConnection != nil {
                self.requestKeyframe(force: true)
            }
        }
    }

    private func startUSBListenerOnNetworkQueue(port: UInt16) {
        guard listener == nil else { return }
        do {
            guard let nwPort = NWEndpoint.Port(rawValue: port) else { return }
            let params = makeUSBListenerParameters(port: nwPort)
            let listener = try NWListener(using: params)
            listener.stateUpdateHandler = { [weak self] newState in
                guard let self else { return }
                switch newState {
                case .ready:
                    self.listenerRestartScheduled = false
                    Task { @MainActor in
                        self.state?.isUSBListenerReady = true
                    }
                case .failed, .cancelled:
                    self.listener = nil
                    Task { @MainActor in
                        self.state?.isUSBListenerReady = false
                    }
                    self.scheduleUSBListenerRestart()
                default:
                    Task { @MainActor in
                        self.state?.isUSBListenerReady = false
                    }
                }
            }
            listener.newConnectionHandler = { [weak self] conn in
                self?.handleIncomingUSBConnection(conn)
            }
            listener.start(queue: networkQueue)
            self.listener = listener
        } catch {
            Task { @MainActor in
                self.state?.isUSBListenerReady = false
            }
            scheduleUSBListenerRestart()
        }
    }

    private func scheduleUSBListenerRestart() {
        guard !listenerRestartScheduled else { return }
        listenerRestartScheduled = true
        networkQueue.asyncAfter(deadline: .now() + 1.0) { [weak self] in
            guard let self else { return }
            self.listenerRestartScheduled = false
            guard self.listener == nil else { return }
            self.startUSBListenerOnNetworkQueue(port: self.usbListenerPort)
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

    func requestKeyframe(force: Bool = false) {
        sendQueue.async { [weak self] in
            guard let self else { return }
            let nowNs = DispatchTime.now().uptimeNanoseconds
            if !force && nowNs >= self.lastKeyframeRequestNs && (nowNs - self.lastKeyframeRequestNs) < Self.keyframeDebounceNs {
                return
            }
            self.lastKeyframeRequestNs = nowNs
            let pkt = AnnexPacket(msgType: .requestKeyframe, timestampUs: self.monotonicUs())
            self.send(packet: pkt)
        }
    }

    func sendInput(_ event: InputEventPayload) {
        sendQueue.async { [weak self] in
            guard let self else { return }
            let pkt = AnnexPacket(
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
        connectionLock.lock()
        outboundConnection = connection
        connectionLock.unlock()

        activeCodec = AnnexWireConstants.codecH264AnnexB
        activePin = pin
        activeHostLabel = hostLabel
        frameBuffer.reset()
        resetDecoderPipeline()
        framesInWindow = 0
        bytesInWindow = 0
        let nowNs = DispatchTime.now().uptimeNanoseconds
        statsWindowStart = nowNs
        touchInboundActivity(nowNs: nowNs)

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
                    self.state?.phase = .failed(.connectionFailed(detail: error.localizedDescription))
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

        connectionLock.lock()
        outboundConnection = nil
        connectionLock.unlock()

        if let conn = activeConnection {
            conn.stateUpdateHandler = nil
            conn.cancel()
        }
        activeConnection = nil
        activeTransport = nil
        activeCodec = AnnexWireConstants.codecH264AnnexB
        activePin = ""
        activeHostLabel = ""
        frameBuffer.reset()
        resetDecoderPipeline()
        renderer?.clear()
    }

    private func touchInboundActivity(nowNs: UInt64 = DispatchTime.now().uptimeNanoseconds) {
        statsLock.lock()
        lastInboundActivityNs = nowNs
        statsLock.unlock()
    }

    private func readLastInboundActivityNs() -> UInt64 {
        statsLock.lock()
        let v = lastInboundActivityNs
        statsLock.unlock()
        return v
    }

    private func resetDecoderPipeline() {
        decodeLock.lock()
        decodeGeneration &+= 1
        pendingFrames.removeAll(keepingCapacity: true)
        pendingFrameHead = 0
        decodeScheduled = false
        decodeLock.unlock()

        decodeQueue.async { [weak self] in
            self?.decoder.reset()
        }
    }

    private func enqueueVideoFrame(_ data: Data, timestampUs: UInt64, isKeyframe: Bool, codec: UInt8) {
        var shouldSchedule = false
        var generation: UInt64 = 0

        decodeLock.lock()
        if isKeyframe {
            // Drop any stale queued frames so the decoder jumps straight to the newest IDR.
            pendingFrames.removeAll(keepingCapacity: true)
            pendingFrameHead = 0
        }
        pendingFrames.append(PendingVideoFrame(data: data, timestampUs: timestampUs, codec: codec))
        if !decodeScheduled {
            decodeScheduled = true
            shouldSchedule = true
            generation = decodeGeneration
        }
        decodeLock.unlock()

        if shouldSchedule {
            decodeQueue.async { [weak self] in
                self?.drainDecodeQueue(generation: generation)
            }
        }
    }

    private func drainDecodeQueue(generation: UInt64) {
        while true {
            decodeLock.lock()
            guard generation == decodeGeneration else {
                decodeLock.unlock()
                return
            }
            guard pendingFrameHead < pendingFrames.count else {
                pendingFrames.removeAll(keepingCapacity: true)
                pendingFrameHead = 0
                decodeScheduled = false
                decodeLock.unlock()
                return
            }
            let frame = pendingFrames[pendingFrameHead]
            pendingFrameHead += 1
            if pendingFrameHead == pendingFrames.count {
                pendingFrames.removeAll(keepingCapacity: true)
                pendingFrameHead = 0
            }
            decodeLock.unlock()

            decoder.decode(annexB: frame.data, timestampUs: frame.timestampUs, codec: frame.codec)
        }
    }

    private func sendHello(profile: DisplayProfile) {
        let deviceName = UIDevice.current.name
        var flags: UInt8 = AnnexWireConstants.helloFlagSupportsCursor
        if H264HardwareDecoder.supportsHardwareHEVC {
            flags |= AnnexWireConstants.helloFlagSupportsHEVC
        }
        let hello = HelloPayload(
            width: profile.width,
            height: profile.height,
            fps: profile.fps,
            deviceName: deviceName
        )
        if let payload = try? hello.encode() {
            let pkt = AnnexPacket(msgType: .hello, flags: flags, timestampUs: monotonicUs(), payload: payload)
            enqueueSend(packet: pkt)
        }
    }

    private func startPingTimer() {
        pingTimer?.cancel()
        let timer = DispatchSource.makeTimerSource(queue: sendQueue)
        timer.schedule(deadline: .now() + 1.0, repeating: 1.0)
        timer.setEventHandler { [weak self] in
            guard let self else { return }
            let nowNs = DispatchTime.now().uptimeNanoseconds
            let lastRx = self.readLastInboundActivityNs()
            if nowNs > lastRx && (nowNs - lastRx) > Self.livenessTimeoutNs {
                self.networkQueue.async { [weak self] in
                    guard let self, self.activeConnection != nil else { return }
                    self.teardownActiveConnection()
                    Task { @MainActor in
                        self.state?.streamConfig = nil
                        self.state?.telemetry.reset()
                        self.state?.phase = .idle
                    }
                }
                return
            }
            let ping = AnnexPacket(msgType: .ping, timestampUs: self.monotonicUs())
            self.send(packet: ping)
        }
        timer.resume()
        pingTimer = timer
    }

    private func enqueueSend(packet: AnnexPacket) {
        sendQueue.async { [weak self] in
            self?.send(packet: packet)
        }
    }

    private func send(packet: AnnexPacket) {
        connectionLock.lock()
        let conn = outboundConnection
        connectionLock.unlock()
        guard let conn, let data = try? packet.encode() else { return }
        conn.send(content: data, completion: .contentProcessed { [weak self] error in
            guard let self, error != nil else { return }
            self.networkQueue.async { [weak self] in
                guard let self, self.activeConnection === conn else { return }
                self.teardownActiveConnection()
                Task { @MainActor in
                    self.state?.streamConfig = nil
                    self.state?.telemetry.reset()
                    self.state?.phase = .idle
                }
            }
        })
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
                        self.state?.phase = .failed(.protocolError)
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

    private func handlePacket(_ packet: AnnexPacket) {
        touchInboundActivity()
        switch packet.msgType {
        case .authChallenge:
            guard packet.payload.count == AnnexWireConstants.authNonceLength else {
                teardownActiveConnection()
                Task { @MainActor in
                    self.state?.streamConfig = nil
                    self.state?.phase = .failed(.invalidAuthChallenge)
                }
                return
            }
            guard !activePin.isEmpty else {
                teardownActiveConnection()
                Task { @MainActor in
                    self.state?.streamConfig = nil
                    self.state?.phase = .failed(.pinRequired)
                }
                return
            }
            let digest = AnnexAuth.computeResponse(pin: activePin, nonce: packet.payload)
            let resp = AnnexPacket(msgType: .authResponse, timestampUs: monotonicUs(), payload: digest)
            enqueueSend(packet: resp)
        case .authResult:
            guard let result = try? AuthResultPayload.decode(from: packet.payload),
                  result.status == AnnexWireConstants.authStatusOK
            else {
                teardownActiveConnection()
                Task { @MainActor in
                    self.state?.streamConfig = nil
                    self.state?.phase = .failed(.pinAuthFailed)
                }
                return
            }
        case .streamConfig:
            if let cfg = try? StreamConfigPayload.decode(from: packet.payload) {
                activeCodec = cfg.codec
                renderer?.setVideoSize(CGSize(width: CGFloat(cfg.width), height: CGFloat(cfg.height)))
                touchInboundActivity()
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
            let isKeyframe = (packet.flags & AnnexWireConstants.videoFlagKeyframe) != 0
            enqueueVideoFrame(packet.payload, timestampUs: packet.timestampUs, isKeyframe: isKeyframe, codec: activeCodec)
            updateStatsIfNeeded()
        case .cursorShape:
            if let shape = try? CursorShapePayload.decode(from: packet.payload) {
                renderer?.updateCursorShape(shape)
            }
        case .cursorPos:
            if let pos = try? CursorPosPayload.decode(from: packet.payload) {
                renderer?.updateCursorPosition(pos)
            }
        case .ping:
            let pong = AnnexPacket(msgType: .pong, timestampUs: packet.timestampUs)
            enqueueSend(packet: pong)
        case .pong:
            let nowUs = monotonicUs()
            if nowUs >= packet.timestampUs {
                let rtt = Double(nowUs - packet.timestampUs) / 1000.0
                Task { @MainActor in
                    self.telemetry?.rttMs = rtt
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
        statsLock.lock()
        let decoded = lastFrameCount
        statsLock.unlock()

        framesInWindow = 0
        bytesInWindow = 0
        statsWindowStart = nowNs

        Task { @MainActor in
            self.telemetry?.fps = fps
            self.telemetry?.bitrateMbps = mbps
            self.telemetry?.decodedFrames = decoded
        }
    }

    private func monotonicUs() -> UInt64 {
        (DispatchTime.now().uptimeNanoseconds - sessionStartNs) / 1_000
    }
}
