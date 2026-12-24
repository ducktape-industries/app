package industries.ducktape.mobile

import android.Manifest
import android.app.Activity
import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.ActivityNotFoundException
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.media.AudioAttributes
import android.media.RingtoneManager
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.provider.Settings
import android.util.Log
import com.google.firebase.FirebaseApp
import com.google.firebase.messaging.FirebaseMessaging
import com.google.firebase.messaging.FirebaseMessagingService
import com.google.firebase.messaging.RemoteMessage
import industries.ducktape.devicekey.DeviceKeyStore
import kotlin.concurrent.thread
import org.json.JSONArray
import org.json.JSONObject

/**
 * What a push says, shown. A push carries one sealed letter (`wake`), which Rust opens ([Native.opened], `crates/wake`'s
 * `Woken`: every field text, `kind` one of ring, over, notice, unread), and every push ends here as one of three things:
 * - a ring ([ring]): a call notification that rings until it is answered or declined here, or over. Whether it is over
 *   its own network says, followed while it rings ([Native.ringOver]); where that network cannot be followed, a push
 *   says it. Decline is this phone's alone (huddle SPEC D11): nothing is sent.
 * - an end ([over]): the ring or the notice it names leaves the shade.
 * - a notice ([notice]): an ordinary notification under its id, stacked with its group's. What the letter says by itself
 *   stands first, its network's name; its words take that place ([again]) once its network gave them ([Native.wake]),
 *   or once the app read them where it did not answer.
 * Firebase is the owner's project: without its `google-services.json` the build has no Firebase app, and nothing here
 * asks it for anything.
 * Every notice shown goes to Rust for the Notifications tab ([Native.notice], its payload as JSON and when it was
 * shown): those still in the shade each time the app comes to the front ([shown]), one opened from the shade (before
 * its link), and one that comes while the app is in front. One the person swiped away first is not in the shade: what
 * the program's notifier here posts when it runs again is what the tab gets of it.
 * While the app is in front a notice is still a notification in the shade, once: this phone runs the notifiers of the
 * chain in hand, and what they post Rust shows through [banner] (the same payload, under its tag); a push for that
 * chain then shows nothing, and one for another chain shows (Rust answers which).
 */
object Ring {
    /** The intent extra naming a ring (`Woken`'s id): an intent of this app's own that takes it down. */
    const val RING = "industries.ducktape.mobile.RING"
    /** The action of a ring's Answer: Rust opens what answers it. */
    const val ANSWER = "industries.ducktape.mobile.ANSWER"
    /** A notice's payload as JSON, in its notification's extras and in the intent opening it. */
    const val PAYLOAD = "industries.ducktape.mobile.NOTICE"
    /** When the notice was shown (Unix seconds), in the intent opening it. */
    const val AT = "industries.ducktape.mobile.NOTICE_AT"
    /**
     * The entry this app's own intents to [MainActivity] come in by (`AndroidManifest.xml`): an alias no other app can
     * start, so a [RING] or [PAYLOAD] it reads is one this app sent.
     */
    const val OWN = "industries.ducktape.mobile.Own"

    /** [MainActivity] is in front (resumed): a push is shown only when Rust says ([notice]). */
    @Volatile
    var inFront = false
    private const val CHANNEL = "calls"
    /**
     * Notices' channel, which plays the quack (`res/raw/quack`, which `phone/Makefile` copies from `assets/sounds`).
     * A channel's sound is fixed once it is made, so the quack came with a channel of its own.
     */
    private const val NOTICES = "quacks"
    /** Notices' channel before they quacked: deleted, and the person's settings for it with it. */
    private const val UNQUACKED = "notices"
    /** A group's summary, a notice and a ring are these ids, each under its own tag: the group's name, its `id`. */
    private const val SUMMARY = 0
    private const val ID = 1
    private const val RINGING = 2
    /** [MainActivity]'s request code for the notification permission, apart from a view's asks. */
    const val ASK_NOTIFY = 2

