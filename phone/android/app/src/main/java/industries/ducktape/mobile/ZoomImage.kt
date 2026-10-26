package industries.ducktape.mobile

import android.content.Context
import android.graphics.Bitmap
import android.graphics.Matrix
import android.graphics.RectF
import android.view.GestureDetector
import android.view.MotionEvent
import android.view.ScaleGestureDetector
import android.view.ViewConfiguration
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
        override fun onScale(detector: ScaleGestureDetector): Boolean {
            val next = max(fitted, zoom * detector.scaleFactor)
            if (!next.isFinite()) return false
            transform.postScale(next / zoom, next / zoom, detector.focusX, detector.focusY)
            zoom = next
            constrained()
            return true
        }
    })
    private val gesture = GestureDetector(context, object : GestureDetector.SimpleOnGestureListener() {
        override fun onDown(event: MotionEvent) = true
        override fun onScroll(first: MotionEvent?, event: MotionEvent, dx: Float, dy: Float): Boolean {
            if (scale.isInProgress) return true
            if (zoom > fitted) {
                transform.postTranslate(-dx, -dy)
                constrained()
            } else {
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
    init { scaleType = ScaleType.MATRIX }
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
}
