import CoreVideo
import Metal
import MetalKit
import MillerCore
import SwiftUI

struct QuadUniforms {
    var scale: SIMD2<Float>
}

/// Zero-copy CVPixelBuffer (NV12) -> Metal renderer drawing on demand for minimum frame latency.
final class MetalVideoRenderer: NSObject, MTKViewDelegate {
    private let device: MTLDevice?
    private let commandQueue: MTLCommandQueue?
    private var pipelineState: MTLRenderPipelineState?
    private var textureCache: CVMetalTextureCache?

    private let lock = NSLock()
    private var currentPixelBuffer: CVPixelBuffer?
    private var videoSize: CGSize = CGSize(width: 2360, height: 1640)
    private weak var mtkView: MTKView?

    override init() {
        let dev = MTLCreateSystemDefaultDevice()
        self.device = dev
        self.commandQueue = dev?.makeCommandQueue()
        super.init()

        if let dev {
            CVMetalTextureCacheCreate(kCFAllocatorDefault, nil, dev, nil, &textureCache)
            buildPipeline(device: dev)
        }
    }

    func attach(view: MTKView) {
        mtkView = view
        view.device = device
        view.delegate = self
        view.colorPixelFormat = .bgra8Unorm
        view.framebufferOnly = true
        view.isPaused = true
        view.enableSetNeedsDisplay = false
        view.clearColor = MTLClearColor(red: 0, green: 0, blue: 0, alpha: 1)
    }

    func setVideoSize(_ size: CGSize) {
        lock.lock()
        videoSize = size
        lock.unlock()
    }

    func enqueue(pixelBuffer: CVPixelBuffer) {
        lock.lock()
        currentPixelBuffer = pixelBuffer
        let w = CGFloat(CVPixelBufferGetWidth(pixelBuffer))
        let h = CGFloat(CVPixelBufferGetHeight(pixelBuffer))
        if w > 0 && h > 0 {
            videoSize = CGSize(width: w, height: h)
        }
        lock.unlock()

        DispatchQueue.main.async { [weak self] in
            self?.mtkView?.draw()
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

    func mtkView(_ view: MTKView, drawableSizeWillChange size: CGSize) {
        view.draw()
    }

    func draw(in view: MTKView) {
        lock.lock()
        let pixelBuffer = currentPixelBuffer
        let vSize = videoSize
        lock.unlock()

        guard let pixelBuffer,
              let pipelineState,
              let commandQueue,
              let textureCache,
              let drawable = view.currentDrawable,
              let descriptor = view.currentRenderPassDescriptor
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

        let drawSize = view.drawableSize
        let fit = DisplayProfile.aspectFitRect(viewSize: drawSize, videoSize: vSize)
        let scaleX = drawSize.width > 0 ? Float(fit.width / drawSize.width) : 1.0
        let scaleY = drawSize.height > 0 ? Float(fit.height / drawSize.height) : 1.0
        var uniforms = QuadUniforms(scale: SIMD2<Float>(scaleX, scaleY))

        guard let commandBuffer = commandQueue.makeCommandBuffer(),
              let encoder = commandBuffer.makeRenderCommandEncoder(descriptor: descriptor)
        else { return }

        encoder.setRenderPipelineState(pipelineState)
        encoder.setVertexBytes(&uniforms, length: MemoryLayout<QuadUniforms>.size, index: 0)
        encoder.setFragmentTexture(yTexture, index: 0)
        encoder.setFragmentTexture(uvTexture, index: 1)
        encoder.drawPrimitives(type: .triangleStrip, vertexStart: 0, vertexCount: 4)
        encoder.endEncoding()

        commandBuffer.present(drawable)
        commandBuffer.commit()
    }
}

struct MetalVideoView: UIViewRepresentable {
    let renderer: MetalVideoRenderer

    func makeUIView(context: Context) -> MTKView {
        let view = MTKView()
        renderer.attach(view: view)
        return view
    }

    func updateUIView(_ uiView: MTKView, context: Context) {}
}
