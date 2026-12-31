import CoreVideo
import Metal
import QuartzCore
import AnnexCore
import SwiftUI
import UIKit

struct QuadUniforms {
    var scale: SIMD2<Float>
}

struct CursorUniforms {
    var videoSize: SIMD2<Float>
    var cursorOrigin: SIMD2<Float>
    var cursorSize: SIMD2<Float>
    var visible: UInt32
    var format: UInt32
}

/// Zero-copy CVPixelBuffer (NV12) -> CAMetalLayer renderer running off the main thread
/// with double-buffered drawables, frame coalescing, and single-pass remote cursor compositing.
final class MetalVideoRenderer {
    private static let textureCacheFlushInterval: UInt64 = 60

    private let device: MTLDevice?
    private let commandQueue: MTLCommandQueue?
    private let renderQueue = DispatchQueue(label: "com.annex.display.render", qos: .userInteractive)
    private var pipelineState: MTLRenderPipelineState?
    private var textureCache: CVMetalTextureCache?
    private var fallbackCursorTexture: MTLTexture?

    private let lock = NSLock()
    private var latestPixelBuffer: CVPixelBuffer?
    private var videoSize: CGSize = CGSize(width: 2360, height: 1640)
    private var drawableSize: CGSize = .zero
    private var renderScheduled = false
    private weak var metalLayer: CAMetalLayer?

    private var cursorTexture: MTLTexture?
    private var cursorVisible: Bool = false
    private var cursorPos: SIMD2<Float> = .zero
    private var cursorHotspot: SIMD2<Float> = .zero
    private var cursorSize: SIMD2<Float> = .zero
    private var cursorFormat: UInt32 = 0

    // Accessed only on `renderQueue`.
    private var renderedFrameCount: UInt64 = 0

    init() {
        let dev = MTLCreateSystemDefaultDevice()
        self.device = dev
        self.commandQueue = dev?.makeCommandQueue()

        if let dev {
            CVMetalTextureCacheCreate(kCFAllocatorDefault, nil, dev, nil, &textureCache)
            buildPipeline(device: dev)
            fallbackCursorTexture = makeFallbackCursorTexture(device: dev)
        }
    }

    private func makeFallbackCursorTexture(device: MTLDevice) -> MTLTexture? {
        let desc = MTLTextureDescriptor.texture2DDescriptor(
            pixelFormat: .bgra8Unorm,
            width: 1,
            height: 1,
            mipmapped: false
        )
        desc.usage = [.shaderRead]
        guard let tex = device.makeTexture(descriptor: desc) else { return nil }
        var zero: [UInt8] = [0, 0, 0, 0]
        tex.replace(
            region: MTLRegionMake2D(0, 0, 1, 1),
            mipmapLevel: 0,
            withBytes: &zero,
            bytesPerRow: 4
        )
        return tex
    }

    func attach(layer: CAMetalLayer) {
        layer.device = device
        layer.pixelFormat = .bgra8Unorm
        layer.framebufferOnly = true
        layer.maximumDrawableCount = 2
        layer.presentsWithTransaction = false
        layer.isOpaque = true
        layer.backgroundColor = UIColor.black.cgColor

        lock.lock()
        metalLayer = layer
        let size = layer.drawableSize
        if size.width > 0 && size.height > 0 {
            drawableSize = size
        }
        lock.unlock()
    }

    func updateDrawableSize(_ size: CGSize) {
        var shouldRender = false
        lock.lock()
        drawableSize = size
        if latestPixelBuffer != nil && size.width > 0 && size.height > 0 && !renderScheduled {
            renderScheduled = true
            shouldRender = true
        }
        lock.unlock()

        if shouldRender {
            renderQueue.async { [weak self] in
                self?.renderLatestFrame()
            }
        }
    }

    func setVideoSize(_ size: CGSize) {
        lock.lock()
        videoSize = size
        lock.unlock()
    }

    func enqueue(pixelBuffer: CVPixelBuffer) {
        var shouldRender = false
        lock.lock()
        latestPixelBuffer = pixelBuffer
        let w = CGFloat(CVPixelBufferGetWidth(pixelBuffer))
        let h = CGFloat(CVPixelBufferGetHeight(pixelBuffer))
        if w > 0 && h > 0 {
            videoSize = CGSize(width: w, height: h)
        }
        if !renderScheduled {
            renderScheduled = true
            shouldRender = true
        }
        lock.unlock()

        if shouldRender {
            renderQueue.async { [weak self] in
                self?.renderLatestFrame()
            }
        }
    }

