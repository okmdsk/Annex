import Foundation

/// AnnexWire v1 binary framing protocol (big-endian).
/// Must stay byte-for-byte identical with `windows-host/src/protocol.rs`.
public enum AnnexWireConstants {
    public static let magic: [UInt8] = [0x41, 0x4E, 0x58, 0x31] // "ANX1"
    public static let headerLength: Int = 20
    public static let maxPayloadLength: Int = 16 * 1024 * 1024 // 16 MiB
    public static let codecH264AnnexB: UInt8 = 0
    public static let codecHEVCAnnexB: UInt8 = 1
    public static let defaultTCPPort: UInt16 = 9876
    public static let defaultDiscoveryPort: UInt16 = 9877

    public static let helloFlagSupportsHEVC: UInt8 = 0x01
    public static let helloFlagSupportsCursor: UInt8 = 0x02

    public static let videoFlagKeyframe: UInt8 = 0x01
    public static let videoFlagHasSpsPps: UInt8 = 0x02

    public static let cursorFormatBGRAAlpha: UInt8 = 0
    public static let cursorFormatBGRAMasked: UInt8 = 1
    public static let maxCursorDim: UInt16 = 256

    public static let authNonceLength: Int = 32
    public static let authStatusOK: UInt8 = 0
    public static let authStatusFailed: UInt8 = 1
}

public enum AnnexMessageType: UInt8, Sendable, Equatable {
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
    case cursorShape = 0x0B
    case cursorPos = 0x0C
}

public enum AnnexWireError: Error, Sendable, Equatable {
    case invalidMagic([UInt8])
    case unknownMessageType(UInt8)
    case payloadTooLarge(Int)
    case payloadTooShort(expected: Int, actual: Int)
    case payloadLengthMismatch(expected: Int, actual: Int)
    case invalidUTF8
    case unknownInputKind(UInt8)
    case invalidCursorDimensions(width: UInt16, height: UInt16)
    case invalidCursorFormat(UInt8)
}

public struct AnnexPacket: Sendable, Equatable {
    public var msgType: AnnexMessageType
    public var flags: UInt8
    public var timestampUs: UInt64
    public var payload: Data

    public init(msgType: AnnexMessageType, flags: UInt8 = 0, timestampUs: UInt64 = 0, payload: Data = Data()) {
        self.msgType = msgType
        self.flags = flags
        self.timestampUs = timestampUs
        self.payload = payload
    }

    public func encode() throws -> Data {
        guard payload.count <= AnnexWireConstants.maxPayloadLength else {
            throw AnnexWireError.payloadTooLarge(payload.count)
        }
        var out = Data(capacity: AnnexWireConstants.headerLength + payload.count)
        out.append(contentsOf: AnnexWireConstants.magic)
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

    public init(width: UInt16, height: UInt16, fps: UInt8, codec: UInt8 = AnnexWireConstants.codecH264AnnexB, deviceName: String) {
        self.width = width
        self.height = height
        self.fps = fps
        self.codec = codec
        self.deviceName = deviceName
    }

    public func encode() throws -> Data {
        let nameBytes = Array(deviceName.utf8)
        guard nameBytes.count <= Int(UInt16.max) else {
            throw AnnexWireError.payloadTooLarge(nameBytes.count)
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
            throw AnnexWireError.payloadTooShort(expected: 8, actual: data.count)
        }
        let bytes = Array(data)
        let width = readU16BE(bytes, 0)
        let height = readU16BE(bytes, 2)
        let fps = bytes[4]
        let codec = bytes[5]
        let nameLen = Int(readU16BE(bytes, 6))
        guard bytes.count == 8 + nameLen else {
            throw AnnexWireError.payloadLengthMismatch(expected: 8 + nameLen, actual: bytes.count)
        }
        guard let name = String(bytes: bytes[8..<(8 + nameLen)], encoding: .utf8) else {
            throw AnnexWireError.invalidUTF8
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
        codec: UInt8 = AnnexWireConstants.codecH264AnnexB,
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
            throw AnnexWireError.payloadTooLarge(nameBytes.count)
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
            throw AnnexWireError.payloadTooShort(expected: 13, actual: data.count)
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
            throw AnnexWireError.payloadLengthMismatch(expected: 13 + nameLen, actual: bytes.count)
        }
        guard let monitorName = String(bytes: bytes[13..<(13 + nameLen)], encoding: .utf8) else {
            throw AnnexWireError.invalidUTF8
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
            throw AnnexWireError.payloadLengthMismatch(expected: encodedLength, actual: data.count)
        }
        let bytes = Array(data)
        guard let kind = InputEventKind(rawValue: bytes[0]) else {
            throw AnnexWireError.unknownInputKind(bytes[0])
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
            throw AnnexWireError.payloadTooLarge(msgBytes.count)
        }
        var out = Data(capacity: 3 + msgBytes.count)
        out.append(status)
        appendBE(&out, UInt16(msgBytes.count))
        out.append(contentsOf: msgBytes)
        return out
    }

    public static func decode(from data: Data) throws -> AuthResultPayload {
        guard data.count >= 3 else {
            throw AnnexWireError.payloadTooShort(expected: 3, actual: data.count)
        }
        let bytes = Array(data)
        let status = bytes[0]
        let msgLen = Int(readU16BE(bytes, 1))
        guard bytes.count == 3 + msgLen else {
            throw AnnexWireError.payloadLengthMismatch(expected: 3 + msgLen, actual: bytes.count)
        }
        guard let message = String(bytes: bytes[3..<(3 + msgLen)], encoding: .utf8) else {
            throw AnnexWireError.invalidUTF8
        }
        return AuthResultPayload(status: status, message: message)
    }
}

public struct CursorShapePayload: Sendable, Equatable {
    public static let headerLength = 9

