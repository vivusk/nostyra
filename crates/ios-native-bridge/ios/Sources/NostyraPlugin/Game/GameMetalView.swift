#if os(iOS)
import Metal
import NostyraGameLogic
import QuartzCore
import UIKit

/// Fullscreen Metal video surface backed directly by `CAMetalLayer` (no `MTKView.draw()`).
/// Main thread updates `drawableSize` / `contentsScale` in `layoutSubviews()`;
/// the presentation thread uploads pixels and presents directly without touching UIKit.
final class GameMetalView: UIView {
    override class var layerClass: AnyClass { CAMetalLayer.self }

    private var metalLayerRef: CAMetalLayer?
    private let device: MTLDevice?
    private let commandQueue: MTLCommandQueue?
    private let pipelineState: MTLRenderPipelineState?
    private let samplerState: MTLSamplerState?

    private let sizeLock = NSLock()
    private var drawableWidth: Int = 0
    private var drawableHeight: Int = 0
    private var isSurfaceReady = false

    // Accessed only on the presentation thread.
    private struct FrameSlot {
        var texture: MTLTexture?
        var reader: MTLCommandBuffer?
    }
    private var frames = Array(repeating: FrameSlot(), count: 3)
    private var nextFrame = 0

    override init(frame: CGRect) {
        let gpu = MTLCreateSystemDefaultDevice()
        self.device = gpu
        self.commandQueue = gpu?.makeCommandQueue()
        self.pipelineState = gpu.flatMap { Self.makePipeline(device: $0) }
        self.samplerState = gpu.flatMap { Self.makeSampler(device: $0) }
        super.init(frame: frame)
        guard let backingLayer = self.layer as? CAMetalLayer else { return }
        backingLayer.device = gpu
        backingLayer.pixelFormat = .bgra8Unorm
        backingLayer.framebufferOnly = true
        backingLayer.isOpaque = true
        backgroundColor = .black
        isOpaque = true
        isUserInteractionEnabled = false
        self.metalLayerRef = backingLayer
    }

    required init?(coder: NSCoder) {
        fatalError("init(coder:) has not been implemented")
    }

    override func layoutSubviews() {
        super.layoutSubviews()
        guard let layer = metalLayerRef else { return }
        let scale = window?.screen.scale ?? UIScreen.main.scale
        let pixelW = max(0, Int((bounds.width * scale).rounded()))
        let pixelH = max(0, Int((bounds.height * scale).rounded()))
        if layer.contentsScale != scale {
            layer.contentsScale = scale
        }
        let targetSize = CGSize(width: max(1, pixelW), height: max(1, pixelH))
        if layer.drawableSize != targetSize {
            layer.drawableSize = targetSize
        }
        sizeLock.lock()
        drawableWidth = pixelW
        drawableHeight = pixelH
        isSurfaceReady = pixelW > 0 && pixelH > 0
        sizeLock.unlock()
    }

    func markSurfaceDetached() {
        sizeLock.lock()
        isSurfaceReady = false
        sizeLock.unlock()
    }

