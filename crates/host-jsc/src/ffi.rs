//! WebKit and UIKit through objc2: a hidden web view for each life of the
//! views' page, its page's delegate, which knows that life, and the call into
//! the page. Everything here runs on the main
//! thread: each type is `MainThreadOnly`, and every entry takes a
//! `MainThreadMarker` or is a method WebKit calls there.
//!
//! What crosses the boundary:
//! - `WKWebView` (declared here: objc2-web-kit declares it for macOS only,
//!   where it is an `NSView`; on iOS it is a `UIView`): made
//!   (`initWithFrame:configuration:`), loaded once (`loadRequest:`), told its
//!   delegate (`setNavigationDelegate:`), added to a window (`addSubview:`),
//!   and called (`callAsyncJavaScript:arguments:inFrame:inContentWorld:
//!   completionHandler:`, whose block WebKit calls once, on the main
//!   thread, with a result object and an error it owns for the call).
//! - [`PageDelegate`], our `NSObject` subclass: WebKit's navigation
//!   delegate (the load finished or failed; `webViewWebContentProcessDid
//!   Terminate:`) and the `dt` scheme's handler (`webView:startURLScheme
//!   Task:` answers from the runner's bytes; `stopURLSchemeTask:` needs
//!   nothing). WebKit holds it weakly: the page keeps it.
//! - With the `gate` feature, `_webProcessIdentifier` (a private key, read
//!   by key-value coding) for the simulator gate's killer.
//!
//! Every object is owned by a `Retained` (objc2's strong reference); the
//! block's arguments are borrowed for the call. No `catch_unwind`: the
//! phone builds with `panic = "abort"`, and nothing here panics.
#![allow(
    unsafe_code,
    reason = "WebKit and UIKit calls; objc2-web-kit has no iOS WKWebView"
)]

use block2::RcBlock;
use objc2::rc::{Allocated, Retained};
use objc2::runtime::{AnyObject, NSObject, NSObjectProtocol, ProtocolObject};
use objc2::{
    AllocAnyThread, DefinedClass as _, MainThreadMarker, MainThreadOnly, define_class,
    extern_class, extern_methods, msg_send,
};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_foundation::{
    NSData, NSDictionary, NSError, NSHTTPURLResponse, NSString, NSURL, NSURLRequest,
};
use objc2_ui_kit::{
    NSObjectUIAccessibility as _, UIApplication, UIResponder, UIView, UIWindowLevelNormal,
    UIWindowScene,
};
use objc2_web_kit::{
    WKContentWorld, WKFrameInfo, WKNavigationDelegate, WKURLSchemeHandler, WKURLSchemeTask,
    WKWebViewConfiguration,
};
use std::cell::Cell;

extern_class!(
    #[unsafe(super(UIView, UIResponder, NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "WKWebView"]
    pub(crate) struct WebView;
);