    /** [call] rung until it is over: said by its network, by a push, or by the person here. */
    fun ring(context: Context, call: JSONObject) {
        val id = call.getString("id")
        val (title, network) = call.getString("title") to call.getString("network")
        val manager = context.getSystemService(NotificationManager::class.java)
        manager.createNotificationChannel(
            NotificationChannel(CHANNEL, Spoken.says(context, "Calls", "전화"), NotificationManager.IMPORTANCE_HIGH).apply {
                setSound(
                    RingtoneManager.getDefaultUri(RingtoneManager.TYPE_RINGTONE),
                    AudioAttributes.Builder().setUsage(AudioAttributes.USAGE_NOTIFICATION_RINGTONE)
                        .setContentType(AudioAttributes.CONTENT_TYPE_SONIFICATION).build(),
                )
                enableVibration(true)
            },
        )
        val flags = PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT
        val answer = PendingIntent.getActivity(context, id.hashCode(), answering(context, id), flags)
        val decline = PendingIntent.getBroadcast(
            context, id.hashCode(), Intent(context, Decline::class.java).putExtra(RING, id), flags,
        )
        // a tap on the notification: the app, and the ring goes (the call is still the person's to answer there)
        val tapped = PendingIntent.getActivity(
            context, id.hashCode(), Intent().setClassName(context, OWN).putExtra(RING, id), flags,
        )
        // a locked or sleeping phone: the call's own screen over the lock, never the app
        val screen = PendingIntent.getActivity(
            context, id.hashCode(),
            Intent(context, RingActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK).putExtra(RING, id)
                .putExtra(RingActivity.TITLE, title).putExtra(RingActivity.NETWORK, network),
            flags,
        )
        val notification = Notification.Builder(context, CHANNEL)
            .setSmallIcon(android.R.drawable.sym_call_incoming)
            .setContentTitle(title)
            .setContentText(network)
            .setCategory(Notification.CATEGORY_CALL)
            .setOngoing(true)
            .setContentIntent(tapped)
            .setFullScreenIntent(screen, true)
            .addAction(Notification.Action.Builder(null, Spoken.says(context, "Decline", "거절"), decline).build())
            .addAction(Notification.Action.Builder(null, Spoken.says(context, "Answer", "받기"), answer).build())
            .build()
        // rings on until it is taken down, not once
        notification.flags = notification.flags or Notification.FLAG_INSISTENT
        manager.notify(id, RINGING, notification)
        // a thread of its own: Firebase's has to be free for the push that says it is over
        thread(name = "ring") { if (Native.ringOver(id)) over(context, id) }
    }

    /** What answers the ring [id]: this app, told so by an intent only it can send. */
    fun answering(context: Context, id: String): Intent =
        Intent(ANSWER).setClassName(context, OWN).putExtra(RING, id)

