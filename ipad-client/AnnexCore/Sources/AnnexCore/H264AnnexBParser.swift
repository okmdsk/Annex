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

/// Splits H.264 Annex-B bitstreams (`00 00 00 01` or `00 00 01`) into NAL units
/// and formats VCL slices into 4-byte big-endian AVCC length-prefixed samples for VideoToolbox.
public enum H264AnnexBParser {
    public static func splitNALUnits(_ annexB: Data) -> [H264NALUnit] {
        let bytes = Array(annexB)
        let count = bytes.count
        var nals: [H264NALUnit] = []
        var i = 0
        var nalStart: Int?

        while i < count {
            let scLen: Int
            if i + 3 < count && bytes[i] == 0 && bytes[i + 1] == 0 && bytes[i + 2] == 0 && bytes[i + 3] == 1 {
                scLen = 4
            } else if i + 2 < count && bytes[i] == 0 && bytes[i + 1] == 0 && bytes[i + 2] == 1 {
                scLen = 3
            } else {
                i += 1
                continue
            }

            if let start = nalStart, start < i {
                nals.append(H264NALUnit(data: Data(bytes[start..<i])))
            }
            nalStart = i + scLen
            i += scLen
        }

        if let start = nalStart, start < count {
            nals.append(H264NALUnit(data: Data(bytes[start..<count])))
        }

        return nals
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