    func updateCursorShape(_ shape: CursorShapePayload) {
        guard let device else { return }
        let w = Int(shape.width)
        let h = Int(shape.height)
        guard w > 0, h > 0,
              w <= Int(AnnexWireConstants.maxCursorDim),
              h <= Int(AnnexWireConstants.maxCursorDim),
              shape.pixels.count == w * h * 4
        else { return }

        var tex: MTLTexture?
        lock.lock()
        if let existing = cursorTexture, existing.width == w, existing.height == h {
            tex = existing
        }
        lock.unlock()

        if tex == nil {
            let desc = MTLTextureDescriptor.texture2DDescriptor(
                pixelFormat: .bgra8Unorm,
                width: w,
                height: h,
                mipmapped: false
            )
            desc.usage = [.shaderRead]
            tex = device.makeTexture(descriptor: desc)
        }

        guard let uploadTex = tex else { return }
        shape.pixels.withUnsafeBytes { raw in
            guard let base = raw.baseAddress else { return }
            uploadTex.replace(
                region: MTLRegionMake2D(0, 0, w, h),
                mipmapLevel: 0,
                withBytes: base,
                bytesPerRow: w * 4
            )
        }

        var shouldRender = false
        lock.lock()
        cursorTexture = uploadTex
        cursorSize = SIMD2<Float>(Float(w), Float(h))
        cursorHotspot = SIMD2<Float>(Float(shape.hotspotX), Float(shape.hotspotY))
        cursorFormat = UInt32(shape.format)
        if latestPixelBuffer != nil && cursorVisible && !renderScheduled {
            renderScheduled = true
            shouldRender = true
        }
        lock.unlock()

        if shouldRender {
            renderQueue.async { [weak self] in
                self?.renderLatestFrame()
            }
        }
    }

    func updateCursorPosition(_ pos: CursorPosPayload) {
        var shouldRender = false
        lock.lock()
        cursorVisible = pos.visible
        cursorPos = SIMD2<Float>(Float(pos.x), Float(pos.y))
        if latestPixelBuffer != nil && !renderScheduled {
            renderScheduled = true
            shouldRender = true
        }
        lock.unlock()

        if shouldRender {
            renderQueue.async { [weak self] in
                self?.renderLatestFrame()
            }
        }
    }

    func clear() {
        lock.lock()
        latestPixelBuffer = nil
        renderScheduled = false
        cursorVisible = false
        cursorTexture = nil
        cursorSize = .zero
        cursorHotspot = .zero
        cursorPos = .zero
        cursorFormat = 0
        lock.unlock()

        renderQueue.async { [weak self] in
            guard let self, let cache = self.textureCache else { return }
            self.renderedFrameCount = 0
            CVMetalTextureCacheFlush(cache, 0)
        }
    }

    private func buildPipeline(device: MTLDevice) {
        guard let library = device.makeDefaultLibrary(),
              let vert = library.makeFunction(name: "vertex_passthrough"),
              let frag = library.makeFunction(name: "fragment_nv12_bt709")
        else { return }

        let desc = MTLRenderPipelineDescriptor()
        desc.vertexFunction = vert
        desc.fragmentFunction = frag
        desc.colorAttachments[0].pixelFormat = .bgra8Unorm
        pipelineState = try? device.makeRenderPipelineState(descriptor: desc)
    }

