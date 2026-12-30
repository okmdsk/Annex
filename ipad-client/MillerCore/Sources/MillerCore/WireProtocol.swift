import Foundation

/// MillerWire v1 binary framing protocol (big-endian).
/// Must stay byte-for-byte identical with `windows-host/src/protocol.rs`.
public enum MillerWireConstants {
    public static let magic: [UInt8] = [0x4D, 0x4C, 0x52, 0x31] // "MLR1"
    public static let headerLength: Int = 20
    public static let maxPayloadLength: Int = 16 * 1024 * 1024 // 16 MiB
    public static let codecH264AnnexB: UInt8 = 0
    public static let defaultTCPPort: UInt16 = 9876
    public static let defaultDiscoveryPort: UInt16 = 9877

    public static let videoFlagKeyframe: UInt8 = 0x01
    public static let videoFlagHasSpsPps: UInt8 = 0x02

    public static let authNonceLength: Int = 32
    public static let authStatusOK: UInt8 = 0
    public static let authStatusFailed: UInt8 = 1
}

public enum MillerMessageType: UInt8, Sendable, Equatable {
    case hello = 0x01
    case streamConfig = 0x02
    case videoFrame = 0x03
    case inputEvent = 0x04
    case ping = 0x05
    case pong = 0x06
    case requestKeyframe = 0x07
    case authChallenge = 0x08
    case authResponse = 0x09
    case authResult = 0x0A
}

public enum MillerWireError: Error, Sendable, Equatable {
    case invalidMagic([UInt8])
    case unknownMessageType(UInt8)
    case payloadTooLarge(Int)
    case payloadTooShort(expected: Int, actual: Int)
    case payloadLengthMismatch(expected: Int, actual: Int)
    case invalidUTF8
    case unknownInputKind(UInt8)
}

public struct MillerPacket: Sendable, Equatable {
    public var msgType: MillerMessageType
    public var flags: UInt8
    public var timestampUs: UInt64
    public var payload: Data

    public init(msgType: MillerMessageType, flags: UInt8 = 0, timestampUs: UInt64 = 0, payload: Data = Data()) {
        self.msgType = msgType
        self.flags = flags
        self.timestampUs = timestampUs
        self.payload = payload
    }

    public func encode() throws -> Data {
        guard payload.count <= MillerWireConstants.maxPayloadLength else {
            throw MillerWireError.payloadTooLarge(payload.count)
        }
        var out = Data(capacity: MillerWireConstants.headerLength + payload.count)
        out.append(contentsOf: MillerWireConstants.magic)
        out.append(msgType.rawValue)
        out.append(flags)
        out.append(0) // reserved high
        out.append(0) // reserved low
        appendBE(&out, timestampUs)
        appendBE(&out, UInt32(payload.count))
        out.append(payload)
        return out
    }
}

public struct HelloPayload: Sendable, Equatable {
    public var width: UInt16
    public var height: UInt16
    public var fps: UInt8
    public var codec: UInt8
    public var deviceName: String

    public init(width: UInt16, height: UInt16, fps: UInt8, codec: UInt8 = MillerWireConstants.codecH264AnnexB, deviceName: String) {
        self.width = width
        self.height = height
        self.fps = fps
        self.codec = codec
        self.deviceName = deviceName
    }

    public func encode() throws -> Data {
        let nameBytes = Array(deviceName.utf8)
        guard nameBytes.count <= Int(UInt16.max) else {
            throw MillerWireError.payloadTooLarge(nameBytes.count)
        }
        var out = Data(capacity: 8 + nameBytes.count)
        appendBE(&out, width)
        appendBE(&out, height)
        out.append(fps)
        out.append(codec)
        appendBE(&out, UInt16(nameBytes.count))
        out.append(contentsOf: nameBytes)
        return out
    }

    public static func decode(from data: Data) throws -> HelloPayload {
        guard data.count >= 8 else {
            throw MillerWireError.payloadTooShort(expected: 8, actual: data.count)
        }
        let bytes = Array(data)
        let width = readU16BE(bytes, 0)
        let height = readU16BE(bytes, 2)
        let fps = bytes[4]
        let codec = bytes[5]
        let nameLen = Int(readU16BE(bytes, 6))
        guard bytes.count == 8 + nameLen else {
            throw MillerWireError.payloadLengthMismatch(expected: 8 + nameLen, actual: bytes.count)
        }
        guard let name = String(bytes: bytes[8..<(8 + nameLen)], encoding: .utf8) else {
            throw MillerWireError.invalidUTF8
        }
        return HelloPayload(width: width, height: height, fps: fps, codec: codec, deviceName: name)
    }
}

