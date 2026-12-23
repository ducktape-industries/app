package industries.ducktape.mobile

import android.app.Application
import industries.ducktape.devicekey.DeviceKeyStore
import java.io.File

/** The process, whoever started it: the person, or a push with no Activity after it ([Ring.Messages]). */
class App : Application() {
    override fun onCreate() {
        super.onCreate()
        DeviceKeyStore.sealedDir = File(noBackupFilesDir, "device-keys")
    }
}