impl WebView {
    extern_methods!(
        #[unsafe(method(initWithFrame:configuration:))]
        #[unsafe(method_family = init)]
        fn init_with_frame_configuration(
            this: Allocated<Self>,
            frame: CGRect,
            configuration: &WKWebViewConfiguration,
        ) -> Retained<Self>;

        #[unsafe(method(loadRequest:))]
        #[unsafe(method_family = none)]
        fn load_request(&self, request: &NSURLRequest) -> Option<Retained<AnyObject>>;

        #[unsafe(method(setNavigationDelegate:))]
        #[unsafe(method_family = none)]
        fn set_navigation_delegate(
            &self,
            delegate: Option<&ProtocolObject<dyn WKNavigationDelegate>>,
        );

        #[unsafe(method(callAsyncJavaScript:arguments:inFrame:inContentWorld:completionHandler:))]
        #[unsafe(method_family = none)]
        fn call_async_javascript(
            &self,
            body: &NSString,
            arguments: Option<&NSDictionary<NSString, AnyObject>>,
            frame: Option<&WKFrameInfo>,
            world: &WKContentWorld,
            completion: Option<&block2::DynBlock<dyn Fn(*mut AnyObject, *mut NSError)>>,
        );
    );
}

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "DucktapeViewPage"]
    #[ivars = u64]
    pub(crate) struct PageDelegate;

    unsafe impl NSObjectProtocol for PageDelegate {}

    unsafe impl WKNavigationDelegate for PageDelegate {
        #[unsafe(method(webView:didFinishNavigation:))]
        fn did_finish(&self, _web: &AnyObject, _navigation: Option<&AnyObject>) {
            crate::runner::page_loaded(*self.ivars());
        }

        #[unsafe(method(webView:didFailNavigation:withError:))]
        fn did_fail(&self, _web: &AnyObject, _navigation: Option<&AnyObject>, error: &NSError) {
            self.failed(error);
        }

        #[unsafe(method(webView:didFailProvisionalNavigation:withError:))]
        fn did_fail_provisional(
            &self,
            _web: &AnyObject,
            _navigation: Option<&AnyObject>,
            error: &NSError,
        ) {
            self.failed(error);
        }

        #[unsafe(method(webViewWebContentProcessDidTerminate:))]
        fn terminated(&self, _web: &AnyObject) {
            crate::runner::page_died(*self.ivars());
        }
    }

    unsafe impl WKURLSchemeHandler for PageDelegate {
        #[unsafe(method(webView:startURLSchemeTask:))]
        fn start(&self, _web: &AnyObject, task: &ProtocolObject<dyn WKURLSchemeTask>) {
            serve(task);
        }

        #[unsafe(method(webView:stopURLSchemeTask:))]
        fn stop(&self, _web: &AnyObject, _task: &ProtocolObject<dyn WKURLSchemeTask>) {}
    }
);

impl PageDelegate {
    fn failed(&self, error: &NSError) {
        if error.code() == -999 && error.domain().to_string() == "NSURLErrorDomain" {
            return;
        }
        crate::runner::page_failed(*self.ivars(), error.localizedDescription().to_string());
    }
}

#[derive(Clone)]
pub(crate) struct Web {
    view: Retained<WebView>,
    _delegate: Retained<PageDelegate>,
}

const PAGE: &str = "dt://app/index.html";

impl Web {
    pub(crate) fn new(mtm: MainThreadMarker, life: u64) -> Self {
        let delegate = PageDelegate::alloc(mtm).set_ivars(life);
        // SAFETY: `NSObject`'s `init` on a class of ours, its ivar set
        let delegate: Retained<PageDelegate> = unsafe { msg_send![super(delegate), init] };
        // SAFETY: a plain configuration, made on the main thread
        let configuration = unsafe { WKWebViewConfiguration::new(mtm) };
        // SAFETY: `dt` is no scheme WebKit handles itself; the handler is
        // kept alive by `Web` for as long as the view
        unsafe {
            configuration.setURLSchemeHandler_forURLScheme(
                Some(ProtocolObject::from_ref(&*delegate)),
                &NSString::from_str("dt"),
            );
        }
        let frame = CGRect::new(CGPoint::new(0., 0.), CGSize::new(1., 1.));
        let view =
            WebView::init_with_frame_configuration(WebView::alloc(mtm), frame, &configuration);
        view.set_navigation_delegate(Some(ProtocolObject::from_ref(&*delegate)));
        view.setUserInteractionEnabled(false);
        view.setAccessibilityElementsHidden(true, mtm);
        Self {
            view,
            _delegate: delegate,
        }
    }

    pub(crate) fn load(&self) {
        if let Some(url) = NSURL::URLWithString(&NSString::from_str(PAGE)) {
            let _navigation = self.view.load_request(&NSURLRequest::requestWithURL(&url));
        }
    }