    public var width: UInt16
    public var height: UInt16
    public var hotspotX: Int16
    public var hotspotY: Int16
    public var format: UInt8
    public var pixels: Data

    public init(
        width: UInt16,
        height: UInt16,
        hotspotX: Int16,
        hotspotY: Int16,
        format: UInt8,
        pixels: Data
    ) {
        self.width = width
        self.height = height
        self.hotspotX = hotspotX
        self.hotspotY = hotspotY
        self.format = format
        self.pixels = pixels
    }

    private static func validate(width: UInt16, height: UInt16, format: UInt8) throws -> Int {
        guard width > 0, height > 0, width <= AnnexWireConstants.maxCursorDim, height <= AnnexWireConstants.maxCursorDim else {
            throw AnnexWireError.invalidCursorDimensions(width: width, height: height)
        }
        guard format <= AnnexWireConstants.cursorFormatBGRAMasked else {
            throw AnnexWireError.invalidCursorFormat(format)
        }
        return Int(width) * Int(height) * 4
    }

    public func encode() throws -> Data {
        let expected = try Self.validate(width: width, height: height, format: format)
        guard pixels.count == expected else {
            throw AnnexWireError.payloadLengthMismatch(expected: expected, actual: pixels.count)
        }
        var out = Data(capacity: Self.headerLength + expected)
        appendBE(&out, width)
        appendBE(&out, height)
        appendBE(&out, UInt16(bitPattern: hotspotX))
        appendBE(&out, UInt16(bitPattern: hotspotY))
        out.append(format)
        out.append(pixels)
        return out
    }

    public static func decode(from data: Data) throws -> CursorShapePayload {
        guard data.count >= headerLength else {
            throw AnnexWireError.payloadTooShort(expected: headerLength, actual: data.count)
        }
        let base = data.startIndex
        let bytes = Array(data[base..<(base + headerLength)])
        let width = readU16BE(bytes, 0)
        let height = readU16BE(bytes, 2)
        let hotspotX = Int16(bitPattern: readU16BE(bytes, 4))
        let hotspotY = Int16(bitPattern: readU16BE(bytes, 6))
        let format = bytes[8]
        let expected = try validate(width: width, height: height, format: format)
        guard data.count == headerLength + expected else {
            throw AnnexWireError.payloadLengthMismatch(expected: headerLength + expected, actual: data.count)
        }
        let pixels = Data(data[(base + headerLength)..<(base + headerLength + expected)])
        return CursorShapePayload(
            width: width,
            height: height,
            hotspotX: hotspotX,
            hotspotY: hotspotY,
            format: format,
            pixels: pixels
        )
    }
}

public struct CursorPosPayload: Sendable, Equatable {
    public static let encodedLength = 5

    public var visible: Bool
    public var x: Int16
    public var y: Int16

    public init(visible: Bool, x: Int16, y: Int16) {
        self.visible = visible
        self.x = x
        self.y = y
    }

    public func encode() -> Data {
        var out = Data(capacity: Self.encodedLength)
        out.append(visible ? 1 : 0)
        appendBE(&out, UInt16(bitPattern: x))
        appendBE(&out, UInt16(bitPattern: y))
        return out
    }

    public static func decode(from data: Data) throws -> CursorPosPayload {
        guard data.count == encodedLength else {
            throw AnnexWireError.payloadLengthMismatch(expected: encodedLength, actual: data.count)
        }
        let bytes = Array(data)
        let visible = bytes[0] != 0
        let x = Int16(bitPattern: readU16BE(bytes, 1))
        let y = Int16(bitPattern: readU16BE(bytes, 3))
        return CursorPosPayload(visible: visible, x: x, y: y)
    }
}

/// Incremental TCP stream deframer handling partial and coalesced reads with a sliding read cursor.
public struct PacketFrameBuffer: Sendable {
    private static let compactionThreshold = 64 * 1024

