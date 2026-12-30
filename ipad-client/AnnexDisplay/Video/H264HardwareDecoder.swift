import CoreMedia
import CoreVideo
import Foundation
import AnnexCore
import VideoToolbox

/// Ultra-low-latency hardware H.264 decoder powered by VideoToolbox.
final class H264HardwareDecoder {
    var onFrameDecoded: ((CVPixelBuffer) -> Void)?
    var onKeyframeRequested: (() -> Void)?

    private var formatDescription: CMVideoFormatDescription?
    private var decompressionSession: VTDecompressionSession?
    private var currentSPS: Data?
    private var currentPPS: Data?
    private var awaitingKeyframe = true

    deinit {
        invalidateSession()
    }

    func reset() {
        invalidateSession()
        currentSPS = nil
        currentPPS = nil
        awaitingKeyframe = true
    }

    func decode(annexB: Data, timestampUs: UInt64) {
        let scanned = H264AnnexBParser.scanAccessUnit(annexB)

        if let spsRange = scanned.spsRange, let ppsRange = scanned.ppsRange {
            let spsMatches = matches(currentSPS, data: annexB, range: spsRange)
            let ppsMatches = matches(currentPPS, data: annexB, range: ppsRange)
            if !spsMatches || !ppsMatches || decompressionSession == nil {
                let base = annexB.startIndex
                let sps = Data(annexB[(base + spsRange.lowerBound)..<(base + spsRange.upperBound)])
                let pps = Data(annexB[(base + ppsRange.lowerBound)..<(base + ppsRange.upperBound)])
                currentSPS = sps
                currentPPS = pps
                recreateSession(sps: sps, pps: pps)
            }
        }

        guard let session = decompressionSession, let formatDesc = formatDescription else {
            onKeyframeRequested?()
            return
        }

        if awaitingKeyframe {
            guard scanned.isKeyframe else {
                onKeyframeRequested?()
                return
            }
            awaitingKeyframe = false
        }

        let dataCount = scanned.avccByteCount
        guard dataCount > 0 else { return }

        var blockBuffer: CMBlockBuffer?
        let statusCreate = CMBlockBufferCreateWithMemoryBlock(
            allocator: kCFAllocatorDefault,
            memoryBlock: nil,
            blockLength: dataCount,
            blockAllocator: kCFAllocatorDefault,
            customBlockSource: nil,
            offsetToData: 0,
            dataLength: dataCount,
            flags: kCMBlockBufferAssureMemoryNowFlag,
            blockBufferOut: &blockBuffer
        )
        guard statusCreate == kCMBlockBufferNoErr, let block = blockBuffer else { return }

        var totalLen = 0
        var dataPtr: UnsafeMutablePointer<CChar>?
        let ptrStatus = CMBlockBufferGetDataPointer(
            block,
            atOffset: 0,
            lengthAtOffsetOut: nil,
            totalLengthOut: &totalLen,
            dataPointerOut: &dataPtr
        )
        guard ptrStatus == kCMBlockBufferNoErr, let dataPtr, totalLen >= dataCount else { return }

        let written = H264AnnexBParser.writeAVCC(
            from: annexB,
            scanned: scanned,
            into: UnsafeMutableRawPointer(dataPtr)
        )
        guard written == dataCount else { return }

        var sampleBuffer: CMSampleBuffer?
        var timing = CMSampleTimingInfo(
            duration: CMTime.invalid,
            presentationTimeStamp: CMTime(value: CMTimeValue(timestampUs), timescale: 1_000_000),
            decodeTimeStamp: CMTime.invalid
        )
        var sampleSizes = [dataCount]

        let sampleStatus = CMSampleBufferCreateReady(
            allocator: kCFAllocatorDefault,
            dataBuffer: block,
            formatDescription: formatDesc,
            sampleCount: 1,
            sampleTimingEntryCount: 1,
            sampleTimingArray: &timing,
            sampleSizeEntryCount: 1,
            sampleSizeArray: &sampleSizes,
            sampleBufferOut: &sampleBuffer
        )
        guard sampleStatus == noErr, let sample = sampleBuffer else { return }

        if let attachments = CMSampleBufferGetSampleAttachmentsArray(sample, createIfNecessary: true) {
            let dict = unsafeBitCast(CFArrayGetValueAtIndex(attachments, 0), to: CFMutableDictionary.self)
            CFDictionarySetValue(
                dict,
                Unmanaged.passUnretained(kCMSampleAttachmentKey_DisplayImmediately).toOpaque(),
                Unmanaged.passUnretained(kCFBooleanTrue).toOpaque()
            )
        }

        let decodeFlags: VTDecodeFrameFlags = [._EnableAsynchronousDecompression, ._1xRealTimePlayback]
        var infoFlags = VTDecodeInfoFlags()

        let decodeStatus = VTDecompressionSessionDecodeFrame(
            session,
            sampleBuffer: sample,
            flags: decodeFlags,
            frameRefcon: nil,
            infoFlagsOut: &infoFlags
        )

        if decodeStatus != noErr {
            awaitingKeyframe = true
            onKeyframeRequested?()
        }
    }

