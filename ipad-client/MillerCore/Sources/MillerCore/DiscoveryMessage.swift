import Foundation

/// Parsed UDP LAN discovery beacon sent by `windows-host/src/discovery.rs`.
/// Format: `MILLER_HOST|v1|<hostname>|<tcp_port>|<width>x<height>@<fps>`
public struct DiscoveryMessage: Sendable, Equatable {
    public let version: String
    public let hostname: String
    public let port: UInt16
    public let resolution: String

    public init(version: String, hostname: String, port: UInt16, resolution: String) {
        self.version = version
        self.hostname = hostname
        self.port = port
        self.resolution = resolution
    }

    public static func parse(_ text: String) -> DiscoveryMessage? {
        let trimmed = text.trimmingCharacters(in: .whitespacesAndNewlines)
        let parts = trimmed.split(separator: "|", omittingEmptySubsequences: false)
        guard parts.count == 5,
              parts[0] == "MILLER_HOST",
              parts[1] == "v1",
              let port = UInt16(parts[3]),
              port > 0,
              !parts[2].isEmpty
        else {
            return nil
        }
        return DiscoveryMessage(
            version: String(parts[1]),
            hostname: String(parts[2]),
            port: port,
            resolution: String(parts[4])
        )
    }
}