    pub(crate) fn attach(&self, mtm: MainThreadMarker) {
        if self.view.window().is_some() {
            return;
        }
        let scenes = UIApplication::sharedApplication(mtm).connectedScenes();
        // SAFETY: a constant UIKit exports
        let normal = unsafe { UIWindowLevelNormal };
        let window = scenes.iter().find_map(|scene| {
            let mut windows = (scene.downcast::<UIWindowScene>().ok()?.windows()).into_iter();
            // never one laid over the app's own for a while, such as the phone's lock: the page would go with it
            windows.find(|window| window.windowLevel() == normal)
        });
        if let Some(window) = window {
            window.addSubview(&self.view);
        }
    }

    /// Its window keeps the view otherwise, and the view its process.
    pub(crate) fn let_go(self) {
        self.view.removeFromSuperview();
    }

    pub(crate) fn call(&self, a: &str, done: impl FnOnce(Result<String, String>) + 'static) {
        let done = Cell::new(Some(done));
        let block = RcBlock::new(move |result: *mut AnyObject, error: *mut NSError| {
            let Some(done) = done.take() else {
                return;
            };
            // SAFETY: WebKit passes an error it owns for the call, or null
            let answered = match unsafe { error.as_ref() } {
                Some(error) => Err(error.localizedDescription().to_string()),
                // SAFETY: the result object is WebKit's for the call, or null
                None => match unsafe { result.as_ref() }
                    .and_then(|result| result.downcast_ref::<NSString>())
                {
                    Some(text) => Ok(text.to_string()),
                    None => Err("the page answered no string".into()),
                },
            };
            done(answered);
        });
        let key = NSString::from_str("a");
        let value = NSString::from_str(a);
        let arguments =
            NSDictionary::<NSString, AnyObject>::from_slices(&[&*key], &[value.as_ref()]);
        // SAFETY: the page world, on the main thread
        let world = unsafe { WKContentWorld::pageWorld(self.view.mtm()) };
        self.view.call_async_javascript(
            &NSString::from_str("return await dt.call(a)"),
            Some(&arguments),
            None,
            &world,
            Some(&block),
        );
    }

    #[cfg(feature = "gate")]
    pub(crate) fn content_process(&self) -> Option<i32> {
        // SAFETY: key-value coding of a key WebKit's view answers with an
        // `NSNumber` (or nil before the process starts)
        let pid: Option<Retained<AnyObject>> = unsafe {
            msg_send![&*self.view, valueForKey: &*NSString::from_str("_webProcessIdentifier")]
        };
        // SAFETY: `intValue` on the `NSNumber` it answered
        pid.map(|pid| unsafe { msg_send![&*pid, intValue] })
    }
}

fn serve(task: &ProtocolObject<dyn WKURLSchemeTask>) {
    // SAFETY: the task's request, while WebKit runs the task
    let request = unsafe { task.request() };
    let found = request.URL().and_then(|url| {
        let name = url.path().map(|path| path.to_string()).unwrap_or_default();
        crate::runner::served(name.trim_start_matches('/')).map(|found| (url, found))
    });
    let Some((url, (bytes, mime))) = found else {
        let error = NSError::new(404, &NSString::from_str("industries.ducktape.views"));
        // SAFETY: the task has not been answered
        unsafe { task.didFailWithError(&error) };
        return;
    };
    let headers = NSDictionary::<NSString, NSString>::from_slices(
        &[&*NSString::from_str("Content-Type")],
        &[&*NSString::from_str(mime)],
    );
    let Some(response) = NSHTTPURLResponse::initWithURL_statusCode_HTTPVersion_headerFields(
        NSHTTPURLResponse::alloc(),
        &url,
        200,
        Some(&NSString::from_str("HTTP/1.1")),
        Some(&headers),
    ) else {
        let error = NSError::new(500, &NSString::from_str("industries.ducktape.views"));
        // SAFETY: the task has not been answered
        unsafe { task.didFailWithError(&error) };
        return;
    };
    // SAFETY: the task's one response, its data and its end, in order
    unsafe {
        task.didReceiveResponse(&response);
        task.didReceiveData(&NSData::with_bytes(&bytes));
        task.didFinish();
    }
}
