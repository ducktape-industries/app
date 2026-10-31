// The web pieces' pages: an Android WebView per page over the app's surface, where its piece paints. Rust makes,
// places and steers each (`crates/phone/src/os/android/pages.rs`) and says which addresses load (`Native.pageLoads`).
package industries.ducktape.mobile

import android.annotation.SuppressLint
import android.app.Activity
import android.content.MutableContextWrapper
import android.graphics.Bitmap
import android.os.Build
import android.os.Message
import android.view.MotionEvent
import android.view.View
import android.view.ViewGroup
import android.webkit.WebChromeClient
import android.webkit.WebResourceError
import android.webkit.WebResourceRequest
import android.webkit.WebResourceResponse
import android.webkit.WebSettings
import android.webkit.WebView
import android.webkit.WebViewClient
import android.widget.FrameLayout

/** The process's pages: they outlive an Activity made again (a font or locale change), as the seats drawing them do. */
object Pages {
    private lateinit var activity: Activity
    private var layer: FrameLayout? = null
    private val views = HashMap<Long, WebView>()
    val statuses = HashMap<Long, Int>()
    val loading = HashSet<Long>()
    private val out = HashSet<Long>()
    private var dark = false
    private var zoom = 1.0
    private var touching = false

    /** [activity] is the one drawing now: a layer over its surface, and every live page moved into it. */
    fun attach(activity: Activity) {
        this.activity = activity
        val fill = ViewGroup.LayoutParams.MATCH_PARENT
        val layer = FrameLayout(activity)
        activity.addContentView(layer, ViewGroup.LayoutParams(fill, fill))
        this.layer = layer
        for (web in views.values) {
            (web.parent as? ViewGroup)?.removeView(web)
            (web.context as? MutableContextWrapper)?.baseContext = activity
            layer.addView(web, web.layoutParams)
        }
    }

    @SuppressLint("SetJavaScriptEnabled")
    fun open(page: Long, address: String) {
        val layer = layer ?: return
        if (views.containsKey(page)) return
        val web = WebView(MutableContextWrapper(activity))
        web.visibility = View.GONE
        web.settings.javaScriptEnabled = true
        web.settings.domStorageEnabled = true
        web.settings.setSupportMultipleWindows(true)
        web.settings.javaScriptCanOpenWindowsAutomatically = false
        web.webViewClient = Client(page)
        web.webChromeClient = Chrome(page)
        look(web)
        layer.addView(web, FrameLayout.LayoutParams(0, 0))
        views[page] = web
        statuses[page] = -1
        web.loadUrl(address)
    }

    fun place(page: Long, shown: Boolean, x: Float, y: Float, width: Float, height: Float) {
        val web = views[page] ?: return
        web.x = x
        web.y = y
        web.layoutParams = FrameLayout.LayoutParams(width.toInt(), height.toInt())
        web.visibility = if (shown) View.VISIBLE else View.GONE
    }

    fun go(page: Long, to: Int, address: String) {
        val web = views[page] ?: return
        when (to) {
            0 -> web.loadUrl(address)
            1 -> web.goBack()
            2 -> web.goForward()
            3 -> web.reload()
            else -> web.stopLoading()
        }
    }

    fun newWindowsOut(page: Long, takes: Boolean) {
        if (takes) out.add(page) else out.remove(page)
    }

    fun appearance(dark: Boolean, zoom: Double) {
        this.dark = dark
        this.zoom = zoom
        views.values.forEach(::look)
    }

    fun close(page: Long) {
        statuses.remove(page)
        loading.remove(page)
        out.remove(page)
        views.remove(page)?.let {
            (it.parent as? ViewGroup)?.removeView(it)
            it.destroy()
        }
    }

    /** Whether [event]'s gesture began on a shown page, which then takes the whole gesture from the app. */
    fun takes(event: MotionEvent): Boolean {
        if (event.actionMasked == MotionEvent.ACTION_DOWN) {
            touching = views.values.any { it.visibility == View.VISIBLE && it.holds(event) }
        }
        val took = touching
        if (event.actionMasked == MotionEvent.ACTION_UP || event.actionMasked == MotionEvent.ACTION_CANCEL) {
            touching = false
        }
        return took
    }

    private fun View.holds(event: MotionEvent): Boolean {
        val at = IntArray(2)
        getLocationOnScreen(at)
        return event.rawX >= at[0] && event.rawX < at[0] + width && event.rawY >= at[1] && event.rawY < at[1] + height
    }

    private fun look(web: WebView) {
        web.settings.textZoom = (zoom * 100).toInt()
        if (Build.VERSION.SDK_INT >= 33) {
            web.settings.isAlgorithmicDarkeningAllowed = dark
        } else if (Build.VERSION.SDK_INT >= 29) {
            @Suppress("DEPRECATION")
            web.settings.forceDark = if (dark) WebSettings.FORCE_DARK_ON else WebSettings.FORCE_DARK_OFF
        }
    }

    fun tell(page: Long, web: WebView) {
        val flags = (if (page in loading) 1 else 0) or
            (if (web.canGoBack()) 2 else 0) or
            (if (web.canGoForward()) 4 else 0)
        Native.pageState(page, web.url ?: "", web.title ?: "", flags, statuses[page] ?: -1)
    }

    fun opened(page: Long, from: WebView, address: String) {
        if (!Native.pageLoads(address)) return
        if (page in out) Native.pageNewWindow(page, address) else from.loadUrl(address)
    }

    private class Client(private val page: Long) : WebViewClient() {
        override fun shouldOverrideUrlLoading(view: WebView, request: WebResourceRequest): Boolean {
            val address = request.url.toString()
            val stays = !request.isForMainFrame || Native.pageLoads(address) || request.url.scheme == "about"
            if (!stays) Native.pageLeave(page, address)
            return !stays
        }

        override fun onPageStarted(view: WebView, url: String?, favicon: Bitmap?) {
            loading.add(page)
            statuses[page] = -1
            tell(page, view)
        }

        override fun onPageFinished(view: WebView, url: String?) {
            loading.remove(page)
            if (statuses[page] == -1) statuses[page] = 200
            tell(page, view)
        }

        override fun onReceivedHttpError(view: WebView, request: WebResourceRequest, response: WebResourceResponse) {
            if (request.isForMainFrame) statuses[page] = response.statusCode
        }

        override fun onReceivedError(view: WebView, request: WebResourceRequest, error: WebResourceError) {
            if (!request.isForMainFrame) return
            statuses[page] = 0
            tell(page, view)
        }

        override fun doUpdateVisitedHistory(view: WebView, url: String?, isReload: Boolean) = tell(page, view)
    }

    private class Chrome(private val page: Long) : WebChromeClient() {
        override fun onReceivedTitle(view: WebView, title: String?) = tell(page, view)

        override fun onCreateWindow(view: WebView, isDialog: Boolean, isUserGesture: Boolean, resultMsg: Message): Boolean {
            if (!isUserGesture) return false
            val probe = WebView(view.context)
            probe.webViewClient = object : WebViewClient() {
                private var heard = false

                private fun heard(address: String) {
                    if (heard) return
                    heard = true
                    opened(page, view, address)
                    probe.post { probe.destroy() }
                }

                override fun shouldOverrideUrlLoading(probe: WebView, request: WebResourceRequest): Boolean {
                    heard(request.url.toString())
                    return true
                }

                override fun onPageStarted(probe: WebView, url: String?, favicon: Bitmap?) {
                    probe.stopLoading()
                    url?.let(::heard)
                }
            }
            (resultMsg.obj as WebView.WebViewTransport).webView = probe
            resultMsg.sendToTarget()
            return true
        }
    }
}