public struct StreamConfigPayload: Sendable, Equatable {
    public var width: UInt16
    public var height: UInt16
    public var fps: UInt8
    public var codec: UInt8
    public var bitrateKbps: UInt32
    public var monitorIndex: UInt8
    public var monitorName: String

    public init(
        width: UInt16,
        height: UInt16,
        fps: UInt8,
        codec: UInt8 = MillerWireConstants.codecH264AnnexB,
        bitrateKbps: UInt32,
        monitorIndex: UInt8,
        monitorName: String
    ) {
        self.width = width
        self.height = height
        self.fps = fps
        self.codec = codec
        self.bitrateKbps = bitrateKbps
        self.monitorIndex = monitorIndex
        self.monitorName = monitorName
    }

    public func encode() throws -> Data {
        let nameBytes = Array(monitorName.utf8)
        guard nameBytes.count <= Int(UInt16.max) else {
            throw MillerWireError.payloadTooLarge(nameBytes.count)
        }
        var out = Data(capacity: 13 + nameBytes.count)
        appendBE(&out, width)
        appendBE(&out, height)
        out.append(fps)
        out.append(codec)
        appendBE(&out, bitrateKbps)
        out.append(monitorIndex)
        appendBE(&out, UInt16(nameBytes.count))
        out.append(contentsOf: nameBytes)
        return out
    }

    public static func decode(from data: Data) throws -> StreamConfigPayload {
        guard data.count >= 13 else {
            throw MillerWireError.payloadTooShort(expected: 13, actual: data.count)
        }
        let bytes = Array(data)
        let width = readU16BE(bytes, 0)
        let height = readU16BE(bytes, 2)
        let fps = bytes[4]
        let codec = bytes[5]
        let bitrateKbps = readU32BE(bytes, 6)
        let monitorIndex = bytes[10]
        let nameLen = Int(readU16BE(bytes, 11))
        guard bytes.count == 13 + nameLen else {
            throw MillerWireError.payloadLengthMismatch(expected: 13 + nameLen, actual: bytes.count)
        }
        guard let monitorName = String(bytes: bytes[13..<(13 + nameLen)], encoding: .utf8) else {
            throw MillerWireError.invalidUTF8
        }
        return StreamConfigPayload(
            width: width,
            height: height,
            fps: fps,
            codec: codec,
            bitrateKbps: bitrateKbps,
            monitorIndex: monitorIndex,
            monitorName: monitorName
        )
    }
}

public enum InputEventKind: UInt8, Sendable, Equatable {
    case move = 1
    case down = 2
    case up = 3
    case scroll = 4
}

public struct InputEventPayload: Sendable, Equatable {
    public static let encodedLength = 9

    public var kind: InputEventKind
    public var x: UInt16
    public var y: UInt16
    public var arg1: Int16
    public var arg2: Int16

    public init(kind: InputEventKind, x: UInt16, y: UInt16, arg1: Int16 = 0, arg2: Int16 = 0) {
        self.kind = kind
        self.x = x
        self.y = y
        self.arg1 = arg1
        self.arg2 = arg2
    }

    public func encode() -> Data {
        var out = Data(capacity: Self.encodedLength)
        out.append(kind.rawValue)
        appendBE(&out, x)
        appendBE(&out, y)
        appendBE(&out, UInt16(bitPattern: arg1))
        appendBE(&out, UInt16(bitPattern: arg2))
        return out
    }

    public static func decode(from data: Data) throws -> InputEventPayload {
        guard data.count == encodedLength else {
            throw MillerWireError.payloadLengthMismatch(expected: encodedLength, actual: data.count)
        }
        let bytes = Array(data)
        guard let kind = InputEventKind(rawValue: bytes[0]) else {
            throw MillerWireError.unknownInputKind(bytes[0])
        }
        let x = readU16BE(bytes, 1)
        let y = readU16BE(bytes, 3)
        let arg1 = Int16(bitPattern: readU16BE(bytes, 5))
        let arg2 = Int16(bitPattern: readU16BE(bytes, 7))
        return InputEventPayload(kind: kind, x: x, y: y, arg1: arg1, arg2: arg2)
    }
}

public struct AuthResultPayload: Sendable, Equatable {
    public var status: UInt8
    public var message: String

    public init(status: UInt8, message: String) {
        self.status = status
        self.message = message
    }

