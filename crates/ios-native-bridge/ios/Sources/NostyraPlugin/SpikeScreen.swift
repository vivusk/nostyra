#if DEBUG
import MetalKit
import CoreImage

import NostyraFFI

private func run(_ core: String, _ rom: String, _ stream: SpikeStream) {
    let root = FileManager.default.temporaryDirectory.appendingPathComponent("spike")
    defer {
        nostyra_game_close(0, 0)
        stream.audio.stop()
        if let error = nostyra_game_take_error() {
            nostyra_string_free(error)
            NSLog("Spike session failed")
        }
    }
    guard nostyra_game_open(core, rom, root.appendingPathComponent("system").path,
                            root.appendingPathComponent("save").path,
                            root.appendingPathComponent("journal").path,
                            root.appendingPathComponent("states").path) else { return }
    let rate = nostyra_game_sample_rate()
    let interval = 1 / nostyra_game_fps()
    var deadline = CACurrentMediaTime()
    var frames = 0
    while !Thread.current.isCancelled && nostyra_game_frame(0, true, true) {
        autoreleasepool {
            var count = 0
            if let audio = nostyra_game_audio(&count) {
                stream.audio.push(audio, count, rate)
            }
            var w: UInt32 = 0, h: UInt32 = 0
            if let pixels = nostyra_game_pixels(&w, &h) {
                stream.render(pixels, Int(w), Int(h))
                if frames == 0 { NSLog("Spike frame %ux%u, %d samples", w, h, count) }
            }
        }
        frames += 1
        deadline += interval
        let now = CACurrentMediaTime()
        if deadline > now { Thread.sleep(forTimeInterval: deadline - now) }
        else if now - deadline > interval { deadline = now }
    }
    nostyra_game_flush()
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

    func render(_ pixels: UnsafePointer<UInt32>, _ w: Int, _ h: Int) {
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
            run(core, rom, stream)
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
