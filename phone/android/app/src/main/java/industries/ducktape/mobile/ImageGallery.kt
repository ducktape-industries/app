package industries.ducktape.mobile

import android.app.Activity
import android.app.Dialog
import android.content.ActivityNotFoundException
import android.content.Intent
import android.webkit.MimeTypeMap
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.ImageDecoder
import android.graphics.Matrix
import android.media.ExifInterface
import android.os.Build
import android.view.Gravity
import android.view.View
import android.view.ViewGroup.LayoutParams.MATCH_PARENT
import android.view.ViewGroup.LayoutParams.WRAP_CONTENT
import android.widget.Button
import android.widget.FrameLayout
import android.widget.LinearLayout
import android.widget.ProgressBar
import android.widget.TextView
import java.io.File
import java.io.IOException
import java.util.concurrent.Executors
import java.util.concurrent.Future

internal class ImageGallery(
    private val activity: Activity,
    private val files: List<File>,
    start: Int,
    closed: () -> Unit
) : Dialog(activity, android.R.style.Theme_Material_NoActionBar_Fullscreen) {
    private var selected = start
    private val worker = Executors.newSingleThreadExecutor()
    private var decoding: Future<*>? = null
    private val image = ZoomImage(activity) { step(it) }
    private val title = TextView(activity)
    private val status = TextView(activity)
    private val progress = ProgressBar(activity)
    private val previous = Button(activity).apply { text = "‹"; contentDescription = Spoken.says(activity, "Previous image", "이전 이미지") }
    private val next = Button(activity).apply { text = "›"; contentDescription = Spoken.says(activity, "Next image", "다음 이미지") }
    private val open = Button(activity).apply {
        text = Spoken.says(activity, "Open with", "다른 앱으로 열기")
        setOnClickListener { openSelected() }
    }
    init {
        val close = Button(activity).apply { text = Spoken.says(activity, "Close", "닫기"); setOnClickListener { dismiss() } }
        setTitle(Spoken.says(activity, "Images", "이미지"))
        previous.setOnClickListener { step(-1) }
        next.setOnClickListener { step(1) }
        title.maxLines = 1
        title.ellipsize = android.text.TextUtils.TruncateAt.END
        title.accessibilityLiveRegion = View.ACCESSIBILITY_LIVE_REGION_POLITE
        status.accessibilityLiveRegion = View.ACCESSIBILITY_LIVE_REGION_POLITE
        progress.contentDescription = Spoken.says(activity, "Loading", "불러오는 중")
        val pages = LinearLayout(activity).apply {
            gravity = Gravity.CENTER_VERTICAL
            addView(previous)
            addView(title, LinearLayout.LayoutParams(0, WRAP_CONTENT, 1f))
            addView(next)
        }
        val lettersGrown = activity.resources.configuration.fontScale > 1f
        val controls = LinearLayout(activity).apply {
            gravity = Gravity.CENTER_VERTICAL
            orientation = if (lettersGrown) LinearLayout.VERTICAL else LinearLayout.HORIZONTAL
            addView(pages, if (lettersGrown) LinearLayout.LayoutParams(MATCH_PARENT, WRAP_CONTENT) else LinearLayout.LayoutParams(0, WRAP_CONTENT, 1f))
            addView(LinearLayout(activity).apply {
                addView(open)
                addView(close)
            })
        }
        val canvas = FrameLayout(activity).apply {
            addView(image, FrameLayout.LayoutParams(MATCH_PARENT, MATCH_PARENT))
            addView(status, FrameLayout.LayoutParams(WRAP_CONTENT, WRAP_CONTENT, Gravity.CENTER))
            addView(progress, FrameLayout.LayoutParams(WRAP_CONTENT, WRAP_CONTENT, Gravity.CENTER))
        }
        val root = LinearLayout(activity).apply {
            orientation = LinearLayout.VERTICAL
            fitsSystemWindows = true
            addView(controls, LinearLayout.LayoutParams(MATCH_PARENT, WRAP_CONTENT))
            addView(canvas, LinearLayout.LayoutParams(MATCH_PARENT, 0, 1f))
        }
        setContentView(root)
        setOnShowListener {
            window?.setLayout(MATCH_PARENT, MATCH_PARENT)
            showSelected()
        }
        setOnDismissListener {
            decoding?.cancel(true)
            worker.shutdownNow()
            image.show(null)
            closed()
        }
    }
    private fun step(delta: Int) {
        val to = selected + delta
        if (to !in files.indices) return
        selected = to
        showSelected()
    }
    private fun showSelected() {
        decoding?.cancel(true)
        val index = selected
        val file = files[index]
        title.text = "${index + 1} / ${files.size} · ${file.name}"
        image.contentDescription = file.name
        previous.isEnabled = index > 0
        next.isEnabled = index < files.lastIndex
        image.show(null)
        status.visibility = View.GONE
        progress.visibility = View.VISIBLE
        decoding = worker.submit {
            val bitmap = try { decode(file) } catch (_: IOException) { null } catch (_: OutOfMemoryError) { null }
            activity.runOnUiThread {
                val current = isShowing && selected == index
                if (!current) return@runOnUiThread
                progress.visibility = View.GONE
                image.show(bitmap)
                if (bitmap == null) say(Spoken.says(activity, "Unable to display ${file.name}", "${file.name}을(를) 표시할 수 없습니다"))
            }
        }
    }
    private fun openSelected() {
        val file = files[selected]
        val type = MimeTypeMap.getSingleton().getMimeTypeFromExtension(file.extension.lowercase()) ?: "image/*"
        val view = Intent(Intent.ACTION_VIEW)
            .setDataAndType(Kept.uri(file), type)
            .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
        try { activity.startActivity(Intent.createChooser(view, Spoken.says(activity, "Open image", "이미지 열기"))) } catch (_: ActivityNotFoundException) {
            say(Spoken.says(activity, "No app can open ${file.name}", "${file.name}을(를) 열 수 있는 앱이 없습니다"))
        }
    }
    /** Shown first, then worded: TalkBack says the words of what is on screen already. */
    private fun say(words: String) {
        status.text = ""
        status.visibility = View.VISIBLE
        status.text = words
    }
    private fun decode(file: File): Bitmap? {
        if (Build.VERSION.SDK_INT >= 28) return ImageDecoder.decodeBitmap(ImageDecoder.createSource(file))
        val bitmap = BitmapFactory.decodeFile(file.path) ?: return null
        val orientation = try {
            ExifInterface(file.path).getAttributeInt(ExifInterface.TAG_ORIENTATION, ExifInterface.ORIENTATION_NORMAL)
        } catch (_: IOException) { ExifInterface.ORIENTATION_NORMAL }
        val transform = Matrix()
        when (orientation) {
            ExifInterface.ORIENTATION_FLIP_HORIZONTAL -> transform.setScale(-1f, 1f)
            ExifInterface.ORIENTATION_FLIP_VERTICAL -> transform.setScale(1f, -1f)
            ExifInterface.ORIENTATION_ROTATE_90 -> transform.setRotate(90f)
            ExifInterface.ORIENTATION_ROTATE_180 -> transform.setRotate(180f)
            ExifInterface.ORIENTATION_ROTATE_270 -> transform.setRotate(270f)
            ExifInterface.ORIENTATION_TRANSPOSE -> { transform.setRotate(90f); transform.postScale(-1f, 1f) }
            ExifInterface.ORIENTATION_TRANSVERSE -> { transform.setRotate(270f); transform.postScale(-1f, 1f) }
        }
        if (transform.isIdentity) return bitmap
        return Bitmap.createBitmap(bitmap, 0, 0, bitmap.width, bitmap.height, transform, true)
    }

}
