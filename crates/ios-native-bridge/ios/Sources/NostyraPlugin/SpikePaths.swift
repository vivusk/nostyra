import Foundation

enum SpikePaths {
    static var core: String? {
        Bundle.main.privateFrameworksURL?
            .appendingPathComponent("snes9x_libretro.framework/snes9x_libretro").path
    }
    static var rom: String? {
        Bundle.main.path(forResource: "nostyra-test", ofType: "sfc")
    }
}