    /// Uploads a BGRA8888 frame and presents it immediately on the presentation thread.
    /// Does not touch any `UIView` property.
    func render(pixels: UnsafePointer<UInt32>, width: Int, height: Int, displayAspect: Float?) {
        guard width > 0, height > 0 else { return }
        guard let device, let commandQueue, let pipelineState, let samplerState,
              let layer = metalLayerRef else { return }

        sizeLock.lock()
        let ready = isSurfaceReady
        let viewW = drawableWidth
        let viewH = drawableHeight
        sizeLock.unlock()
        guard ready, viewW > 0, viewH > 0 else { return }

        // CPU uploads to shared memory are outside Metal's command ordering.
        // Drop video instead of stalling presentation when the GPU is three frames behind.
        let index = nextFrame
        if let reader = frames[index].reader {
            guard reader.status == .completed || reader.status == .error else { return }
            frames[index].reader = nil
        }
        let texture = frames[index].texture
        if texture?.width != width || texture?.height != height {
            let desc = MTLTextureDescriptor.texture2DDescriptor(
                pixelFormat: .bgra8Unorm,
                width: width,
                height: height,
                mipmapped: false
            )
            desc.usage = [.shaderRead]
            desc.storageMode = .shared
            frames[index].texture = device.makeTexture(descriptor: desc)
        }
        guard let source = frames[index].texture else { return }
        source.replace(
            region: MTLRegionMake2D(0, 0, width, height),
            mipmapLevel: 0,
            withBytes: pixels,
            bytesPerRow: width * 4
        )

        autoreleasepool {
            guard let drawable = layer.nextDrawable(),
                  let commandBuffer = commandQueue.makeCommandBuffer() else { return }
            let pass = MTLRenderPassDescriptor()
            pass.colorAttachments[0].texture = drawable.texture
            pass.colorAttachments[0].loadAction = .clear
            pass.colorAttachments[0].storeAction = .store
            pass.colorAttachments[0].clearColor = MTLClearColor(red: 0, green: 0, blue: 0, alpha: 1)

            guard let encoder = commandBuffer.makeRenderCommandEncoder(descriptor: pass) else { return }
            let dstW = Float(drawable.texture.width)
            let dstH = Float(drawable.texture.height)
            let fit = gameFrameBounds(
                frameWidth: width,
                frameHeight: height,
                viewWidth: dstW,
                viewHeight: dstH,
                fillHeight: false,
                displayAspect: displayAspect
            )
            encoder.setViewport(MTLViewport(
                originX: Double(fit.left),
                originY: Double(fit.top),
                width: max(1, Double(fit.width)),
                height: max(1, Double(fit.height)),
                znear: 0,
                zfar: 1
            ))
            encoder.setRenderPipelineState(pipelineState)
            encoder.setFragmentTexture(source, index: 0)
            encoder.setFragmentSamplerState(samplerState, index: 0)
            encoder.drawPrimitives(type: .triangleStrip, vertexStart: 0, vertexCount: 4)
            encoder.endEncoding()

            commandBuffer.present(drawable)
            frames[index].reader = commandBuffer
            nextFrame = (index + 1) % frames.count
            commandBuffer.commit()
        }
    }

    private static func makeSampler(device: MTLDevice) -> MTLSamplerState? {
        let desc = MTLSamplerDescriptor()
        desc.minFilter = .nearest
        desc.magFilter = .nearest
        desc.mipFilter = .notMipmapped
        desc.sAddressMode = .clampToEdge
        desc.tAddressMode = .clampToEdge
        return device.makeSamplerState(descriptor: desc)
    }

    private static func makePipeline(device: MTLDevice) -> MTLRenderPipelineState? {
        let library: MTLLibrary? =
            device.makeDefaultLibrary()
            ?? (try? device.makeDefaultLibrary(bundle: Bundle(for: GameMetalView.self)))
            ?? (try? device.makeLibrary(source: fallbackShaderSource, options: nil))
        guard let library,
              let vertexFn = library.makeFunction(name: "nostyraBlitVertex"),
              let fragmentFn = library.makeFunction(name: "nostyraBlitFragment") else {
            return nil
        }
        let desc = MTLRenderPipelineDescriptor()
        desc.vertexFunction = vertexFn
        desc.fragmentFunction = fragmentFn
        desc.colorAttachments[0].pixelFormat = .bgra8Unorm
        return try? device.makeRenderPipelineState(descriptor: desc)
    }

    private static let fallbackShaderSource = """
    #include <metal_stdlib>
    using namespace metal;
    struct VertexOut {
        float4 position [[position]];
        float2 texCoord;
    };
    vertex VertexOut nostyraBlitVertex(uint vertexId [[vertex_id]]) {
        constexpr float2 positions[4] = {
            float2(-1.0, -1.0),
            float2( 1.0, -1.0),
            float2(-1.0,  1.0),
            float2( 1.0,  1.0),
        };
        constexpr float2 texCoords[4] = {
            float2(0.0, 1.0),
            float2(1.0, 1.0),
            float2(0.0, 0.0),
            float2(1.0, 0.0),
        };
        VertexOut out;
        out.position = float4(positions[vertexId], 0.0, 1.0);
        out.texCoord = texCoords[vertexId];
        return out;
    }
    fragment float4 nostyraBlitFragment(
        VertexOut in [[stage_in]],
        texture2d<float> source [[texture(0)]],
        sampler nearestSampler [[sampler(0)]]
    ) {
        return source.sample(nearestSampler, in.texCoord);
    }
    """
}
#endif
