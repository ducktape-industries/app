package industries.ducktape.mobile

import android.content.Context
import android.media.AudioAttributes
import android.os.Build
import android.os.VibrationAttributes
import android.os.VibrationEffect
import android.os.VibrationEffect.Composition.PRIMITIVE_CLICK
import android.os.VibrationEffect.Composition.PRIMITIVE_LOW_TICK
import android.os.VibrationEffect.Composition.PRIMITIVE_TICK
import android.os.Vibrator
import android.provider.Settings

/** One tap of a haptic: the motor's own [primitive], or [millis] of plain vibration, [pause] after the one before. */
private class Tap(val primitive: Int, val strength: Float, val millis: Long, val pause: Int = 0)

/**
 * What a hand feels on this phone: each haptic the host names (`view_wire::methods::Haptic`), played as touch feedback,
 * so the person's own setting for it has the last word. Any thread.
 */
object Haptics {
    private val taps = mapOf(
        "Tap" to listOf(Tap(PRIMITIVE_CLICK, 0.5f, 20)),
        "Touch" to listOf(Tap(PRIMITIVE_TICK, 0.5f, 10)),
        "Tick" to listOf(Tap(PRIMITIVE_TICK, 0.7f, 10)),
        "Catch" to listOf(Tap(PRIMITIVE_CLICK, 1f, 30)),
        "Done" to listOf(Tap(PRIMITIVE_CLICK, 0.4f, 20), Tap(PRIMITIVE_CLICK, 1f, 30, pause = 100)),
        "Failed" to List(3) { at -> Tap(PRIMITIVE_CLICK, 0.8f, 20, pause = if (at == 0) 0 else 80) },
        "Murmur" to listOf(Tap(PRIMITIVE_LOW_TICK, 0.2f, 5)),
    )

    fun arePlayed(app: Context): Boolean = vibrator(app).hasVibrator()

    fun play(app: Context, haptic: String) {
        val taps = taps[haptic] ?: return
        val vibrator = vibrator(app)
        val effect = if (composes(vibrator, taps)) composed(taps) else timed(taps)
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            vibrator.vibrate(effect, VibrationAttributes.createForUsage(VibrationAttributes.USAGE_TOUCH))
            return
        }
        // before Android 13 the system leaves the touch-feedback setting to the app
        @Suppress("DEPRECATION")
        val isTouchFelt = Settings.System.getInt(app.contentResolver, Settings.System.HAPTIC_FEEDBACK_ENABLED, 1) != 0
        if (!isTouchFelt) return
        val asTouch = AudioAttributes.Builder().setUsage(AudioAttributes.USAGE_ASSISTANCE_SONIFICATION).build()
        @Suppress("DEPRECATION")
        vibrator.vibrate(effect, asTouch)
    }

    @Suppress("DEPRECATION")
    private fun vibrator(app: Context) = app.getSystemService(Context.VIBRATOR_SERVICE) as Vibrator

    private fun composes(vibrator: Vibrator, taps: List<Tap>): Boolean {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.R) return false
        return vibrator.areAllPrimitivesSupported(*taps.map { it.primitive }.toIntArray())
    }

    private fun composed(taps: List<Tap>): VibrationEffect {
        val composition = VibrationEffect.startComposition()
        taps.forEach { composition.addPrimitive(it.primitive, it.strength, it.pause) }
        return composition.compose()
    }

    private fun timed(taps: List<Tap>): VibrationEffect {
        val timings = taps.flatMap { listOf(it.pause.toLong(), it.millis) }.toLongArray()
        val strengths = taps.flatMap { listOf(0, (it.strength * 255).toInt()) }.toIntArray()
        return VibrationEffect.createWaveform(timings, strengths, -1)
    }
}
