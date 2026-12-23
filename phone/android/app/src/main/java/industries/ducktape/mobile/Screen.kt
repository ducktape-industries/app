package industries.ducktape.mobile

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.hardware.display.DisplayManager
import android.hardware.display.VirtualDisplay
import android.media.projection.MediaProjection
import android.media.projection.MediaProjectionManager
import android.os.Build
import android.os.Handler
import android.os.IBinder
import android.os.Looper
import android.view.Surface
import java.util.concurrent.ArrayBlockingQueue

/**
 * A huddle's shared screen (`crates/av/src/projection.rs`): the person's consent becomes a MediaProjection that
 * [Holder], the foreground service Android requires for one, holds, and its virtual display mirrors the screen onto
 * the Surface Rust hands in. The person or the system ending it tells Rust ([Native.screenStopped]).
 */
object Screen {
    const val RESULT = "result"
    const val CONSENT = "consent"
    private const val CHANNEL = "screen"
    private const val SHOWN = 7201

    @Volatile
    var started: ArrayBlockingQueue<Boolean>? = null

    private var projection: MediaProjection? = null
    private var ending: MediaProjection.Callback? = null
    private var display: VirtualDisplay? = null

    fun project(surface: Surface, width: Int, height: Int, dpi: Int): Boolean = synchronized(this) {
        val held = projection ?: return false
        display?.release()
        display = runCatching {
            held.createVirtualDisplay(
                "ducktape-screen", width, height, dpi,
                DisplayManager.VIRTUAL_DISPLAY_FLAG_AUTO_MIRROR, surface, null, null,
            )
        }.getOrNull()
        display != null
    }

    fun stop(context: Context) {
        synchronized(this) {
            display?.release()
            display = null
            projection?.let { held ->
                ending?.let(held::unregisterCallback)
                held.stop()
            }
            projection = null
            ending = null
        }
        context.stopService(Intent(context, Holder::class.java))
    }

    private fun hold(context: Context, held: MediaProjection) {
        val ends = object : MediaProjection.Callback() {
            override fun onStop() {
                Native.screenStopped()
                stop(context)
            }
        }
        held.registerCallback(ends, Handler(Looper.getMainLooper()))
        synchronized(this) {
            projection = held
            ending = ends
        }
    }

    class Holder : Service() {
        override fun onBind(intent: Intent?): IBinder? = null

        override fun onStartCommand(intent: Intent?, flags: Int, id: Int): Int {
            val manager = getSystemService(NotificationManager::class.java)
            manager.createNotificationChannel(
                NotificationChannel(
                    CHANNEL, Spoken.says(this, "Screen sharing", "화면 공유"), NotificationManager.IMPORTANCE_LOW,
                ),
            )
            val shown = Notification.Builder(this, CHANNEL)
                .setSmallIcon(android.R.drawable.ic_menu_slideshow)
                .setContentTitle(Spoken.says(this, "Sharing your screen", "화면을 공유하는 중"))
                .setOngoing(true)
                .build()
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
                startForeground(SHOWN, shown, ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PROJECTION)
            } else {
                startForeground(SHOWN, shown)
            }
            val consent = intent?.let {
                if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
                    it.getParcelableExtra(CONSENT, Intent::class.java)
                } else {
                    @Suppress("DEPRECATION") it.getParcelableExtra<Intent>(CONSENT)
                }
            }
            val result = intent?.getIntExtra(RESULT, 0) ?: 0
            val held = consent?.let {
                runCatching {
                    getSystemService(MediaProjectionManager::class.java).getMediaProjection(result, it)
                }.getOrNull()
            }
            if (held == null) stopSelf() else hold(applicationContext, held)
            started?.offer(held != null)
            return START_NOT_STICKY
        }
    }
}
