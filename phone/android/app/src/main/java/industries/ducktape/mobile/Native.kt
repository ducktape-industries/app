package industries.ducktape.mobile

import android.app.Activity
import android.view.Surface

/**
 * The Rust side (`crates/phone/src/os/android/jni.rs`): every call only hands on, to gm's host path or to the
 * host's inbound signals; `surfaceGone` alone waits, until gm's render thread lets the surface go.
 */
object Native {
    init {
        System.loadLibrary("ducktape_phone")
    }

    /** gm learns [activity], under [host]; the host starts at the first surface, over [files] and [cache]. */
    @JvmStatic external fun create(activity: Activity, host: Long, files: String, cache: String)

    @JvmStatic external fun surface(host: Long, surface: Surface, scale: Float)

    @JvmStatic external fun surfaceGone(host: Long)

    @JvmStatic external fun resumed(host: Long)

    @JvmStatic external fun paused(host: Long)

    @JvmStatic external fun destroyed(host: Long)

    @JvmStatic external fun configuration(uiMode: Int)

    /** What the person asks of every app: to keep still, to set text and lines further apart from the ground. */
    @JvmStatic external fun wishes(still: Boolean, contrast: Boolean)

    /** `Configuration.fontScale`. */
    @JvmStatic external fun textScale(factor: Float)

    /** A whole `MotionEvent`: `[id, x, y]` per pointer in index order; false when it is not gpui's. */
    @JvmStatic external fun touch(action: Int, index: Int, pointers: FloatArray): Boolean

    @JvmStatic external fun key(code: Int, action: Int, meta: Int)

    /** The system bars and cutout, and the keyboard over the bottom edge, in pixels. */
    @JvmStatic external fun insets(top: Int, right: Int, bottom: Int, left: Int, ime: Int)

    @JvmStatic external fun back()

    /**
     * One update from the [MainActivity] `InputConnection` for gm's text input: [kind] 0 composing, 1 commit,
     * 2 delete around, 3 delete around in code points, 4 done, 5 dismissed by BACK.
     */
    @JvmStatic external fun ime(session: Long, kind: Int, text: String, start: Int, end: Int)

    /** The OS asked the app to give memory back (`onTrimMemory`). */
    @JvmStatic external fun memoryWarning()

    /** A microphone or a speaker came or went ([Devices]). */
    @JvmStatic external fun devicesChanged()

    /** One of the app's recordings began, ended or was silenced ([Devices]). */
    @JvmStatic external fun recordingsChanged()

    /** The display changed, its rotation included ([Devices]). */
    @JvmStatic external fun displayTurned()

    /** The person or the system ended a huddle's screen share ([Screen]). */
    @JvmStatic external fun screenStopped()

    /** A `duck://` or `ducktape://` link an intent carried. */
    @JvmStatic external fun link(url: String)

    /**
     * A program's notice shown ([Ring]): its payload as JSON, when it was shown (Unix seconds); [front] when it came
     * while the app was in front, [opened] when the person opened it. Whether the shade shows one that came in front
     * (unless this phone banners it itself: the app in front on the push's chain, whose notifiers it runs).
     */
    @JvmStatic external fun notice(payload: String, at: Long, front: Boolean, opened: Boolean): Boolean

    /**
     * What a push's sealed [wake] says, as JSON (`crates/wake`'s `Woken`): a notice's words are read from its own
     * network first, so this waits. In the language the app speaks here, and until it spoke, in the first of the
     * reader's [languages] (tags, comma apart) it knows.
     */
    @JvmStatic external fun wake(wake: String, languages: String): String

    /** What a push's sealed [wake] says by itself, no network asked, as [wake] answers it. */
    @JvmStatic external fun opened(wake: String, languages: String): String

    /** Waits until the ring [id] is over by its own network; false once it is settled here, or cannot be followed. */
    @JvmStatic external fun ringOver(id: String): Boolean

    /** The ring [id] rings here no more: nothing waits for its end. */
    @JvmStatic external fun ringSettled(id: String)

    /** The ring [id] was answered: what answers it opens, once its network gave it. */
    @JvmStatic external fun ringAnswered(id: String)

    /** Whether the person lets this app's notices show: 1 yes, 0 nobody asked yet, 2 no. */
    @JvmStatic external fun alerts(allowed: Int)

    /** This device's push token of [kind] (`fcm`), for the device registry; empty when withdrawn. */
    @JvmStatic external fun pushToken(kind: String, token: String)

    /**
     * Whether the tabs' swipe begins: its finger came down at ([x], [y]) in dp, went ([dx], [dy]) dp to the touch
     * slop, and came down [held] seconds ago; read against what the last draw showed.
     */
    @JvmStatic external fun swipeBegins(x: Float, y: Float, dx: Float, dy: Float, held: Float): Boolean

    /** The tabs' swipe under way: [x] dp to the right of where it began (negative to the left), [speed] dp/s. */
    @JvmStatic external fun swipeDrag(x: Float, speed: Float)

    /** That swipe let go (Rust judges the tab it lands on), or ended without going on. */
    @JvmStatic external fun swipeLetGo()

    @JvmStatic external fun swipeCancel()

    /** Whether something under two fingers, their middle at ([x], [y]) in dp, hears a pinch. */
    @JvmStatic external fun pinchBegins(x: Float, y: Float): Boolean

    /** That pinch: [delta] how much further apart they are than at the last word; [phase] 0 started, 1 moved, 2 let go. */
    @JvmStatic external fun pinch(x: Float, y: Float, delta: Float, phase: Int)

    @JvmStatic external fun keepShows(ticket: Long): Boolean

    @JvmStatic external fun editPick(item: Int)

    /** Whether a web piece's page loads [address] (`crates/phone/src/os/android/pages.rs`). */
    @JvmStatic external fun pageLoads(address: String): Boolean

    /** Where [page] is: [flags] 1 loading, 2 back, 4 forward; [status] -1 not answered yet, 0 failed, else HTTP. */
    @JvmStatic external fun pageState(page: Long, url: String, title: String, flags: Int, status: Int)

    /** An address [page] leaves the app for. */
    @JvmStatic external fun pageLeave(page: Long, address: String)
}
