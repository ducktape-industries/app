package industries.ducktape.mobile

import android.content.Context
import android.graphics.Bitmap
import android.graphics.Matrix
import android.graphics.RectF
import android.os.Bundle
import android.view.GestureDetector
import android.view.KeyEvent
import android.view.MotionEvent
import android.view.ScaleGestureDetector
import android.view.ViewConfiguration
import android.view.accessibility.AccessibilityNodeInfo
import android.widget.ImageView
import kotlin.math.abs
import kotlin.math.max
import kotlin.math.min

internal class ZoomImage(context: Context, private val step: (Int) -> Unit) : ImageView(context) {
    private val transform = Matrix()
    private var picture: Bitmap? = null
    private var fitted = 1f
    private var zoom = 1f
    private var horizontal = 0f
    private var vertical = 0f
    private var pinched = false
    private val slop = ViewConfiguration.get(context).scaledTouchSlop
    private val scale = ScaleGestureDetector(context, object : ScaleGestureDetector.SimpleOnScaleGestureListener() {
        override fun onScale(detector: ScaleGestureDetector) = scaled(detector.scaleFactor, detector.focusX, detector.focusY)
    })
    private val gesture = GestureDetector(context, object : GestureDetector.SimpleOnGestureListener() {
        override fun onDown(event: MotionEvent) = true
        override fun onScroll(first: MotionEvent?, event: MotionEvent, dx: Float, dy: Float): Boolean {
            if (scale.isInProgress) return true
            if (!moved(-dx, -dy)) {
                horizontal -= dx
                vertical -= dy
            }
            return true
        }
        override fun onDoubleTap(event: MotionEvent): Boolean {
            fit()
            return true
        }
    })
    init {
        scaleType = ScaleType.MATRIX
        isFocusable = true
    }
    fun show(bitmap: Bitmap?) {
        picture = bitmap
        setImageBitmap(bitmap)
        fit()
    }
    override fun onSizeChanged(w: Int, h: Int, oldw: Int, oldh: Int) {
        super.onSizeChanged(w, h, oldw, oldh)
        fit()
    }
    private fun fit() {
        val bitmap = picture ?: return
        if (width == 0 || height == 0) return
        fitted = min(width.toFloat() / bitmap.width, height.toFloat() / bitmap.height)
        zoom = fitted
        transform.setScale(zoom, zoom)
        constrained()
    }
    private fun scaled(by: Float, x: Float, y: Float): Boolean {
        val next = max(fitted, zoom * by)
        if (picture == null || !next.isFinite()) return false
        transform.postScale(next / zoom, next / zoom, x, y)
        zoom = next
        constrained()
        return true
    }
    /** Another way than two fingers: a key's, or an action a screen reader or a switch lists. */
    private fun nearer(by: Float) = scaled(by, width / 2f, height / 2f)
    /** Whether the picture is larger than its room, and so goes by [dx] and [dy]. */
    private fun moved(dx: Float, dy: Float): Boolean {
        if (zoom <= fitted) return false
        transform.postTranslate(dx, dy)
        constrained()
        return true
    }
    override fun onKeyDown(code: Int, event: KeyEvent): Boolean {
        val stride = min(width, height) / 4f
        val heard = when (code) {
            KeyEvent.KEYCODE_PLUS, KeyEvent.KEYCODE_EQUALS, KeyEvent.KEYCODE_NUMPAD_ADD -> nearer(NEARER)
            KeyEvent.KEYCODE_MINUS, KeyEvent.KEYCODE_NUMPAD_SUBTRACT -> nearer(1 / NEARER)
            KeyEvent.KEYCODE_DPAD_LEFT -> moved(stride, 0f)
            KeyEvent.KEYCODE_DPAD_RIGHT -> moved(-stride, 0f)
            KeyEvent.KEYCODE_DPAD_UP -> moved(0f, stride)
            KeyEvent.KEYCODE_DPAD_DOWN -> moved(0f, -stride)
            else -> false
        }
        return heard || super.onKeyDown(code, event)
    }
    override fun onInitializeAccessibilityNodeInfo(info: AccessibilityNodeInfo) {
        super.onInitializeAccessibilityNodeInfo(info)
        if (picture == null) return
        val action = { id: Int, says: String -> info.addAction(AccessibilityNodeInfo.AccessibilityAction(id, says)) }
        action(R.id.zoom_in, Spoken.says(context, "Zoom in", "확대"))
        if (zoom > fitted) action(R.id.zoom_out, Spoken.says(context, "Zoom out", "축소"))
    }
    override fun performAccessibilityAction(action: Int, arguments: Bundle?) = when (action) {
        R.id.zoom_in -> nearer(NEARER)
        R.id.zoom_out -> nearer(1 / NEARER)
        else -> super.performAccessibilityAction(action, arguments)
    }
    private fun constrained() {
        val bitmap = picture ?: return
        val bounds = RectF(0f, 0f, bitmap.width.toFloat(), bitmap.height.toFloat())
        transform.mapRect(bounds)
        val dx = when {
            bounds.width() <= width -> (width - bounds.width()) / 2 - bounds.left
            bounds.left > 0 -> -bounds.left
            bounds.right < width -> width - bounds.right
            else -> 0f
        }
        val dy = when {
            bounds.height() <= height -> (height - bounds.height()) / 2 - bounds.top
            bounds.top > 0 -> -bounds.top
            bounds.bottom < height -> height - bounds.bottom
            else -> 0f
        }
        transform.postTranslate(dx, dy)
        imageMatrix = transform
    }
    override fun onTouchEvent(event: MotionEvent): Boolean {
        if (event.actionMasked == MotionEvent.ACTION_DOWN) {
            horizontal = 0f
            vertical = 0f
            pinched = false
        }
        if (event.pointerCount > 1) pinched = true
        scale.onTouchEvent(event)
        gesture.onTouchEvent(event)
        if (event.actionMasked == MotionEvent.ACTION_UP) {
            val paging = !pinched && zoom == fitted && abs(horizontal) > slop && abs(horizontal) > abs(vertical)
            if (paging) step(if (horizontal < 0) 1 else -1)
            performClick()
        }
        return true
    }
    override fun performClick(): Boolean { super.performClick(); return true }
    private companion object { const val NEARER = 1.5f }
}
