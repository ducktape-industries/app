package industries.ducktape.mobile

import android.content.Context

/**
 * The launcher's own words, in the language the app speaks: Rust tells it ([chosen], `crates/phone/src/os.rs`) and it
 * is kept, for a ring or a notice that comes with no app running; the phone's own language until then.
 */
object Spoken {
    private const val KEPT = "spoken"
    private const val KOREAN = "korean"

    fun chosen(context: Context, korean: Boolean) =
        context.getSharedPreferences(KEPT, Context.MODE_PRIVATE).edit().putBoolean(KOREAN, korean).apply()

    fun says(context: Context, english: String, korean: String): String {
        val phones = context.resources.configuration.locales[0].language == "ko"
        val chosen = context.getSharedPreferences(KEPT, Context.MODE_PRIVATE).getBoolean(KOREAN, phones)
        return if (chosen) korean else english
    }
}
