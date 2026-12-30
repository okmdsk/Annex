import CoreGraphics
import Foundation
import Testing
@testable import MillerCore

@Suite("MillerCore Tests")
struct MillerCoreTests {
    @Test("Packet header matches Rust wire bytes")
    func packetHeaderMatchesRustWireBytes() throws {
        let packet = MillerPacket(
            msgType: .ping,
            flags: 0x03,
            timestampUs: 0x0102_0304_0506_0708,
            payload: Data([0xAA, 0xBB])
        )
        let encoded = try packet.encode()
        #expect(Array(encoded[0..<4]) == [0x4D, 0x4C, 0x52, 0x31]) // MLR1
        #expect(encoded[4] == 0x05)
        #expect(encoded[5] == 0x03)
        #expect(Array(encoded[6..<8]) == [0x00, 0x00])
        #expect(Array(encoded[8..<16]) == [1, 2, 3, 4, 5, 6, 7, 8])
        #expect(Array(encoded[16..<20]) == [0, 0, 0, 2])
        #expect(Array(encoded[20..<22]) == [0xAA, 0xBB])
    }

    @Test("Hello and StreamConfig round-trip")
    func helloAndStreamConfigRoundTrip() throws {
        let hello = HelloPayload(width: 2360, height: 1640, fps: 60, deviceName: "iPad Air 11-inch (M4)")
        let helloBytes = try hello.encode()
        #expect(Array(helloBytes[0..<2]) == [0x09, 0x38]) // 2360
        #expect(Array(helloBytes[2..<4]) == [0x06, 0x68]) // 1640
        #expect(helloBytes[4] == 60)
        #expect(helloBytes[5] == 0)
        #expect(try HelloPayload.decode(from: helloBytes) == hello)

        let cfg = StreamConfigPayload(
            width: 2360,
            height: 1640,
            fps: 60,
            bitrateKbps: 25_000,
            monitorIndex: 1,
            monitorName: "\\\\.\\DISPLAY2"
        )
        let cfgBytes = try cfg.encode()
        #expect(try StreamConfigPayload.decode(from: cfgBytes) == cfg)
    }

    @Test("InputEvent wire layout")
    func inputEventWireLayout() throws {
        let ev = InputEventPayload(kind: .scroll, x: 32768, y: 16384, arg1: -120, arg2: 240)
        let data = ev.encode()
        #expect(data.count == 9)
        #expect(data[0] == 4)
        #expect(Array(data[1..<3]) == [0x80, 0x00])
        #expect(Array(data[3..<5]) == [0x40, 0x00])
        #expect(try InputEventPayload.decode(from: data) == ev)
    }

    @Test("FrameBuffer deframes 1-byte chunks and coalesced packets")
    func frameBufferOneByteAtATimeAndCoalesced() throws {
        let p1 = MillerPacket(msgType: .ping, timestampUs: 100)
        let p2 = MillerPacket(msgType: .requestKeyframe, timestampUs: 200)
        let p3 = MillerPacket(msgType: .videoFrame, flags: 0x03, timestampUs: 300, payload: Data([1, 2, 3, 4, 5]))

        var combined = Data()
        combined.append(try p1.encode())
        combined.append(try p2.encode())
        combined.append(try p3.encode())

        // Feed 1 byte at a time
        var deframer = PacketFrameBuffer()
        var decoded: [MillerPacket] = []
        for byte in combined {
            deframer.append(Data([byte]))
            while let pkt = try deframer.nextPacket() {
                decoded.append(pkt)
            }
        }
        #expect(decoded == [p1, p2, p3])

        // Feed all coalesced at once
        var deframer2 = PacketFrameBuffer()
        deframer2.append(combined)
        #expect(try deframer2.nextPacket() == p1)
        #expect(try deframer2.nextPacket() == p2)
        #expect(try deframer2.nextPacket() == p3)
        #expect(try deframer2.nextPacket() == nil)
    }

    @Test("FrameBuffer rejects invalid magic and oversized payload")
    func frameBufferRejectsInvalidMagicAndOversizedPayload() {
        var badMagic = Data("NOPE".utf8)
        badMagic.append(Data(repeating: 0, count: 16))
        var d1 = PacketFrameBuffer()
        d1.append(badMagic)
        #expect(throws: MillerWireError.invalidMagic([0x4E, 0x4F, 0x50, 0x45])) {
            _ = try d1.nextPacket()
        }

