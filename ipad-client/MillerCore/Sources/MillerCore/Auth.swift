import CryptoKit
import Foundation

/// HMAC-SHA256 challenge-response authentication helpers matching `windows-host/src/auth.rs`.
public enum MillerAuth {
    public static let domainPrefix = Data("MillerWire-v1-Auth:".utf8)

    /// Computes `HMAC-SHA256(pin, "MillerWire-v1-Auth:" || nonce)`.
    public static func computeResponse(pin: String, nonce: Data) -> Data {
        var message = Data(capacity: domainPrefix.count + nonce.count)
        message.append(domainPrefix)
        message.append(nonce)
        let key = SymmetricKey(data: Data(pin.utf8))
        let mac = HMAC<SHA256>.authenticationCode(for: message, using: key)
        return Data(mac)
    }
}
