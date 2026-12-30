import Foundation

public enum H264NALType: UInt8, Sendable, Equatable {
    case nonIDRSlice = 1
    case idrSlice = 5
    case sei = 6
    case sps = 7
    case pps = 8
    case aud = 9
    case unknown = 0

    public init(rawNALType: UInt8) {
        switch rawNALType & 0x1F {
        case 1: self = .nonIDRSlice
        case 5: self = .idrSlice
        case 6: self = .sei
        case 7: self = .sps
        case 8: self = .pps
        case 9: self = .aud
        default: self = .unknown
        }
    }
}

public struct H264NALUnit: Sendable, Equatable {
    public let type: H264NALType
    public let rawType: UInt8
    public let data: Data

    public init(data: Data) {
        self.data = data
        let first = data.first ?? 0
        self.rawType = first & 0x1F
        self.type = H264NALType(rawNALType: self.rawType)
    }

    public var isVCL: Bool {
        type == .idrSlice || type == .nonIDRSlice
    }
}

public struct H264ParsedAccessUnit: Sendable, Equatable {
    public var sps: Data?
    public var pps: Data?
    public var nals: [H264NALUnit]
    public var avccSampleData: Data
    public var isKeyframe: Bool

    public init(sps: Data?, pps: Data?, nals: [H264NALUnit], avccSampleData: Data, isKeyframe: Bool) {
        self.sps = sps
        self.pps = pps
        self.nals = nals
        self.avccSampleData = avccSampleData
        self.isKeyframe = isKeyframe
    }
}

public struct H264ScannedAccessUnit: Sendable, Equatable {
    public var spsRange: Range<Int>?
    public var ppsRange: Range<Int>?
    public var vclRanges: [Range<Int>]
    public var avccByteCount: Int
    public var isKeyframe: Bool

    public init(
        spsRange: Range<Int>?,
        ppsRange: Range<Int>?,
        vclRanges: [Range<Int>],
        avccByteCount: Int,
        isKeyframe: Bool
    ) {
        self.spsRange = spsRange
        self.ppsRange = ppsRange
        self.vclRanges = vclRanges
        self.avccByteCount = avccByteCount
        self.isKeyframe = isKeyframe
    }
}

/// Splits H.264 Annex-B bitstreams (`00 00 00 01` or `00 00 01`) into NAL units
/// and formats VCL slices into 4-byte big-endian AVCC length-prefixed samples for VideoToolbox.
public enum H264AnnexBParser {
    private static func scanNALRanges(_ annexB: Data) -> [Range<Int>] {
        annexB.withUnsafeBytes { raw in
            guard let bytes = raw.bindMemory(to: UInt8.self).baseAddress else { return [] }
            let count = raw.count
            var ranges: [Range<Int>] = []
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

                if let start = nalStart, start < i {
                    ranges.append(start..<i)
                }
                nalStart = i + scLen
                i += scLen
            }

            if let start = nalStart, start < count {
                ranges.append(start..<count)
            }

            return ranges
        }
    }

    public static func splitNALUnits(_ annexB: Data) -> [H264NALUnit] {
        let base = annexB.startIndex
        return scanNALRanges(annexB).map { range in
            H264NALUnit(data: Data(annexB[(base + range.lowerBound)..<(base + range.upperBound)]))
        }
    }

    /// Scans an Annex-B access unit without allocating any `Data` copies.
    public static func scanAccessUnit(_ annexB: Data) -> H264ScannedAccessUnit {
        annexB.withUnsafeBytes { raw in
            guard let bytes = raw.bindMemory(to: UInt8.self).baseAddress else {
                return H264ScannedAccessUnit(
                    spsRange: nil,
                    ppsRange: nil,
                    vclRanges: [],
                    avccByteCount: 0,
                    isKeyframe: false
                )
            }
            let count = raw.count
            var spsRange: Range<Int>?
            var ppsRange: Range<Int>?
            var vclRanges: [Range<Int>] = []
            var avccByteCount = 0
            var isKeyframe = false

            @inline(__always)
            func recordNAL(_ start: Int, _ end: Int) {
                guard start < end else { return }
                let nalType = H264NALType(rawNALType: bytes[start])
                switch nalType {
                case .sps:
                    spsRange = start..<end
                case .pps:
                    ppsRange = start..<end
                case .idrSlice:
                    isKeyframe = true
                    vclRanges.append(start..<end)
                    avccByteCount += 4 + (end - start)
                case .nonIDRSlice:
                    vclRanges.append(start..<end)
                    avccByteCount += 4 + (end - start)
                default:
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

            return H264ScannedAccessUnit(
                spsRange: spsRange,
                ppsRange: ppsRange,
                vclRanges: vclRanges,
                avccByteCount: avccByteCount,
                isKeyframe: isKeyframe
            )
        }
    }

    /// Writes VCL slices as 4-byte big-endian AVCC length-prefixed samples directly into `destination`.
    /// Caller must ensure `destination` has at least `scanned.avccByteCount` bytes available.
    @discardableResult
    public static func writeAVCC(
        from annexB: Data,
        scanned: H264ScannedAccessUnit,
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

    public static func parseAccessUnit(_ annexB: Data) -> H264ParsedAccessUnit {
        let nals = splitNALUnits(annexB)
        var sps: Data?
        var pps: Data?
        var isKeyframe = false
        var avcc = Data(capacity: annexB.count + 16)

        for nal in nals {
            switch nal.type {
            case .sps:
                sps = nal.data
            case .pps:
                pps = nal.data
            case .idrSlice:
                isKeyframe = true
                appendAVCC(nal.data, to: &avcc)
            case .nonIDRSlice:
                appendAVCC(nal.data, to: &avcc)
            default:
                break
            }
        }

        return H264ParsedAccessUnit(
            sps: sps,
            pps: pps,
            nals: nals,
            avccSampleData: avcc,
            isKeyframe: isKeyframe
        )
    }

    private static func appendAVCC(_ nal: Data, to out: inout Data) {
        guard !nal.isEmpty else { return }
        let length = UInt32(nal.count).bigEndian
        withUnsafeBytes(of: length) { out.append(contentsOf: $0) }
        out.append(nal)
    }
}
