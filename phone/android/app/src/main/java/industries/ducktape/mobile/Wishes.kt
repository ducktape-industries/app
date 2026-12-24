package industries.ducktape.mobile

import android.app.UiModeManager
import android.content.Context
import android.database.ContentObserver
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.provider.Settings

/**
 * What the person asks of every app in Android's accessibility settings, handed to Rust ([Native]) as the app starts
 * and each time they change it, for the life of the process: "Remove animations", and more contrast, for the text
 * alone or for the whole screen.
 */
object Wishes {
    /** `Settings.Secure`'s own key, which the SDK does not list. */
    private const val CONTRAST_TEXT = "high_text_contrast_enabled"

    private var listening = false

    /** Listens once, whatever number of times the Activity is made. */
    fun listen(app: Context) {
        if (listening) return
        listening = true
        val observer = object : ContentObserver(Handler(Looper.getMainLooper())) {
            override fun onChange(selfChange: Boolean) = tell(app)
        }
        listOf(
            Settings.Global.getUriFor(Settings.Global.ANIMATOR_DURATION_SCALE),
            Settings.Secure.getUriFor(CONTRAST_TEXT),
        ).forEach { app.contentResolver.registerContentObserver(it, false, observer) }
        if (Build.VERSION.SDK_INT >= 34) {
            app.getSystemService(UiModeManager::class.java).addContrastChangeListener(app.mainExecutor) { tell(app) }
        }
        tell(app)
    }

    private fun tell(app: Context) = Native.wishes(still(app), textContrast(app) || screenContrast(app))

    private fun still(app: Context) =
        Settings.Global.getFloat(app.contentResolver, Settings.Global.ANIMATOR_DURATION_SCALE, 1f) == 0f

    private fun textContrast(app: Context) = Settings.Secure.getInt(app.contentResolver, CONTRAST_TEXT, 0) == 1

    private fun screenContrast(app: Context) =
        Build.VERSION.SDK_INT >= 34 && app.getSystemService(UiModeManager::class.java).contrast > 0f
}