        var oversized = Data(MillerWireConstants.magic)
        oversized.append(MillerMessageType.videoFrame.rawValue)
        oversized.append(contentsOf: [0, 0, 0])
        oversized.append(Data(repeating: 0, count: 8))
        let badLen = UInt32(MillerWireConstants.maxPayloadLength + 1).bigEndian
        withUnsafeBytes(of: badLen) { oversized.append(contentsOf: $0) }
        var d2 = PacketFrameBuffer()
        d2.append(oversized)
        #expect(throws: MillerWireError.payloadTooLarge(MillerWireConstants.maxPayloadLength + 1)) {
            _ = try d2.nextPacket()
        }
    }

    @Test("H.264 Annex-B parsing and AVCC conversion")
    func h264AnnexBParsingAndAVCCConversion() {
        var stream = Data()
        stream.append(contentsOf: [0, 0, 0, 1, 0x67, 0x64, 0x00, 0x29]) // SPS (4 bytes)
        stream.append(contentsOf: [0, 0, 1, 0x68, 0xEE, 0x3C, 0x80])    // PPS (3-byte start code, 4 bytes)
        stream.append(contentsOf: [0, 0, 0, 1, 0x65, 0x88, 0x84, 0x01, 0x02]) // IDR (5 bytes)

        let parsed = H264AnnexBParser.parseAccessUnit(stream)
        #expect(parsed.isKeyframe)
        #expect(parsed.sps == Data([0x67, 0x64, 0x00, 0x29]))
        #expect(parsed.pps == Data([0x68, 0xEE, 0x3C, 0x80]))
        #expect(parsed.nals.count == 3)
        // AVCC contains only the IDR slice with 4-byte BE length prefix (5)
        #expect(
            parsed.avccSampleData == Data([0x00, 0x00, 0x00, 0x05, 0x65, 0x88, 0x84, 0x01, 0x02])
        )
    }

    @Test("Touch mapping exact and letterboxed")
    func touchMappingExactAndLetterboxed() {
        let video = CGSize(width: 2360, height: 1640)
        // Exact aspect match (1180 x 820 points)
        let exactView = CGSize(width: 1180, height: 820)
        let center = DisplayProfile.mapTouchPoint(point: CGPoint(x: 590, y: 410), viewSize: exactView, videoSize: video)
        #expect(center == NormalizedPoint(x: 32768, y: 32768))

        // Tall letterboxed view
        let tallView = CGSize(width: 1180, height: 1000)
        let rect = DisplayProfile.aspectFitRect(viewSize: tallView, videoSize: video)
        #expect(abs(rect.origin.y - 90) < 0.1)
        // Top black bar should return nil
        #expect(DisplayProfile.mapTouchPoint(point: CGPoint(x: 500, y: 40), viewSize: tallView, videoSize: video) == nil)
        // Top edge of video maps to y = 0
        let topLeft = DisplayProfile.mapTouchPoint(point: CGPoint(x: 0, y: 90), viewSize: tallView, videoSize: video)
        #expect(topLeft == NormalizedPoint(x: 0, y: 0))
    }

    @Test("Discovery message parsing")
    func discoveryMessageParsing() {
        let msg = DiscoveryMessage.parse("MILLER_HOST|v1|DESKTOP-WIN11|9876|2360x1640@60\n")
        #expect(
            msg == DiscoveryMessage(version: "v1", hostname: "DESKTOP-WIN11", port: 9876, resolution: "2360x1640@60")
        )
        #expect(DiscoveryMessage.parse("OTHER|v1|HOST|9876|2360x1640@60") == nil)
        #expect(DiscoveryMessage.parse("MILLER_HOST|v1|HOST|0|2360x1640@60") == nil)
    }

    @Test("AppVersion formatting and fallbacks")
    func appVersionFormattingAndFallbacks() {
        let v = AppVersion(infoDictionary: [
            "CFBundleShortVersionString": "0.1.1",
            "CFBundleVersion": "2",
        ])
        #expect(v.marketingVersion == "0.1.1")
        #expect(v.buildNumber == "2")
        #expect(v.displayString == "v0.1.1 (2)")
        #expect(v.shortString == "v0.1.1")

        let trimmed = AppVersion(infoDictionary: [
            "CFBundleShortVersionString": " 1.2.3 ",
            "CFBundleVersion": " 42 ",
        ])
        #expect(trimmed.marketingVersion == "1.2.3")
        #expect(trimmed.buildNumber == "42")
        #expect(trimmed.displayString == "v1.2.3 (42)")

        let empty = AppVersion(infoDictionary: [
            "CFBundleShortVersionString": "   ",
            "CFBundleVersion": "",
        ])
        #expect(empty.displayString == "v0.0.0 (0)")

        let missing = AppVersion(infoDictionary: nil)
        #expect(missing.marketingVersion == "0.0.0")
        #expect(missing.buildNumber == "0")
        #expect(missing.displayString == "v0.0.0 (0)")
    }

    @Test("AuthResult payload round-trip")
    func authResultPayloadRoundTrip() throws {
        for (status, message) in [
            (MillerWireConstants.authStatusOK, "OK"),
            (MillerWireConstants.authStatusFailed, "Invalid PIN"),
        ] {
            let payload = AuthResultPayload(status: status, message: message)
            let encoded = try payload.encode()
            #expect(encoded[0] == status)
            #expect(try AuthResultPayload.decode(from: encoded) == payload)
        }
    }

    @Test("MillerAuth HMAC-SHA256 matches Rust vector")
    func millerAuthMatchesRustVector() {
        let nonce = Data(0..<32)
        let digest = MillerAuth.computeResponse(pin: "123456", nonce: nonce)
        let hex = digest.map { String(format: "%02x", $0) }.joined()
        #expect(hex == "e8ac8223210f8a3cf064eedce22cabefd37e79b060cb60d3e8c72fe1a13b3e26")
    }
}
