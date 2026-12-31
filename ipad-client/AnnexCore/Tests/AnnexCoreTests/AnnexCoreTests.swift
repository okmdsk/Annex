import CoreGraphics
import Foundation
import Testing
@testable import AnnexCore

@Suite("AnnexCore Tests")
struct AnnexCoreTests {
    @Test("Packet header matches Rust wire bytes")
    func packetHeaderMatchesRustWireBytes() throws {
        let packet = AnnexPacket(
            msgType: .ping,
            flags: 0x03,
            timestampUs: 0x0102_0304_0506_0708,
            payload: Data([0xAA, 0xBB])
        )
        let encoded = try packet.encode()
        #expect(Array(encoded[0..<4]) == [0x41, 0x4E, 0x58, 0x31]) // ANX1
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
        let p1 = AnnexPacket(msgType: .ping, timestampUs: 100)
        let p2 = AnnexPacket(msgType: .requestKeyframe, timestampUs: 200)
        let p3 = AnnexPacket(msgType: .videoFrame, flags: 0x03, timestampUs: 300, payload: Data([1, 2, 3, 4, 5]))

        var combined = Data()
        combined.append(try p1.encode())
        combined.append(try p2.encode())
        combined.append(try p3.encode())

        // Feed 1 byte at a time
        var deframer = PacketFrameBuffer()
        var decoded: [AnnexPacket] = []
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
        #expect(throws: AnnexWireError.invalidMagic([0x4E, 0x4F, 0x50, 0x45])) {
            _ = try d1.nextPacket()
        }

