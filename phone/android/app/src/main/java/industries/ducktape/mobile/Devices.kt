package industries.ducktape.mobile

import android.content.Context
import android.hardware.display.DisplayManager
import android.media.AudioDeviceCallback
import android.media.AudioDeviceInfo
import android.media.AudioManager
import android.media.AudioRecordingConfiguration
import android.os.Handler
import android.os.HandlerThread

/**
 * What Android says of a call's devices, handed to Rust ([Native]) for the life of the process, on a thread of its
 * own: a microphone or a speaker that came or went, this app's recordings (one it silenced) and the display's turn.
 */
object Devices {
    private var listening = false

    /** Listens once, whatever number of times the Activity is made. */
    fun listen(app: Context) {
        if (listening) return
        listening = true
        val handler = Handler(HandlerThread("devices").apply { start() }.looper)
        val audio = app.getSystemService(AudioManager::class.java)
        audio.registerAudioDeviceCallback(object : AudioDeviceCallback() {
            override fun onAudioDevicesAdded(added: Array<out AudioDeviceInfo>) = Native.devicesChanged()

            override fun onAudioDevicesRemoved(removed: Array<out AudioDeviceInfo>) = Native.devicesChanged()
        }, handler)
        audio.registerAudioRecordingCallback(object : AudioManager.AudioRecordingCallback() {
            override fun onRecordingConfigChanged(configs: List<AudioRecordingConfiguration>) =
                Native.recordingsChanged()
        }, handler)
        app.getSystemService(DisplayManager::class.java).registerDisplayListener(object : DisplayManager.DisplayListener {
            override fun onDisplayAdded(display: Int) {}

            override fun onDisplayRemoved(display: Int) {}

            override fun onDisplayChanged(display: Int) = Native.displayTurned()
        }, handler)
    }
}
