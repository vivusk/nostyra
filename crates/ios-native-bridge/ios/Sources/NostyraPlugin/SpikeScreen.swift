#if DEBUG
import MetalKit
import CoreImage

private typealias Present = @convention(c) (
    UnsafePointer<Int32>, UInt32, UInt32, UnsafePointer<Int16>, Int, Double
) -> Bool

@_silgen_name("nostyra_spike_run")
private func run(_ core: UnsafePointer<CChar>, _ rom: UnsafePointer<CChar>,
                 _ present: Present) -> Bool

private func presentFrame(_ pixels: UnsafePointer<Int32>, _ w: UInt32, _ h: UInt32,
                          _ samples: UnsafePointer<Int16>, _ count: Int, _ rate: Double) -> Bool {
    guard let stream = Thread.current.threadDictionary["stream"] as? SpikeStream,
          !Thread.current.isCancelled else { return false }
    return autoreleasepool {
        stream.audio.push(samples, count, rate)
        if w > 0 && h > 0 {
            stream.render(pixels, Int(w), Int(h))
        }
        return true
    }
}

private final class SpikeStream {
    let audio = SpikeAudio()
    let device: MTLDevice
    let context: CIContext
    let queue: MTLCommandQueue
    let view: MTKView
    private var texture: MTLTexture?

    init?() {
        guard let gpu = MTLCreateSystemDefaultDevice(), let commands = gpu.makeCommandQueue()
            else { return nil }
        device = gpu
        queue = commands
        context = CIContext(mtlDevice: gpu)
        view = MTKView(frame: .zero, device: gpu)
        view.framebufferOnly = false
        view.isPaused = true
        view.contentMode = .scaleAspectFit
    }

    func render(_ pixels: UnsafePointer<Int32>, _ w: Int, _ h: Int) {
        if texture?.width != w || texture?.height != h {
            texture = device.makeTexture(descriptor: .texture2DDescriptor(
                pixelFormat: .bgra8Unorm, width: w, height: h, mipmapped: false))
        }
        guard let source = texture else { return }
        source.replace(region: MTLRegionMake2D(0, 0, w, h), mipmapLevel: 0,
                       withBytes: pixels, bytesPerRow: w * 4)
        DispatchQueue.main.sync {
            guard let drawable = view.currentDrawable, let commands = queue.makeCommandBuffer(),
                  let image = CIImage(mtlTexture: source) else { return }
            let bounds = CGRect(origin: .zero, size: view.drawableSize)
            let scale = min(bounds.width / CGFloat(w), bounds.height / CGFloat(h))
            let scaled = image.oriented(.downMirrored).transformed(by: .init(scaleX: scale, y: scale))
            let centered = scaled.transformed(by: .init(
                translationX: bounds.midX - scaled.extent.midX,
                y: bounds.midY - scaled.extent.midY))
            context.render(centered.composited(over: CIImage(color: .black)), to: drawable.texture,
                           commandBuffer: commands, bounds: bounds, colorSpace: CGColorSpaceCreateDeviceRGB())
            commands.present(drawable)
            commands.commit()
            commands.waitUntilCompleted()
            view.releaseDrawables()
        }
    }
}

final class SpikeScreen: UIViewController {
    private let stream: SpikeStream
    private var worker: Thread?

    init?(spike: Void = ()) {
        guard let output = SpikeStream() else { return nil }
        stream = output
        super.init(nibName: nil, bundle: nil)
    }
    required init?(coder: NSCoder) { nil }
    override func loadView() { view = stream.view }

    override func viewDidAppear(_ animated: Bool) {
        super.viewDidAppear(animated)
        guard worker == nil, let core = SpikePaths.core, let rom = SpikePaths.rom else { return }
        let thread = Thread { [stream] in
            Thread.current.threadDictionary["stream"] = stream
            let ok = core.withCString { path in rom.withCString { run(path, $0, presentFrame) } }
            if !ok { NSLog("Unable to open the spike core") }
            stream.audio.stop()
            Thread.current.threadDictionary.removeObject(forKey: "stream")
        }
        thread.name = "nostyra-emulation"
        worker = thread
        thread.start()
    }

    override func viewDidDisappear(_ animated: Bool) {
        super.viewDidDisappear(animated)
        worker?.cancel()
    }
}
#endif
