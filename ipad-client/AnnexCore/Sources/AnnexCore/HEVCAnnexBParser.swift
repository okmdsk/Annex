import Foundation

public enum HEVCNALType: UInt8, Sendable, Equatable {
    case trailR = 1
    case blaWLP = 16
    case blaWRADL = 17
    case blaNLP = 18
    case idrWRADL = 19
    case idrNLP = 20
    case craNUT = 21
    case vps = 32
    case sps = 33
    case pps = 34
    case aud = 35
    case prefixSEI = 39
    case suffixSEI = 40
    case other = 255

    public init(rawNALType: UInt8) {
        let t = rawNALType & 0x3F
        switch t {
        case 1: self = .trailR
        case 16: self = .blaWLP
        case 17: self = .blaWRADL
        case 18: self = .blaNLP
        case 19: self = .idrWRADL
        case 20: self = .idrNLP
        case 21: self = .craNUT
        case 32: self = .vps
        case 33: self = .sps
        case 34: self = .pps
        case 35: self = .aud
        case 39: self = .prefixSEI
        case 40: self = .suffixSEI
        default: self = .other
        }
    }
}

public struct HEVCScannedAccessUnit: Sendable, Equatable {
    public var vpsRange: Range<Int>?
    public var spsRange: Range<Int>?
    public var ppsRange: Range<Int>?
    public var vclRanges: [Range<Int>]
    public var hvccByteCount: Int
    public var isKeyframe: Bool

    public init(
        vpsRange: Range<Int>?,
        spsRange: Range<Int>?,
        ppsRange: Range<Int>?,
        vclRanges: [Range<Int>],
        hvccByteCount: Int,
        isKeyframe: Bool
    ) {
        self.vpsRange = vpsRange
        self.spsRange = spsRange
        self.ppsRange = ppsRange
        self.vclRanges = vclRanges
        self.hvccByteCount = hvccByteCount
        self.isKeyframe = isKeyframe
    }
}

/// Splits HEVC (H.265) Annex-B bitstreams (`00 00 00 01` or `00 00 01`) into NAL units
/// and formats VCL slices into 4-byte big-endian HVCC length-prefixed samples for VideoToolbox.
public enum HEVCAnnexBParser {
    /// Scans an Annex-B access unit without allocating any `Data` copies.
    public static func scanAccessUnit(_ annexB: Data) -> HEVCScannedAccessUnit {
        annexB.withUnsafeBytes { raw in
            guard let bytes = raw.bindMemory(to: UInt8.self).baseAddress else {
                return HEVCScannedAccessUnit(
                    vpsRange: nil,
                    spsRange: nil,
                    ppsRange: nil,
                    vclRanges: [],
                    hvccByteCount: 0,
                    isKeyframe: false
                )
            }
            let count = raw.count
            var vpsRange: Range<Int>?
            var spsRange: Range<Int>?
            var ppsRange: Range<Int>?
            var vclRanges: [Range<Int>] = []
            var hvccByteCount = 0
            var isKeyframe = false

            @inline(__always)
            func recordNAL(_ start: Int, _ end: Int) {
                guard start < end else { return }
                let rawType = (bytes[start] >> 1) & 0x3F
                switch rawType {
                case 32:
                    vpsRange = start..<end
                case 33:
                    spsRange = start..<end
                case 34:
                    ppsRange = start..<end
                case 16...21:
                    isKeyframe = true
                    vclRanges.append(start..<end)
                    hvccByteCount += 4 + (end - start)
                case 0...15, 22...31:
                    vclRanges.append(start..<end)
                    hvccByteCount += 4 + (end - start)
                default:
                    // Skip AUD, SEI, and other non-VCL parameter/supplemental units.
                    break
                }
            }

            var i = 0
            var nalStart: Int?
            while i < count {
                if bytes[i] != 0 {
                    i += 1
                    continue
                }
                let scLen: Int
                if i + 3 < count && bytes[i + 1] == 0 && bytes[i + 2] == 0 && bytes[i + 3] == 1 {
                    scLen = 4
                } else if i + 2 < count && bytes[i + 1] == 0 && bytes[i + 2] == 1 {
                    scLen = 3
                } else {
                    i += 1
                    continue
                }

                if let start = nalStart {
                    recordNAL(start, i)
                }
                nalStart = i + scLen
                i += scLen
            }

            if let start = nalStart {
                recordNAL(start, count)
            }

            return HEVCScannedAccessUnit(
                vpsRange: vpsRange,
                spsRange: spsRange,
                ppsRange: ppsRange,
                vclRanges: vclRanges,
                hvccByteCount: hvccByteCount,
                isKeyframe: isKeyframe
            )
        }
    }

    /// Writes VCL slices as 4-byte big-endian HVCC length-prefixed samples directly into `destination`.
    /// Caller must ensure `destination` has at least `scanned.hvccByteCount` bytes available.
    @discardableResult
    public static func writeHVCC(
        from annexB: Data,
        scanned: HEVCScannedAccessUnit,
        into destination: UnsafeMutableRawPointer
    ) -> Int {
        annexB.withUnsafeBytes { raw in
            guard let srcBase = raw.baseAddress else { return 0 }
            var written = 0
            for range in scanned.vclRanges {
                let nalLen = range.count
                guard nalLen > 0 else { continue }
                let lenBE = UInt32(nalLen).bigEndian
                withUnsafeBytes(of: lenBE) { lenBytes in
                    guard let lenPtr = lenBytes.baseAddress else { return }
                    destination.advanced(by: written).copyMemory(from: lenPtr, byteCount: 4)
                }
                written += 4
                destination.advanced(by: written).copyMemory(
                    from: srcBase.advanced(by: range.lowerBound),
                    byteCount: nalLen
                )
                written += nalLen
            }
            return written
        }
    }
}