    public func encode() throws -> Data {
        let msgBytes = Array(message.utf8)
        guard msgBytes.count <= Int(UInt16.max) else {
            throw MillerWireError.payloadTooLarge(msgBytes.count)
        }
        var out = Data(capacity: 3 + msgBytes.count)
        out.append(status)
        appendBE(&out, UInt16(msgBytes.count))
        out.append(contentsOf: msgBytes)
        return out
    }

    public static func decode(from data: Data) throws -> AuthResultPayload {
        guard data.count >= 3 else {
            throw MillerWireError.payloadTooShort(expected: 3, actual: data.count)
        }
        let bytes = Array(data)
        let status = bytes[0]
        let msgLen = Int(readU16BE(bytes, 1))
        guard bytes.count == 3 + msgLen else {
            throw MillerWireError.payloadLengthMismatch(expected: 3 + msgLen, actual: bytes.count)
        }
        guard let message = String(bytes: bytes[3..<(3 + msgLen)], encoding: .utf8) else {
            throw MillerWireError.invalidUTF8
        }
        return AuthResultPayload(status: status, message: message)
    }
}

/// Incremental TCP stream deframer handling partial and coalesced reads safely.
public struct PacketFrameBuffer: Sendable {
    private var buffer = Data()

    public init() {}

    public mutating func reset() {
        buffer.removeAll(keepingCapacity: true)
    }

    public mutating func append(_ chunk: Data) {
        if !chunk.isEmpty {
            buffer.append(chunk)
        }
    }

    public mutating func nextPacket() throws -> MillerPacket? {
        guard buffer.count >= MillerWireConstants.headerLength else {
            return nil
        }

        let start = buffer.startIndex
        let headerBytes = Array(buffer[start..<(start + MillerWireConstants.headerLength)])

        let magicSlice = Array(headerBytes[0..<4])
        guard magicSlice == MillerWireConstants.magic else {
            throw MillerWireError.invalidMagic(magicSlice)
        }

        guard let msgType = MillerMessageType(rawValue: headerBytes[4]) else {
            throw MillerWireError.unknownMessageType(headerBytes[4])
        }

        let flags = headerBytes[5]
        let timestampUs = readU64BE(headerBytes, 8)
        let payloadLen = Int(readU32BE(headerBytes, 16))

        guard payloadLen <= MillerWireConstants.maxPayloadLength else {
            throw MillerWireError.payloadTooLarge(payloadLen)
        }

        let totalLen = MillerWireConstants.headerLength + payloadLen
        guard buffer.count >= totalLen else {
            return nil
        }

        let payloadStart = start + MillerWireConstants.headerLength
        let payloadEnd = start + totalLen
        let payload = payloadLen > 0 ? Data(buffer[payloadStart..<payloadEnd]) : Data()

        buffer.removeSubrange(start..<payloadEnd)
        // Re-compact periodically so startIndex doesn't grow indefinitely
        if buffer.isEmpty {
            buffer = Data()
        }

        return MillerPacket(msgType: msgType, flags: flags, timestampUs: timestampUs, payload: payload)
    }
}

@inline(__always)
private func appendBE(_ data: inout Data, _ value: UInt16) {
    let be = value.bigEndian
    withUnsafeBytes(of: be) { data.append(contentsOf: $0) }
}

@inline(__always)
private func appendBE(_ data: inout Data, _ value: UInt32) {
    let be = value.bigEndian
    withUnsafeBytes(of: be) { data.append(contentsOf: $0) }
}

@inline(__always)
private func appendBE(_ data: inout Data, _ value: UInt64) {
    let be = value.bigEndian
    withUnsafeBytes(of: be) { data.append(contentsOf: $0) }
}

@inline(__always)
private func readU16BE(_ bytes: [UInt8], _ offset: Int) -> UInt16 {
    (UInt16(bytes[offset]) << 8) | UInt16(bytes[offset + 1])
}

@inline(__always)
private func readU32BE(_ bytes: [UInt8], _ offset: Int) -> UInt32 {
    (UInt32(bytes[offset]) << 24)
        | (UInt32(bytes[offset + 1]) << 16)
        | (UInt32(bytes[offset + 2]) << 8)
        | UInt32(bytes[offset + 3])
}

@inline(__always)
private func readU64BE(_ bytes: [UInt8], _ offset: Int) -> UInt64 {
    var v: UInt64 = 0
    for i in 0..<8 {
        v = (v << 8) | UInt64(bytes[offset + i])
    }
    return v
}