    /**
     * [notice] shown under its id in its group; the same one already there is replaced, without a sound. A push that
     * comes with the app in front is handed to Rust first and shown only when Rust says; this phone's [own] ([banner],
     * [again]) is shown as it is. Whether it was shown.
     */
    fun notice(context: Context, notice: JSONObject, own: Boolean = false): Boolean {
        val id = notice.getString("id")
        val until = notice.optString("until").toLongOrNull() ?: 0
        val now = System.currentTimeMillis()
        val left = until * 1000 - now
        if (until != 0L && left <= 0) return false
        val payload = notice.toString()
        if (inFront && !own && !Native.notice(payload, now / 1000, true, false)) return false
        val group = "${notice.optString("chain")}/${notice.optString("group").ifEmpty { notice.optString("tag") }}"
        val manager = context.getSystemService(NotificationManager::class.java)
        manager.deleteNotificationChannel(UNQUACKED)
        manager.createNotificationChannel(
            NotificationChannel(
                NOTICES, Spoken.says(context, "Notices", "알림"), NotificationManager.IMPORTANCE_DEFAULT,
            ).apply {
                setSound(
                    Uri.parse("android.resource://${context.packageName}/raw/quack"),
                    AudioAttributes.Builder().setUsage(AudioAttributes.USAGE_NOTIFICATION)
                        .setContentType(AudioAttributes.CONTENT_TYPE_SONIFICATION).build(),
                )
            },
        )
        val link = notice.optString("link")
        val (title, body) = notice.optString("title") to notice.optString("body")
        // its own request code: each notice in a group opens with its own payload
        val opened = PendingIntent.getActivity(
            context, id.hashCode(),
            (if (link.isEmpty()) Intent() else Intent(Intent.ACTION_VIEW, Uri.parse(link)))
                .setClassName(context, OWN).putExtra(PAYLOAD, payload).putExtra(AT, now / 1000),
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
        )
        val notification = Notification.Builder(context, NOTICES)
            .setWhen(now)
            .setShowWhen(true)
            .setExtras(Bundle().apply { putString(PAYLOAD, payload) })
            .setSmallIcon(android.R.drawable.ic_dialog_email)
            .setContentTitle(title)
            .setSubText(notice.optString("network").ifEmpty { null })
            .setContentText(body)
            .setStyle(Notification.BigTextStyle().bigText(body))
            .setGroup(group)
            .setGroupAlertBehavior(Notification.GROUP_ALERT_ALL)
            .setOnlyAlertOnce(true)
            .setContentIntent(opened)
            .setAutoCancel(true)
            .apply { if (until != 0L) setTimeoutAfter(left) }
            .build()
        manager.notify(id, ID, notification)
        // Android stacks a group only under a summary of it
        val summary = Notification.Builder(context, NOTICES)
            .setSmallIcon(android.R.drawable.ic_dialog_email)
            .setContentTitle(title)
            .setGroup(group)
            .setGroupSummary(true)
            .setGroupAlertBehavior(Notification.GROUP_ALERT_CHILDREN)
            .setAutoCancel(true)
            .build()
        manager.notify(group, SUMMARY, summary)
        return true
    }

    /**
     * This phone's own banner ([MainActivity.banner]): [payload] (JSON, a push's shape) shown as a pushed notice is, so
     * opening it, and taking it down ([withdraw]), is a pushed one's. Whether it was shown.
     */
    fun banner(context: Context, payload: String): Boolean = notice(context, JSONObject(payload), own = true)

    /**
     * The words of a notice shown without them ([woken], or Rust's `os::show` once the app read them): in its place, if
     * it still stands in the shade.
     */
    fun again(context: Context, payload: String) {
        val notice = JSONObject(payload)
        val id = notice.getString("id")
        val manager = context.getSystemService(NotificationManager::class.java)
        if (manager.activeNotifications.none { it.tag == id && it.id == ID }) return
        if (notice.getString("kind") == "over") return over(context, id)
        notice(context, notice, own = true)
        Native.notice(payload, System.currentTimeMillis() / 1000, false, false)
    }

    /** The notices still in the shade, each to Rust as it was shown ([Native.notice]), oldest first. */
    fun shown(context: Context) {
        val active = context.getSystemService(NotificationManager::class.java).activeNotifications
        for (posted in active.sortedBy { it.notification.`when` }) {
            val notification = posted.notification
            val payload = notification.extras.getString(PAYLOAD) ?: continue
            Native.notice(payload, notification.`when` / 1000, false, false)
        }
    }

    /**
     * [chain]'s notices under any of [tags] (a JSON array), or in a group any of them names, go: read or cleared here,
     * or their program saw them.
     */
    fun withdraw(context: Context, chain: String, tags: String) {
        val listed = JSONArray(tags)
        val gone = (0 until listed.length()).map(listed::getString).toSet()
        takeDown(context) {
            it.optString("chain") == chain && (it.optString("tag") in gone || it.optString("group") in gone)
        }
    }

