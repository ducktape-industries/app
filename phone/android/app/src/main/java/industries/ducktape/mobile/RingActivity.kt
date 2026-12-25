package industries.ducktape.mobile

import android.app.Activity
import android.app.KeyguardManager
import android.content.Intent
import android.graphics.Color
import android.os.Build
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.view.Gravity
import android.widget.Button
import android.widget.LinearLayout
import android.widget.TextView
import java.lang.ref.WeakReference

/**
 * A ringing call over the lock screen: the call notification's full-screen intent on a locked or sleeping phone
 * ([Ring.ring]). It shows the call alone (who, Decline, Answer), never the app, which stays behind the lock: Answer
 * asks the person to unlock, then hands the answer to [MainActivity] (SPEC D11). It goes with the ring: Decline, Answer,
 * or [Ring.over].
 */
class RingActivity : Activity() {
    private var ring: String? = null

    override fun onCreate(state: Bundle?) {
        super.onCreate(state)
        // ponytail: Android 8.0 (26) has neither; the ring stays a notification on its lock screen there
        if (Build.VERSION.SDK_INT >= 27) {
            setShowWhenLocked(true)
            setTurnScreenOn(true)
        }
        show(intent)
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        setIntent(intent)
        show(intent)
    }

    private fun show(intent: Intent) {
        val ring = intent.getStringExtra(Ring.RING) ?: return finish()
        this.ring = ring
        current = WeakReference(this)
        setTitle(intent.getStringExtra(TITLE))
        val title = TextView(this).apply {
            text = intent.getStringExtra(TITLE)
            textSize = 28f
            setTextColor(Color.WHITE)
            gravity = Gravity.CENTER
        }
        val network = TextView(this).apply {
            text = intent.getStringExtra(NETWORK)
            textSize = 16f
            setTextColor(Color.LTGRAY)
            gravity = Gravity.CENTER
        }
        val decline = Button(this).apply {
            text = Spoken.says(this@RingActivity, "Decline", "거절")
            setOnClickListener {
                Ring.over(this@RingActivity, ring)
                finish()
            }
        }
        val answer = Button(this).apply {
            text = Spoken.says(this@RingActivity, "Answer", "받기")
            setOnClickListener { answer(ring) }
        }
        setContentView(LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            gravity = Gravity.CENTER
            setBackgroundColor(Color.BLACK)
            addView(title)
            addView(network)
            addView(LinearLayout(this@RingActivity).apply {
                gravity = Gravity.CENTER
                addView(decline)
                addView(answer)
            })
        })
    }

    /** The lock first (the app behind it holds the person's keys), then the notification's own Answer. */
    private fun answer(ring: String) {
        val open = {
            startActivity(Ring.answering(this, ring))
            finish()
        }
        val keyguard = getSystemService(KeyguardManager::class.java)
        if (!keyguard.isKeyguardLocked) return open()
        keyguard.requestDismissKeyguard(this, object : KeyguardManager.KeyguardDismissCallback() {
            override fun onDismissSucceeded() = open()
        })
    }

    override fun onDestroy() {
        if (current?.get() === this) current = null
        super.onDestroy()
    }

    companion object {
        const val TITLE = "industries.ducktape.mobile.RING_TITLE"
        const val NETWORK = "industries.ducktape.mobile.RING_NETWORK"
        private var current: WeakReference<RingActivity>? = null

        /** The ring [id] is over: its screen goes, if it shows. From any thread. */
        fun over(id: String) {
            Handler(Looper.getMainLooper()).post { current?.get()?.takeIf { it.ring == id }?.finish() }
        }
    }
}
