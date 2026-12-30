import Darwin
import Foundation
import AnnexCore

/// Listens for UDP LAN discovery beacons (`ANNEX_HOST|v1|...`) on port 9877.
final class HostDiscovery {
    var onHostsChanged: (([DiscoveredHost]) -> Void)?

    private let port: UInt16
    private let queue = DispatchQueue(label: "com.annex.display.discovery", qos: .utility)
    private var sock: Int32 = -1
    private var isRunning = false
    private var generation: UInt64 = 0
    private var hosts: [String: DiscoveredHost] = [:]
    private var cleanupTimer: DispatchSourceTimer?

    init(port: UInt16 = AnnexWireConstants.defaultDiscoveryPort) {
        self.port = port
    }

    deinit {
        stop()
    }

    func start() {
        queue.async { [weak self] in
            self?.startOnQueue()
        }
    }

    func stop() {
        queue.async { [weak self] in
            guard let self else { return }
            self.isRunning = false
            self.generation &+= 1
            self.cleanupTimer?.cancel()
            self.cleanupTimer = nil
            if self.sock >= 0 {
                close(self.sock)
                self.sock = -1
            }
        }
    }

    private func startOnQueue() {
        guard !isRunning else { return }
        let fd = socket(AF_INET, SOCK_DGRAM, IPPROTO_UDP)
        guard fd >= 0 else { return }

        var reuse: Int32 = 1
        setsockopt(fd, SOL_SOCKET, SO_REUSEADDR, &reuse, socklen_t(MemoryLayout<Int32>.size))
        setsockopt(fd, SOL_SOCKET, SO_REUSEPORT, &reuse, socklen_t(MemoryLayout<Int32>.size))

        var timeout = timeval(tv_sec: 1, tv_usec: 0)
        setsockopt(fd, SOL_SOCKET, SO_RCVTIMEO, &timeout, socklen_t(MemoryLayout<timeval>.size))

        var addr = sockaddr_in()
        addr.sin_len = UInt8(MemoryLayout<sockaddr_in>.size)
        addr.sin_family = sa_family_t(AF_INET)
        addr.sin_port = port.bigEndian
        addr.sin_addr = in_addr(s_addr: INADDR_ANY.bigEndian)

        let bindResult = withUnsafePointer(to: &addr) {
            $0.withMemoryRebound(to: sockaddr.self, capacity: 1) {
                Darwin.bind(fd, $0, socklen_t(MemoryLayout<sockaddr_in>.size))
            }
        }
        guard bindResult == 0 else {
            close(fd)
            return
        }

        sock = fd
        isRunning = true
        generation &+= 1
        let activeGeneration = generation

        let timer = DispatchSource.makeTimerSource(queue: queue)
        timer.schedule(deadline: .now() + 2.0, repeating: 2.0)
        timer.setEventHandler { [weak self] in
            self?.pruneStale()
        }
        timer.resume()
        cleanupTimer = timer

        DispatchQueue.global(qos: .utility).async { [weak self] in
            self?.receiveLoop(fd: fd, generation: activeGeneration)
        }
    }

    private func receiveLoop(fd: Int32, generation: UInt64) {
        var buffer = [UInt8](repeating: 0, count: 1024)
        var senderAddr = sockaddr_in()
        var addrLen = socklen_t(MemoryLayout<sockaddr_in>.size)

        while true {
            let received = withUnsafeMutablePointer(to: &senderAddr) {
                $0.withMemoryRebound(to: sockaddr.self, capacity: 1) {
                    recvfrom(fd, &buffer, buffer.count, 0, $0, &addrLen)
                }
            }
            if received < 0 {
                let err = errno
                if err == EAGAIN || err == EWOULDBLOCK || err == EINTR {
                    if !isRunning { break }
                    continue
                }
                break
            }
            guard received > 0 else { continue }
            guard let text = String(bytes: buffer[0..<received], encoding: .utf8),
                  let beacon = DiscoveryMessage.parse(text)
            else { continue }

            var ipBuf = [CChar](repeating: 0, count: Int(INET_ADDRSTRLEN))
            var sinAddr = senderAddr.sin_addr
            guard inet_ntop(AF_INET, &sinAddr, &ipBuf, socklen_t(INET_ADDRSTRLEN)) != nil else { continue }
            let ipString = String(cString: ipBuf)

            let host = DiscoveredHost(
                hostname: beacon.hostname,
                address: ipString,
                port: beacon.port,
                resolution: beacon.resolution,
                lastSeen: Date()
            )
            queue.async { [weak self] in
                guard let self, self.isRunning, self.generation == generation else { return }
                self.hosts[host.id] = host
                self.emitHosts()
            }
        }
    }

    private func pruneStale() {
        let cutoff = Date().addingTimeInterval(-6.0)
        let before = hosts.count
        hosts = hosts.filter { $0.value.lastSeen >= cutoff }
        if hosts.count != before {
            emitHosts()
        }
    }

    private func emitHosts() {
        let sorted = hosts.values.sorted { $0.hostname.localizedCaseInsensitiveCompare($1.hostname) == .orderedAscending }
        onHostsChanged?(sorted)
    }
}