    /**
     * The ring or the notice [id] is over: it leaves the shade, with a ring's screen. [tag] names this phone's own
     * banner of it, where that is what was shown.
     */
    fun over(context: Context, id: String, tag: String = "") {
        Native.ringSettled(id)
        context.getSystemService(NotificationManager::class.java).cancel(id, RINGING)
        RingActivity.over(id)
        val chain = id.substringBeforeLast('/')
        takeDown(context) {
            it.optString("id") == id ||
                (tag.isNotEmpty() && it.optString("chain") == chain && it.optString("tag") == tag)
        }
    }

    /** The notices whose payload [gone] picks leave the shade, and each group none of whose notices stay. */
    private fun takeDown(context: Context, gone: (JSONObject) -> Boolean) {
        val manager = context.getSystemService(NotificationManager::class.java)
        val (going, staying) = manager.activeNotifications
            .mapNotNull { shown -> shown.notification.extras.getString(PAYLOAD)?.let { shown to JSONObject(it) } }
            .partition { gone(it.second) }
        going.forEach { (shown, _) -> manager.cancel(shown.tag, shown.id) }
        val left = staying.map { it.first.notification.group }.toSet()
        (going.map { it.first.notification.group }.toSet() - left).forEach { manager.cancel(it, SUMMARY) }
    }

    /**
     * Whether the person lets notices show, to Rust ([Native.alerts]): 1 when they do, 0 while nobody asked them, 2
     * when they refused.
     */
    fun alerts(context: Context) {
        val shows = context.getSystemService(NotificationManager::class.java).areNotificationsEnabled()
        Native.alerts(if (shows) 1 else if (unasked(context)) 0 else 2)
    }

    private fun unasked(context: Context) = Build.VERSION.SDK_INT >= 33 &&
        context.checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED &&
        !context.getSharedPreferences("ring", Context.MODE_PRIVATE).getBoolean("asked", false)

    /** The person pressed for notices: asked, or, since Android asks once, on to the app's page in Settings. */
    fun allow(activity: Activity) {
        if (unasked(activity)) return askOnce(activity)
        try {
            activity.startActivity(
                Intent(Settings.ACTION_APP_NOTIFICATION_SETTINGS)
                    .putExtra(Settings.EXTRA_APP_PACKAGE, activity.packageName),
            )
        } catch (missing: ActivityNotFoundException) {
            Log.w("ducktape", "no notifications page in Settings", missing)
        }
    }

    /**
     * Firebase's token for this device to Rust, when the build has the owner's Firebase app.
     * firebase-messaging 26 deprecates `token` and `onNewToken` for `register()` and `onRegistered`, which take a
     * manifest opt-in (`firebase_messaging_installation_id_enabled`) and change when a token is handed over: a move
     * for when the device registry reads the tokens, not a rename.
     */
    @Suppress("DEPRECATION")
    fun token(context: Context) {
        if (FirebaseApp.getApps(context).isEmpty()) return
        FirebaseMessaging.getInstance().token.addOnSuccessListener { Native.pushToken("fcm", it) }
    }