    private var buffer = Data()
    private var readOffset: Int = 0

    private var unreadCount: Int {
        buffer.count - readOffset
    }

    public init() {}

    public mutating func reset() {
        buffer.removeAll(keepingCapacity: true)
        readOffset = 0
    }

    public mutating func append(_ chunk: Data) {
        guard !chunk.isEmpty else { return }
        if readOffset == buffer.count {
            buffer.removeAll(keepingCapacity: true)
            readOffset = 0
        }
        buffer.append(chunk)
    }

    private mutating func compactIfNeeded() {
        if readOffset == buffer.count {
            buffer.removeAll(keepingCapacity: true)
            readOffset = 0
        } else if readOffset >= Self.compactionThreshold && readOffset * 2 >= buffer.count {
            let remaining = buffer.count - readOffset
            let offset = readOffset
            buffer.withUnsafeMutableBytes { raw in
                guard let base = raw.baseAddress else { return }
                base.copyMemory(from: base.advanced(by: offset), byteCount: remaining)
            }
            buffer.count = remaining
            readOffset = 0
        }
    }

    public mutating func nextPacket() throws -> AnnexPacket? {
        guard unreadCount >= AnnexWireConstants.headerLength else {
            return nil
        }

        let offset = readOffset
        enum HeaderParseResult {
            case invalidMagic([UInt8])
            case unknownMessageType(UInt8)
            case payloadTooLarge(Int)
            case ok(msgType: AnnexMessageType, flags: UInt8, timestampUs: UInt64, payloadLen: Int)
        }

        let header = buffer.withUnsafeBytes { raw -> HeaderParseResult in
            let m0 = raw[offset]
            let m1 = raw[offset + 1]
            let m2 = raw[offset + 2]
            let m3 = raw[offset + 3]
            if m0 != AnnexWireConstants.magic[0]
                || m1 != AnnexWireConstants.magic[1]
                || m2 != AnnexWireConstants.magic[2]
                || m3 != AnnexWireConstants.magic[3]
            {
                return .invalidMagic([m0, m1, m2, m3])
            }

            let rawType = raw[offset + 4]
            guard let msgType = AnnexMessageType(rawValue: rawType) else {
                return .unknownMessageType(rawType)
            }

            let flags = raw[offset + 5]
            let timestampUs = readU64BE(raw, offset + 8)
            let payloadLen = Int(readU32BE(raw, offset + 16))
            if payloadLen > AnnexWireConstants.maxPayloadLength {
                return .payloadTooLarge(payloadLen)
            }

            return .ok(msgType: msgType, flags: flags, timestampUs: timestampUs, payloadLen: payloadLen)
        }

        let msgType: AnnexMessageType
        let flags: UInt8
        let timestampUs: UInt64
        let payloadLen: Int
        switch header {
        case .invalidMagic(let bytes):
            throw AnnexWireError.invalidMagic(bytes)
        case .unknownMessageType(let rawType):
            throw AnnexWireError.unknownMessageType(rawType)
        case .payloadTooLarge(let len):
            throw AnnexWireError.payloadTooLarge(len)
        case .ok(let t, let f, let ts, let len):
            msgType = t
            flags = f
            timestampUs = ts
            payloadLen = len
        }

        let totalLen = AnnexWireConstants.headerLength + payloadLen
        guard unreadCount >= totalLen else {
            return nil
        }

        let payloadStart = buffer.startIndex + offset + AnnexWireConstants.headerLength
        let payloadEnd = buffer.startIndex + offset + totalLen
        let payload = payloadLen > 0 ? Data(buffer[payloadStart..<payloadEnd]) : Data()

        readOffset += totalLen
        compactIfNeeded()

        return AnnexPacket(msgType: msgType, flags: flags, timestampUs: timestampUs, payload: payload)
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
private func readU32BE(_ raw: UnsafeRawBufferPointer, _ offset: Int) -> UInt32 {
    (UInt32(raw[offset]) << 24)
        | (UInt32(raw[offset + 1]) << 16)
        | (UInt32(raw[offset + 2]) << 8)
        | UInt32(raw[offset + 3])
}

@inline(__always)
private func readU64BE(_ raw: UnsafeRawBufferPointer, _ offset: Int) -> UInt64 {
    var v: UInt64 = 0
    for i in 0..<8 {
        v = (v << 8) | UInt64(raw[offset + i])
    }
    return v
}
