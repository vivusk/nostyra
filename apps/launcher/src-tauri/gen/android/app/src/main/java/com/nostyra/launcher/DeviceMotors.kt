package com.nostyra.launcher

import android.content.Context
import android.media.AudioAttributes
import android.os.Build
import android.os.CombinedVibration
import android.os.VibrationEffect
import android.os.Vibrator
import android.os.VibratorManager
import android.util.Log
import android.view.InputDevice
import androidx.annotation.RequiresApi

/** The motors of a connected controller, or of the phone while no controller has any. */
internal class DeviceMotors(private val context: Context) : Motors {
    @Volatile private var devicesChanged = false
    private var chosen: Motors? = null

    /** A controller came or went. From any thread; the next order goes to the right device. */
    fun devicesChanged() { devicesChanged = true }

    override fun turn(strength: MotorStrength) = safely {
        if (devicesChanged) {
            devicesChanged = false
            chosen?.stop()
            chosen = null
        }
        (chosen ?: choose().also { chosen = it }).turn(strength)
    }

    override fun stop() = safely { chosen?.stop() }

    private fun choose(): Motors = InputDevice.getDeviceIds().asSequence()
        .mapNotNull(InputDevice::getDevice)
        .filter { it.supportsSource(InputDevice.SOURCE_GAMEPAD) }
        .firstNotNullOfOrNull(::controllerMotors)
        ?: OneMotor(context.getSystemService(Vibrator::class.java))

    private fun controllerMotors(device: InputDevice): Motors? {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
            val manager = device.vibratorManager
            if (manager.vibratorIds.size >= 2) return TwoMotors(manager)
        }
        @Suppress("DEPRECATION") // The only way before Android 12, and enough for one motor.
        return device.vibrator.takeIf { it.hasVibrator() }?.let(::OneMotor)
    }

    /** A game goes on without rumble when the controller disappears during a call. */
    private fun safely(order: () -> Unit) {
        try { order() } catch (error: RuntimeException) { Log.w("NostyraRumble", "No rumble", error) }
    }
}

private fun effect(strength: Int): VibrationEffect =
    VibrationEffect.createOneShot(GameRumble.EFFECT_MS, amplitude(strength))

/** Android wants 1 to 255. */
internal fun amplitude(strength: Int): Int = (strength / 257).coerceIn(1, 255)

private class OneMotor(private val vibrator: Vibrator?) : Motors {
    // As a game, not as a touch: the setting for touch feedback does not turn it off.
    private val game = AudioAttributes.Builder().setUsage(AudioAttributes.USAGE_GAME).build()

    @Suppress("DEPRECATION") // VibrationAttributes needs Android 13.
    override fun turn(strength: MotorStrength) {
        val combined = strength.combined
        if (combined == 0) stop() else vibrator?.vibrate(effect(combined), game)
    }
    override fun stop() { vibrator?.cancel() }
}

/** Android numbers the strong motor of a controller first. */
@RequiresApi(Build.VERSION_CODES.S)
private class TwoMotors(private val manager: VibratorManager) : Motors {
    override fun turn(strength: MotorStrength) {
        val both = CombinedVibration.startParallel()
        listOf(strength.strong, strength.weak).zip(manager.vibratorIds.toList())
            .filter { (motor, _) -> motor > 0 }
            .forEach { (motor, id) -> both.addVibrator(id, effect(motor)) }
        manager.vibrate(both.combine())
    }
    override fun stop() = manager.cancel()
}