    /**
     * The notification permission (Android 13 on), asked on the app's first open and never again by the app; once it
     * is granted, the full-screen ring ([askFullScreenOnce], from [MainActivity]'s answer when it was asked here).
     */
    fun askOnce(activity: Activity) {
        if (Build.VERSION.SDK_INT < 33 ||
            activity.checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) == PackageManager.PERMISSION_GRANTED
        ) {
            return askFullScreenOnce(activity)
        }
        val prefs = activity.getSharedPreferences("ring", Context.MODE_PRIVATE)
        if (prefs.getBoolean("asked", false)) return
        prefs.edit().putBoolean("asked", true).apply()
        activity.requestPermissions(arrayOf(Manifest.permission.POST_NOTIFICATIONS), ASK_NOTIFY)
    }

    /**
     * Android 14 on, the full-screen ring over a locked phone is the person's to allow (the Play Store grants it to
     * calling apps only); without it a call is a heads-up notification. Its Settings page opens once, when it is off.
     */
    fun askFullScreenOnce(activity: Activity) {
        if (Build.VERSION.SDK_INT < 34) return
        val prefs = activity.getSharedPreferences("ring", Context.MODE_PRIVATE)
        if (prefs.getBoolean("asked_full_screen", false)) return
        prefs.edit().putBoolean("asked_full_screen", true).apply()
        if (activity.getSystemService(NotificationManager::class.java).canUseFullScreenIntent()) return
        try {
            activity.startActivity(
                Intent(Settings.ACTION_MANAGE_APP_USE_FULL_SCREEN_INTENT, Uri.parse("package:${activity.packageName}")),
            )
        } catch (missing: ActivityNotFoundException) {
            Log.w("ducktape", "no full-screen ring page in Settings", missing)
        }
    }

    /**
     * A debug launch's `DUCKTAPE_RING_TEST` extra (`adb shell am start -n industries.ducktape.mobile/.MainActivity
     * -e DUCKTAPE_RING_TEST answer`): a sample call 2 s later through a push's own path once it is worded; `answer` or
     * `decline` then fire that action's own intent 3 s later, as the person's tap does, so the flow runs without FCM and
     * without a finger. No network rang it, so an answer is told to the person as one that did not open. Any other
     * value only rings.
     */
    fun test(context: Context, mode: String) {
        val id = "test/1"
        val call = JSONObject(mapOf("kind" to "ring", "id" to id, "chain" to "test", "title" to "Ring test", "network" to ""))
        val main = Handler(Looper.getMainLooper())
        main.postDelayed({
            ring(context, call)
            val title = when (mode) {
                "answer" -> Spoken.says(context, "Answer", "받기")
                "decline" -> Spoken.says(context, "Decline", "거절")
                else -> return@postDelayed
            }
            main.postDelayed({
                val rung = context.getSystemService(NotificationManager::class.java).activeNotifications
                    .firstOrNull { it.tag == id }?.notification
                val action = rung?.actions?.firstOrNull { it.title?.toString() == title }
                Log.i("ducktape", "ring test: $mode ${if (action != null) "tapped" else "found no ring"}")
                action?.actionIntent?.send()
            }, 3000)
        }, 2000)
    }

    /**
     * A push's sealed [wake], shown as what it says by itself in the reader's language, and a notice's words after it: a
     * network that does not answer leaves what stands.
     */
    fun woken(context: Context, wake: String) {
        // the key store first: loading its class hands Rust the class its secrets are read through
        check(DeviceKeyStore.started)
        val languages = context.resources.configuration.locales.toLanguageTags()
        val said = JSONObject(Native.opened(wake, languages))
        when (said.getString("kind")) {
            "ring" -> ring(context, said)
            "over" -> over(context, said.getString("id"), said.getString("tag"))
            else -> {
                val shown = notice(context, said)
                // a thread of its own: Firebase's has to be free for the next push, which may be a ring
                thread(name = "words") { worded(context, Native.wake(wake, languages), shown) }
            }
        }
    }

    /** [payload] is a notice with its words: in the place of the first, where that was [shown]; handed on where not. */
    private fun worded(context: Context, payload: String, shown: Boolean) {
        val said = JSONObject(payload)
        when {
            said.getString("kind") == "unread" -> return
            shown -> again(context, payload)
            said.getString("kind") == "notice" -> notice(context, said)
        }
    }

    /** A call's Decline: its ring down, on this phone alone. */
    class Decline : BroadcastReceiver() {
        override fun onReceive(context: Context, intent: Intent) {
            intent.getStringExtra(RING)?.let { over(context, it) }
        }
    }

    /** The owner's Firebase project's messages and tokens. */
    class Messages : FirebaseMessagingService() {
        override fun onMessageReceived(message: RemoteMessage) {
            message.data["wake"]?.let { woken(this, it) }
        }

        @Suppress("OVERRIDE_DEPRECATION")
        override fun onNewToken(token: String) = Native.pushToken("fcm", token)
    }
}