        var oversized = Data(AnnexWireConstants.magic)
        oversized.append(AnnexMessageType.videoFrame.rawValue)
        oversized.append(contentsOf: [0, 0, 0])
        oversized.append(Data(repeating: 0, count: 8))
        let badLen = UInt32(AnnexWireConstants.maxPayloadLength + 1).bigEndian
        withUnsafeBytes(of: badLen) { oversized.append(contentsOf: $0) }
        var d2 = PacketFrameBuffer()
        d2.append(oversized)
        #expect(throws: AnnexWireError.payloadTooLarge(AnnexWireConstants.maxPayloadLength + 1)) {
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
        let msg = DiscoveryMessage.parse("ANNEX_HOST|v1|DESKTOP-WIN11|9876|2360x1640@60\n")
        #expect(
            msg == DiscoveryMessage(version: "v1", hostname: "DESKTOP-WIN11", port: 9876, resolution: "2360x1640@60")
        )
        #expect(DiscoveryMessage.parse("OTHER|v1|HOST|9876|2360x1640@60") == nil)
        #expect(DiscoveryMessage.parse("ANNEX_HOST|v1|HOST|0|2360x1640@60") == nil)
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
            (AnnexWireConstants.authStatusOK, "OK"),
            (AnnexWireConstants.authStatusFailed, "Invalid PIN"),
        ] {
            let payload = AuthResultPayload(status: status, message: message)
            let encoded = try payload.encode()
            #expect(encoded[0] == status)
            #expect(try AuthResultPayload.decode(from: encoded) == payload)
        }
    }

    @Test("AnnexAuth HMAC-SHA256 matches Rust vector")
    func annexAuthMatchesRustVector() {
        let nonce = Data(0..<32)
        let digest = AnnexAuth.computeResponse(pin: "123456", nonce: nonce)
        let hex = digest.map { String(format: "%02x", $0) }.joined()
        #expect(hex == "73d2e720d2df43ec5be5113e81ef56ae4759cf6b8bc4048e814fe9f9b7a7e55e")
    }

    @Test("AppLanguage resolves stored override and system fallback")
    func appLanguageResolutionAndPersistence() {
        #expect(AppLanguage.resolveInitial(storedRawValue: "ja", preferredLanguages: ["en-US"]) == .japanese)
        #expect(AppLanguage.resolveInitial(storedRawValue: "en", preferredLanguages: ["ja-JP"]) == .english)
        #expect(AppLanguage.resolveInitial(storedRawValue: nil, preferredLanguages: ["ja-JP", "en-US"]) == .japanese)
        #expect(AppLanguage.resolveInitial(storedRawValue: nil, preferredLanguages: ["ja"]) == .japanese)
        #expect(AppLanguage.resolveInitial(storedRawValue: nil, preferredLanguages: ["en-US"]) == .english)
        #expect(AppLanguage.resolveInitial(storedRawValue: nil, preferredLanguages: []) == .english)
        #expect(AppLanguage.resolveInitial(storedRawValue: "invalid", preferredLanguages: ["ja-JP"]) == .japanese)

        #expect(AppLanguage.english.toggled == .japanese)
        #expect(AppLanguage.japanese.toggled == .english)

        let suiteName = "com.annex.display.tests.\(UUID().uuidString)"
        let defaults = UserDefaults(suiteName: suiteName)!
        defer { defaults.removePersistentDomain(forName: suiteName) }

        #expect(AppLanguage.load(from: defaults, preferredLanguages: ["en-US"]) == .english)
        AppLanguage.japanese.save(to: defaults)
        #expect(AppLanguage.load(from: defaults, preferredLanguages: ["en-US"]) == .japanese)
        AppLanguage.english.save(to: defaults)
        #expect(AppLanguage.load(from: defaults, preferredLanguages: ["ja-JP"]) == .english)
    }

    @Test("DisplayProfile and AppStrings localize EN and JA")
    func displayProfileAndAppStringsLocalization() {
        for profile in DisplayProfile.presets {
            let enTitle = profile.localizedTitle(for: .english)
            let jaTitle = profile.localizedTitle(for: .japanese)
            let enSub = profile.localizedSubtitle(for: .english)
            let jaSub = profile.localizedSubtitle(for: .japanese)
            #expect(!enTitle.isEmpty && !jaTitle.isEmpty)
            #expect(!enSub.isEmpty && !jaSub.isEmpty)
            #expect(enTitle != jaTitle)
            #expect(enSub != jaSub)
        }

        let custom = DisplayProfile(id: "custom-profile", title: "Custom", subtitle: "User", width: 1920, height: 1200)
        #expect(custom.localizedTitle(for: .english) == "Custom")
        #expect(custom.localizedTitle(for: .japanese) == "Custom")
        #expect(custom.localizedSubtitle(for: .english) == "User")
        #expect(custom.localizedSubtitle(for: .japanese) == "User")

        let en = AppStrings(language: .english)
        let ja = AppStrings(language: .japanese)
        #expect(en.connectingTo("PC-1") == "Connecting to PC-1…")
        #expect(ja.connectingTo("PC-1") == "PC-1 に接続中…")
        #expect(en.errorConnectionFailed("timeout").contains("timeout"))
        #expect(ja.errorConnectionFailed("timeout").contains("timeout"))
        #expect(en.appVersionAccessibility("v0.1.1 (2)").contains("v0.1.1 (2)"))
        #expect(ja.appVersionAccessibility("v0.1.1 (2)").contains("v0.1.1 (2)"))
        #expect(en.headerTitle != ja.headerTitle)
        #expect(en.hudDisconnect != ja.hudDisconnect)
        #expect(en.hudToggleLanguage != ja.hudToggleLanguage)
    }

    @Test("FrameBuffer sliding cursor compacts across >128 KiB stream")
    func frameBufferSlidingCursorAndCompaction() throws {
        var deframer = PacketFrameBuffer()
        let payloadSize = 10_000
        let packetCount = 18 // 18 * ~10,020 bytes > 180 KiB (triggers compaction threshold at 64 KiB)
        var expected: [AnnexPacket] = []
        var wire = Data()

        for i in 0..<packetCount {
            let pattern = UInt8(i & 0xFF)
            let payload = Data((0..<payloadSize).map { UInt8(($0 + Int(pattern)) & 0xFF) })
            let pkt = AnnexPacket(msgType: .videoFrame, flags: i % 5 == 0 ? 0x01 : 0x00, timestampUs: UInt64(i * 16_666), payload: payload)
            expected.append(pkt)
            wire.append(try pkt.encode())
        }

        // Feed in 7,000-byte chunks so reads split headers and payloads across compaction boundaries
        var received: [AnnexPacket] = []
        var cursor = 0
        while cursor < wire.count {
            let end = min(cursor + 7_000, wire.count)
            deframer.append(wire[cursor..<end])
            while let pkt = try deframer.nextPacket() {
                received.append(pkt)
            }
            cursor = end
        }
        #expect(received == expected)

        // Feed all coalesced and verify again after reset
        deframer.reset()
        deframer.append(wire)
        var receivedCoalesced: [AnnexPacket] = []
        while let pkt = try deframer.nextPacket() {
            receivedCoalesced.append(pkt)
        }
        #expect(receivedCoalesced == expected)
    }

    @Test("H.264 scanAccessUnit and writeAVCC match parseAccessUnit")
    func h264ScanAndWriteAVCCMatchParseAccessUnit() {
        // Keyframe with AUD, SPS, PPS, SEI, and two IDR slices mixing 3- and 4-byte start codes
        var keyframe = Data()
        keyframe.append(contentsOf: [0, 0, 0, 1, 0x09, 0xF0])                      // AUD (skipped)
        keyframe.append(contentsOf: [0, 0, 0, 1, 0x67, 0x64, 0x00, 0x29])          // SPS
        keyframe.append(contentsOf: [0, 0, 1, 0x68, 0xEE, 0x3C, 0x80])             // PPS (3-byte SC)
        keyframe.append(contentsOf: [0, 0, 1, 0x06, 0x05, 0x01, 0xAA])             // SEI (skipped)
        keyframe.append(contentsOf: [0, 0, 0, 1, 0x65, 0x88, 0x84, 0x01, 0x02])    // IDR slice 1
        keyframe.append(contentsOf: [0, 0, 1, 0x65, 0x99, 0x03, 0x04])             // IDR slice 2

        let parsedKF = H264AnnexBParser.parseAccessUnit(keyframe)
        let scannedKF = H264AnnexBParser.scanAccessUnit(keyframe)
        #expect(scannedKF.isKeyframe == parsedKF.isKeyframe)
        #expect(scannedKF.avccByteCount == parsedKF.avccSampleData.count)
        if let spsR = scannedKF.spsRange {
            #expect(Data(keyframe[spsR]) == parsedKF.sps)
        } else {
            Issue.record("Expected spsRange")
        }
        if let ppsR = scannedKF.ppsRange {
            #expect(Data(keyframe[ppsR]) == parsedKF.pps)
        } else {
            Issue.record("Expected ppsRange")
        }

        var outKF = Data(count: scannedKF.avccByteCount)
        let writtenKF = outKF.withUnsafeMutableBytes { raw -> Int in
            H264AnnexBParser.writeAVCC(from: keyframe, scanned: scannedKF, into: raw.baseAddress!)
        }
        #expect(writtenKF == parsedKF.avccSampleData.count)
        #expect(outKF == parsedKF.avccSampleData)

        // Non-IDR P-frame
        var pFrame = Data()
        pFrame.append(contentsOf: [0, 0, 0, 1, 0x09, 0x30])                        // AUD (skipped)
        pFrame.append(contentsOf: [0, 0, 0, 1, 0x41, 0x9A, 0x22, 0x33, 0x44])      // non-IDR

        let parsedP = H264AnnexBParser.parseAccessUnit(pFrame)
        let scannedP = H264AnnexBParser.scanAccessUnit(pFrame)
        #expect(!scannedP.isKeyframe)
        #expect(scannedP.spsRange == nil)
        #expect(scannedP.ppsRange == nil)
        #expect(scannedP.avccByteCount == parsedP.avccSampleData.count)

        var outP = Data(count: scannedP.avccByteCount)
        let writtenP = outP.withUnsafeMutableBytes { raw -> Int in
            H264AnnexBParser.writeAVCC(from: pFrame, scanned: scannedP, into: raw.baseAddress!)
        }
        #expect(writtenP == parsedP.avccSampleData.count)
        #expect(outP == parsedP.avccSampleData)
    }

    @Test("HEVC scanAccessUnit and writeHVCC parse IRAP and non-IRAP frames")
    func hevcScanAndWriteHVCC() {
        // Keyframe: AUD (35), VPS (32), SPS (33), PPS (34), SEI (39), IDR_W_RADL (19), IDR_N_LP (20)
        // First NAL header byte = (nalType << 1)
        var kf = Data()
        kf.append(contentsOf: [0, 0, 0, 1, 35 << 1, 0x01, 0x50])                    // AUD (skipped)
        kf.append(contentsOf: [0, 0, 0, 1, 32 << 1, 0x01, 0x0C, 0x01])              // VPS (4 bytes)
        kf.append(contentsOf: [0, 0, 1, 33 << 1, 0x01, 0x42, 0x01, 0xAA])           // SPS (3-byte SC, 5 bytes)
        kf.append(contentsOf: [0, 0, 0, 1, 34 << 1, 0x01, 0xC0, 0xF3])              // PPS (4 bytes)
        kf.append(contentsOf: [0, 0, 1, 39 << 1, 0x01, 0x05, 0x99])                 // PREFIX SEI (skipped)
        kf.append(contentsOf: [0, 0, 0, 1, 19 << 1, 0x01, 0xAF, 0x01, 0x02])        // IDR_W_RADL (5 bytes)
        kf.append(contentsOf: [0, 0, 1, 20 << 1, 0x01, 0xBF, 0x03])                 // IDR_N_LP (4 bytes)

        let scannedKF = HEVCAnnexBParser.scanAccessUnit(kf)
        #expect(scannedKF.isKeyframe)
        #expect(scannedKF.vclRanges.count == 2)
        #expect(scannedKF.hvccByteCount == (4 + 5) + (4 + 4))
        #expect(scannedKF.vpsRange.map { Data(kf[$0]) } == Data([32 << 1, 0x01, 0x0C, 0x01]))
        #expect(scannedKF.spsRange.map { Data(kf[$0]) } == Data([33 << 1, 0x01, 0x42, 0x01, 0xAA]))
        #expect(scannedKF.ppsRange.map { Data(kf[$0]) } == Data([34 << 1, 0x01, 0xC0, 0xF3]))

        var outKF = Data(count: scannedKF.hvccByteCount)
        let writtenKF = outKF.withUnsafeMutableBytes { raw -> Int in
            HEVCAnnexBParser.writeHVCC(from: kf, scanned: scannedKF, into: raw.baseAddress!)
        }
        #expect(writtenKF == scannedKF.hvccByteCount)
        #expect(outKF == Data([
            0, 0, 0, 5, 19 << 1, 0x01, 0xAF, 0x01, 0x02,
            0, 0, 0, 4, 20 << 1, 0x01, 0xBF, 0x03,
        ]))

        // Non-IRAP frame: TRAIL_R (1)
        var pFrame = Data()
        pFrame.append(contentsOf: [0, 0, 0, 1, 35 << 1, 0x01, 0x10])                // AUD (skipped)
        pFrame.append(contentsOf: [0, 0, 0, 1, 1 << 1, 0x01, 0x22, 0x33, 0x44])     // TRAIL_R (5 bytes)

        let scannedP = HEVCAnnexBParser.scanAccessUnit(pFrame)
        #expect(!scannedP.isKeyframe)
        #expect(scannedP.vpsRange == nil)
        #expect(scannedP.spsRange == nil)
        #expect(scannedP.ppsRange == nil)
        #expect(scannedP.hvccByteCount == 4 + 5)

        var outP = Data(count: scannedP.hvccByteCount)
        let writtenP = outP.withUnsafeMutableBytes { raw -> Int in
            HEVCAnnexBParser.writeHVCC(from: pFrame, scanned: scannedP, into: raw.baseAddress!)
        }
        #expect(writtenP == 9)
        #expect(outP == Data([0, 0, 0, 5, 1 << 1, 0x01, 0x22, 0x33, 0x44]))
    }

    @Test("CursorShape and CursorPos wire layout and validation")
    func cursorShapeAndPosWireLayout() throws {
        let pixels = Data([
            0, 0, 0, 255,
            255, 255, 255, 255,
            255, 255, 255, 128,
            0, 0, 0, 0,
        ])
        let shape = CursorShapePayload(
            width: 2,
            height: 2,
            hotspotX: 1,
            hotspotY: -1,
            format: AnnexWireConstants.cursorFormatBGRAMasked,
            pixels: pixels
        )
        let shapeBytes = try shape.encode()
        #expect(shapeBytes.count == 9 + 16)
        #expect(Array(shapeBytes[0..<2]) == [0x00, 0x02])
        #expect(Array(shapeBytes[2..<4]) == [0x00, 0x02])
        #expect(Array(shapeBytes[4..<6]) == [0x00, 0x01])
        #expect(Array(shapeBytes[6..<8]) == [0xFF, 0xFF])
        #expect(shapeBytes[8] == AnnexWireConstants.cursorFormatBGRAMasked)
        #expect(try CursorShapePayload.decode(from: shapeBytes) == shape)

        // Validation rejections
        #expect(throws: AnnexWireError.invalidCursorDimensions(width: 0, height: 1)) {
            _ = try CursorShapePayload(width: 0, height: 1, hotspotX: 0, hotspotY: 0, format: 0, pixels: Data()).encode()
        }
        #expect(throws: AnnexWireError.invalidCursorFormat(9)) {
            _ = try CursorShapePayload(width: 1, height: 1, hotspotX: 0, hotspotY: 0, format: 9, pixels: Data(count: 4)).encode()
        }
        #expect(throws: AnnexWireError.payloadLengthMismatch(expected: 16, actual: 8)) {
            _ = try CursorShapePayload(width: 2, height: 2, hotspotX: 0, hotspotY: 0, format: 0, pixels: Data(count: 8)).encode()
        }

        let pos = CursorPosPayload(visible: true, x: 1234, y: -12)
        let posBytes = pos.encode()
        #expect(posBytes.count == 5)
        #expect(posBytes[0] == 1)
        #expect(Array(posBytes[1..<3]) == [0x04, 0xD2]) // 1234
        #expect(Array(posBytes[3..<5]) == [0xFF, 0xF4]) // -12
        #expect(try CursorPosPayload.decode(from: posBytes) == pos)

        #expect(throws: AnnexWireError.payloadLengthMismatch(expected: 5, actual: 4)) {
            _ = try CursorPosPayload.decode(from: Data([0, 1, 2, 3]))
        }
    }

    @Test("Hello and StreamConfig support HEVC codec id")
    func helloAndStreamConfigSupportHEVC() throws {
        let hello = HelloPayload(
            width: 2360,
            height: 1640,
            fps: 60,
            codec: AnnexWireConstants.codecHEVCAnnexB,
            deviceName: "iPad Air"
        )
        let helloPkt = AnnexPacket(
            msgType: .hello,
            flags: AnnexWireConstants.helloFlagSupportsHEVC | AnnexWireConstants.helloFlagSupportsCursor,
            timestampUs: 10,
            payload: try hello.encode()
        )
        var buf = PacketFrameBuffer()
        buf.append(try helloPkt.encode())
        let decodedPkt = try buf.nextPacket()
        #expect(decodedPkt?.flags == 0x03)
        #expect(try HelloPayload.decode(from: decodedPkt!.payload).codec == AnnexWireConstants.codecHEVCAnnexB)

        let cfg = StreamConfigPayload(
            width: 2360,
            height: 1640,
            fps: 60,
            codec: AnnexWireConstants.codecHEVCAnnexB,
            bitrateKbps: 25_000,
            monitorIndex: 1,
            monitorName: "\\\\.\\DISPLAY2"
        )
        #expect(try StreamConfigPayload.decode(from: cfg.encode()).codec == AnnexWireConstants.codecHEVCAnnexB)
    }
}