    private func recreateSession(sps: Data, pps: Data) {
        invalidateSession()

        var newFormatDesc: CMVideoFormatDescription?
        let status = sps.withUnsafeBytes { spsRaw -> OSStatus in
            pps.withUnsafeBytes { ppsRaw -> OSStatus in
                guard let spsPtr = spsRaw.bindMemory(to: UInt8.self).baseAddress,
                      let ppsPtr = ppsRaw.bindMemory(to: UInt8.self).baseAddress
                else {
                    return -1
                }
                let parameterSets: [UnsafePointer<UInt8>] = [spsPtr, ppsPtr]
                let parameterSizes: [Int] = [sps.count, pps.count]
                return CMVideoFormatDescriptionCreateFromH264ParameterSets(
                    allocator: kCFAllocatorDefault,
                    parameterSetCount: 2,
                    parameterSetPointers: parameterSets,
                    parameterSetSizes: parameterSizes,
                    nalUnitHeaderLength: 4,
                    formatDescriptionOut: &newFormatDesc
                )
            }
        }
        guard status == noErr, let formatDesc = newFormatDesc else {
            return
        }
        formatDescription = formatDesc

        let destAttributes: [CFString: Any] = [
            kCVPixelBufferPixelFormatTypeKey: kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange,
            kCVPixelBufferMetalCompatibilityKey: true,
            kCVPixelBufferIOSurfacePropertiesKey: [:] as [CFString: Any],
        ]

        var callbackRecord = VTDecompressionOutputCallbackRecord(
            decompressionOutputCallback: { refcon, _, status, _, imageBuffer, _, _ in
                guard status == noErr, let refcon, let pixelBuffer = imageBuffer else { return }
                let decoder = Unmanaged<H264HardwareDecoder>.fromOpaque(refcon).takeUnretainedValue()
                decoder.onFrameDecoded?(pixelBuffer)
            },
            decompressionOutputRefCon: Unmanaged.passUnretained(self).toOpaque()
        )

        var newSession: VTDecompressionSession?
        let sessionStatus = VTDecompressionSessionCreate(
            allocator: kCFAllocatorDefault,
            formatDescription: formatDesc,
            decoderSpecification: nil,
            imageBufferAttributes: destAttributes as CFDictionary,
            outputCallback: &callbackRecord,
            decompressionSessionOut: &newSession
        )
        guard sessionStatus == noErr, let session = newSession else {
            return
        }

        VTSessionSetProperty(session, key: kVTDecompressionPropertyKey_RealTime, value: kCFBooleanTrue)
        decompressionSession = session
    }

    private func matches(_ existing: Data?, data: Data, range: Range<Int>) -> Bool {
        guard let existing, existing.count == range.count else { return false }
        return existing.withUnsafeBytes { existingRaw in
            data.withUnsafeBytes { dataRaw in
                guard let a = existingRaw.baseAddress, let b = dataRaw.baseAddress else {
                    return existing.isEmpty && range.isEmpty
                }
                return memcmp(a, b.advanced(by: range.lowerBound), range.count) == 0
            }
        }
    }

    private func invalidateSession() {
        if let session = decompressionSession {
            VTDecompressionSessionWaitForAsynchronousFrames(session)
            VTDecompressionSessionInvalidate(session)
        }
        decompressionSession = nil
        formatDescription = nil
    }
}
