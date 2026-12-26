#if os(iOS)
import CoreHaptics
import Foundation
import GameController
#if canImport(NostyraFFI)
import NostyraGameLogic
#endif

/// Turns the motors of a connected controller, or of the phone while no controller has any.
/// Orders come from the emulation thread; starting an engine takes time, so they are carried
/// out on a queue of their own.
final class GameRumble {
    /// One engine and how much of the two motors it stands for.
    private struct Motor {
        let engine: CHHapticEngine
        let strength: (MotorStrength) -> UInt16
    }

    private let queue = DispatchQueue(label: "com.nostyra.rumble", qos: .userInteractive)
    // Only on the queue.
    private var motors: [Motor]?
    private var players: [CHHapticPatternPlayer] = []
    private var failedAt: DispatchTime?
    private var observers: [NSObjectProtocol] = []

    init() {
        for name in [Notification.Name.GCControllerDidConnect, .GCControllerDidDisconnect] {
            observers.append(NotificationCenter.default.addObserver(forName: name, object: nil, queue: nil) {
                [weak self] _ in
                self?.queue.async { self?.forgetMotors() }
            })
        }
    }

    deinit {
        observers.forEach(NotificationCenter.default.removeObserver)
        // Ends the engines of a rumble that was not stopped, too.
        motors?.forEach { $0.engine.stop() }
    }

    func perform(_ order: RumbleOrder?) {
        guard let order else { return }
        // Strong: the last order of a session is the one that stops.
        queue.async { [self] in
            stopPlayers()
            if case .turn(let strength) = order { turn(strength) }
        }
    }

    private func turn(_ strength: MotorStrength) {
        // After an error (iOS took the engine away), not again at every frame.
        if let failedAt, DispatchTime.now() < failedAt + 1 { return }
        failedAt = nil
        do {
            let chosen = try motors ?? Self.choose()
            motors = chosen
            for motor in chosen where motor.strength(strength) > 0 {
                // Does nothing while it runs. An idle engine stops by itself (`makeMotor`), and
                // iOS stops all of them in the background.
                try motor.engine.start()
                let player = try motor.engine.makePlayer(with: Self.pattern(motor.strength(strength)))
                try player.start(atTime: CHHapticTimeImmediate)
                players.append(player)
            }
        } catch {
            NSLog("Nostyra: no rumble: %@", error.localizedDescription)
            forgetMotors()
            failedAt = .now()
        }
    }

    private func stopPlayers() {
        for player in players { try? player.stop(atTime: CHHapticTimeImmediate) }
        players.removeAll()
    }

    /// The next order chooses again.
    private func forgetMotors() {
        stopPlayers()
        motors?.forEach { $0.engine.stop() }
        motors = nil
    }

    private static func pattern(_ strength: UInt16) throws -> CHHapticPattern {
        let intensity = CHHapticEventParameter(parameterID: .hapticIntensity, value: Float(strength) / 65535)
        let sharpness = CHHapticEventParameter(parameterID: .hapticSharpness, value: 0.3)
        let event = CHHapticEvent(
            eventType: .hapticContinuous,
            parameters: [intensity, sharpness],
            relativeTime: 0,
            duration: RumbleSchedule.effectSeconds)
        return try CHHapticPattern(events: [event], parameters: [])
    }

    private static func choose() throws -> [Motor] {
        for controller in GCController.controllers() where controller.extendedGamepad != nil {
            guard let haptics = controller.haptics else { continue }
            // The strong motor of a DualShock is in the left handle.
            if haptics.supportedLocalities.isSuperset(of: [.leftHandle, .rightHandle]),
               let left = haptics.createEngine(withLocality: .leftHandle),
               let right = haptics.createEngine(withLocality: .rightHandle) {
                return [makeMotor(left) { $0.strong }, makeMotor(right) { $0.weak }]
            }
            if let engine = haptics.createEngine(withLocality: .default) {
                return [makeMotor(engine) { $0.combined }]
            }
        }
        guard CHHapticEngine.capabilitiesForHardware().supportsHaptics else { return [] }
        let engine = try CHHapticEngine()
        // The sound of the game has its own audio session.
        engine.playsHapticsOnly = true
        return [makeMotor(engine) { $0.combined }]
    }

    /// Long parts of a game are without rumble: the engine must not use power all the time.
    private static func makeMotor(
        _ engine: CHHapticEngine, strength: @escaping (MotorStrength) -> UInt16
    ) -> Motor {
        engine.isAutoShutdownEnabled = true
        return Motor(engine: engine, strength: strength)
    }
}
#endif