    private func renderLatestFrame() {
        autoreleasepool {
            lock.lock()
            let pixelBuffer = latestPixelBuffer
            let vSize = videoSize
            let dSize = drawableSize
            let layer = metalLayer
            let cTex = cursorTexture
            let cVisible = cursorVisible && cTex != nil
            let cOrigin = cursorPos - cursorHotspot
            let cSize = cursorSize
            let cFormat = cursorFormat
            renderScheduled = false
            lock.unlock()

            guard let pixelBuffer,
                  let layer,
                  let pipelineState,
                  let commandQueue,
                  let textureCache,
                  let boundCursorTex = cTex ?? fallbackCursorTexture,
                  dSize.width > 0,
                  dSize.height > 0,
                  let drawable = layer.nextDrawable()
            else { return }

            let width = CVPixelBufferGetWidth(pixelBuffer)
            let height = CVPixelBufferGetHeight(pixelBuffer)

            var yTexRef: CVMetalTexture?
            var uvTexRef: CVMetalTexture?

            let yStatus = CVMetalTextureCacheCreateTextureFromImage(
                kCFAllocatorDefault,
                textureCache,
                pixelBuffer,
                nil,
                .r8Unorm,
                width,
                height,
                0,
                &yTexRef
            )
            let uvStatus = CVMetalTextureCacheCreateTextureFromImage(
                kCFAllocatorDefault,
                textureCache,
                pixelBuffer,
                nil,
                .rg8Unorm,
                width / 2,
                height / 2,
                1,
                &uvTexRef
            )

            guard yStatus == kCVReturnSuccess,
                  uvStatus == kCVReturnSuccess,
                  let yTexRef,
                  let uvTexRef,
                  let yTexture = CVMetalTextureGetTexture(yTexRef),
                  let uvTexture = CVMetalTextureGetTexture(uvTexRef)
            else { return }

            let fit = DisplayProfile.aspectFitRect(viewSize: dSize, videoSize: vSize)
            let scaleX = Float(fit.width / dSize.width)
            let scaleY = Float(fit.height / dSize.height)
            var uniforms = QuadUniforms(scale: SIMD2<Float>(scaleX, scaleY))
            var cursorUniforms = CursorUniforms(
                videoSize: SIMD2<Float>(Float(width), Float(height)),
                cursorOrigin: cOrigin,
                cursorSize: cSize,
                visible: cVisible ? 1 : 0,
                format: cFormat
            )

            let descriptor = MTLRenderPassDescriptor()
            descriptor.colorAttachments[0].texture = drawable.texture
            descriptor.colorAttachments[0].storeAction = .store
            if abs(scaleX - 1.0) < 0.001 && abs(scaleY - 1.0) < 0.001 {
                descriptor.colorAttachments[0].loadAction = .dontCare
            } else {
                descriptor.colorAttachments[0].loadAction = .clear
                descriptor.colorAttachments[0].clearColor = MTLClearColor(red: 0, green: 0, blue: 0, alpha: 1)
            }

            guard let commandBuffer = commandQueue.makeCommandBuffer(),
                  let encoder = commandBuffer.makeRenderCommandEncoder(descriptor: descriptor)
            else { return }

            encoder.setRenderPipelineState(pipelineState)
            encoder.setVertexBytes(&uniforms, length: MemoryLayout<QuadUniforms>.size, index: 0)
            encoder.setFragmentBytes(&cursorUniforms, length: MemoryLayout<CursorUniforms>.size, index: 0)
            encoder.setFragmentTexture(yTexture, index: 0)
            encoder.setFragmentTexture(uvTexture, index: 1)
            encoder.setFragmentTexture(boundCursorTex, index: 2)
            encoder.drawPrimitives(type: .triangleStrip, vertexStart: 0, vertexCount: 4)
            encoder.endEncoding()

            commandBuffer.present(drawable)
            commandBuffer.commit()

            renderedFrameCount &+= 1
            if renderedFrameCount % Self.textureCacheFlushInterval == 0 {
                CVMetalTextureCacheFlush(textureCache, 0)
            }
        }
    }
}

final class MetalLayerUIView: UIView {
    override class var layerClass: AnyClass {
        CAMetalLayer.self
    }

    var metalLayer: CAMetalLayer {
        layer as! CAMetalLayer
    }

    weak var renderer: MetalVideoRenderer? {
        didSet {
            if let renderer {
                renderer.attach(layer: metalLayer)
                updateDrawableSize()
            }
        }
    }

    override init(frame: CGRect) {
        super.init(frame: frame)
        configureView()
    }

    required init?(coder: NSCoder) {
        super.init(coder: coder)
        configureView()
    }

    private func configureView() {
        isOpaque = true
        backgroundColor = .black
        isUserInteractionEnabled = false
        contentMode = .scaleToFill
    }

    override func didMoveToWindow() {
        super.didMoveToWindow()
        updateDrawableSize()
    }

    override func layoutSubviews() {
        super.layoutSubviews()
        updateDrawableSize()
    }

    private func updateDrawableSize() {
        let scale = traitCollection.displayScale > 0
            ? traitCollection.displayScale
            : (window?.screen.scale ?? 2.0)
        if metalLayer.contentsScale != scale {
            metalLayer.contentsScale = scale
        }
        let pixelSize = CGSize(
            width: (bounds.width * scale).rounded(),
            height: (bounds.height * scale).rounded()
        )
        guard pixelSize.width > 0 && pixelSize.height > 0 else { return }
        if metalLayer.drawableSize != pixelSize {
            metalLayer.drawableSize = pixelSize
        }
        renderer?.updateDrawableSize(pixelSize)
    }
}

struct MetalVideoView: UIViewRepresentable {
    let renderer: MetalVideoRenderer

    func makeUIView(context: Context) -> MetalLayerUIView {
        let view = MetalLayerUIView()
        view.renderer = renderer
        return view
    }

    func updateUIView(_ uiView: MetalLayerUIView, context: Context) {}
}
