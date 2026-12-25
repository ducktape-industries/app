//! A gpui `Platform` that wraps another: each window it opens keeps the accessibility callbacks
//! gpui gives it and the tree gpui's updates build, hands both on, and lets the host activate, read
//! and act on that tree the way an OS adapter does; a new look spreads over what it last showed.
mod spread;

pub use spread::{Grown, Keeping};

use std::{
    any::Any,
    cell::{Cell, RefCell},
    collections::{HashMap, HashSet},
    ffi::{OsString, c_void},
    path::{Path, PathBuf},
    ptr::NonNull,
    rc::{Rc, Weak},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

use futures::channel::oneshot;
use gpui::{
    A11yCallbacks, AccessibilityPreferences, Action, ActivationPolicy, ActivityGuard,
    AnyWindowHandle, AppLifecyclePhase, BackgroundExecutor, Bounds, Capslock, ClipboardItem,
    ClipboardReadError, Corners, CursorStyle, Decorations, DispatchEventResult,
    ExternalDragPayload, ForegroundExecutor, GpuSpecs, GraphicalEnvironment, KeptKey, KeyDownEvent,
    KeybindingKeystroke, Keymap, Menu, MenuItem, Modifiers, NativeViewId, OwnedMenu,
    PathPromptOptions, Pixels, Platform, PlatformAtlas, PlatformDisplay, PlatformGestures,
    PlatformInfo, PlatformInput, PlatformInputHandler, PlatformKeyboardLayout,
    PlatformKeyboardMapper, PlatformTextSystem, PlatformWindow, Point, PowerMode, PromptButton,
    PromptLevel, RequestFrameOptions, ResizeEdge, ScaledPixels, Scene, ScreenCaptureSource, Size,
    SystemNotification, SystemNotificationResponse, SystemWindowTab, Task, TextInputConfiguration,
    TextInputStateChange, ThermalState, WindowAppearance, WindowBackgroundAppearance, WindowBounds,
    WindowButtonLayout, WindowControlArea, WindowControls, WindowDecorations, WindowId,
    WindowInsets, WindowParams, WindowVisibility, WindowingRequest, accesskit,
};
use parking_lot::Mutex;
use raw_window_handle::{
    DisplayHandle, HandleError, HasDisplayHandle, HasWindowHandle, WindowHandle,
};
use smallvec::SmallVec;

/// The pictures the app's windows made since it began.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Frames {
    pub drawn: u64,
    pub shown: u64,
}

pub struct A11yPlatform {
    inner: Rc<dyn Platform>,
    windows: RefCell<HashMap<WindowId, Weak<WindowA11y>>>,
    frames: Rc<Cell<Frames>>,
    waiting_anywhere: Rc<RefCell<Vec<oneshot::Sender<()>>>>,
}

impl A11yPlatform {
    pub fn new(inner: Rc<dyn Platform>) -> Rc<Self> {
        Rc::new(Self {
            inner,
            windows: RefCell::default(),
            frames: Rc::default(),
            waiting_anywhere: Rc::default(),
        })
    }

    pub fn window(&self, handle: AnyWindowHandle) -> Option<Rc<WindowA11y>> {
        self.windows
            .borrow()
            .get(&handle.window_id())
            .and_then(Weak::upgrade)
    }

    pub fn frames(&self) -> Frames {
        self.frames.get()
    }

    pub fn spreads(&self, grown: Grown) {
        let windows = self.windows.borrow();
        for window in windows.values().filter_map(Weak::upgrade) {
            window.spreads.begin(grown.clone());
        }
    }
}

#[derive(Default)]
pub struct WindowA11y {
    callbacks: RefCell<Option<Arc<Mutex<A11yCallbacks>>>>,
    tree: RefCell<Option<Held>>,
    waiting_for_a_frame: RefCell<Vec<oneshot::Sender<()>>>,
    frame_wanted: Cell<bool>,
    drawn_not_shown: Cell<bool>,
    woken_in_this_request: Cell<bool>,
    wrapped_adapter_active: Arc<AtomicBool>,
    wrapped_adapter_needs_whole: Arc<AtomicBool>,
    hidden: Cell<bool>,
    frames: Rc<Cell<Frames>>,
    waiting_anywhere: Rc<RefCell<Vec<oneshot::Sender<()>>>>,
    spreads: spread::Spreads,
}

impl WindowA11y {
    pub fn activate(&self) -> bool {
        let Some(callbacks) = self.callbacks() else {
            return false;
        };
        (callbacks.lock().activation)();
        true
    }

    pub fn act(&self, request: accesskit::ActionRequest) -> bool {
        let Some(callbacks) = self.callbacks() else {
            return false;
        };
        (callbacks.lock().action)(request);
        true
    }

    pub fn tree(&self) -> Option<accesskit::TreeUpdate> {
        self.tree.borrow().as_ref().map(Held::whole)
    }

    pub fn has_tree(&self) -> bool {
        self.tree.borrow().is_some()
    }

    pub fn wants_frame(&self) -> bool {
        self.frame_wanted.get()
    }

    pub fn presents(&self) -> bool {
        !self.hidden.get()
    }

    pub fn next_change_anywhere(&self) -> oneshot::Receiver<()> {
        let (tell, told) = oneshot::channel();
        self.waiting_anywhere.borrow_mut().push(tell);
        told
    }

    pub fn next_frame(&self) -> oneshot::Receiver<()> {
        let (tell, told) = oneshot::channel();
        match self.hidden.get() {
            true => {
                let _ = tell.send(());
            }
            false => self.waiting_for_a_frame.borrow_mut().push(tell),
        }
        told
    }

    fn woken(&self) {
        self.frame_wanted.set(true);
        self.woken_in_this_request.set(true);
        if self.hidden.get() {
            tell(&self.waiting_anywhere);
        }
    }

    fn visibility_changed(&self, visibility: WindowVisibility) {
        self.hidden.set(!visibility.is_visible());
        if self.hidden.get() {
            tell(&self.waiting_for_a_frame);
            tell(&self.waiting_anywhere);
        }
    }

    fn request_begins(&self) {
        self.woken_in_this_request.set(false);
    }

    fn drawing(&self) {
        let frames = self.frames.get();
        self.frames.set(Frames {
            drawn: frames.drawn + 1,
            ..frames
        });
        self.frame_wanted.set(false);
        self.drawn_not_shown.set(true);
    }

    fn request_ends(&self) {
        self.frame_wanted
            .set(self.frame_wanted.get() && self.woken_in_this_request.get());
    }

    fn presented(&self) {
        let frames = self.frames.get();
        self.frames.set(Frames {
            shown: frames.shown + 1,
            ..frames
        });
        if !self.drawn_not_shown.replace(false) {
            return;
        }
        tell(&self.waiting_for_a_frame);
        tell(&self.waiting_anywhere);
    }

    fn callbacks(&self) -> Option<Arc<Mutex<A11yCallbacks>>> {
        self.callbacks.borrow().clone()
    }
}

struct Held {
    nodes: HashMap<accesskit::NodeId, accesskit::Node>,
    tree: Option<accesskit::Tree>,
    tree_id: accesskit::TreeId,
    focus: accesskit::NodeId,
}

impl Held {
    fn empty(update: &accesskit::TreeUpdate) -> Self {
        Self {
            nodes: HashMap::new(),
            tree: None,
            tree_id: update.tree_id,
            focus: update.focus,
        }
    }

    fn apply(&mut self, update: accesskit::TreeUpdate) -> accesskit::TreeUpdate {
        let changed: Vec<(accesskit::NodeId, accesskit::Node)> = update
            .nodes
            .into_iter()
            .filter(|(id, node)| self.nodes.get(id) != Some(node))
            .collect();
        let adopted: HashSet<accesskit::NodeId> = changed
            .iter()
            .flat_map(|(_, node)| node.children().iter().copied())
            .collect();
        let mut dropped = Vec::new();
        for (id, node) in &changed {
            if let Some(old) = self.nodes.insert(*id, node.clone()) {
                dropped.extend_from_slice(old.children());
            }
        }
        while let Some(id) = dropped.pop() {
            if adopted.contains(&id) {
                continue;
            }
            if let Some(old) = self.nodes.remove(&id) {
                dropped.extend_from_slice(old.children());
            }
        }
        if update.tree.is_some() {
            self.tree.clone_from(&update.tree);
        }
        self.tree_id = update.tree_id;
        self.focus = update.focus;
        accesskit::TreeUpdate {
            nodes: changed,
            ..update
        }
    }

    fn whole(&self) -> accesskit::TreeUpdate {
        let mut nodes = Vec::with_capacity(self.nodes.len());
        let mut stack: Vec<(accesskit::NodeId, bool)> =
            self.tree.iter().map(|tree| (tree.root, false)).collect();
        while let Some((id, below_done)) = stack.pop() {
            let Some(node) = self.nodes.get(&id) else {
                continue;
            };
            if below_done {
                nodes.push((id, node.clone()));
            } else {
                stack.push((id, true));
                stack.extend(node.children().iter().rev().map(|child| (*child, false)));
            }
        }
        accesskit::TreeUpdate {
            nodes,
            tree: self.tree.clone(),
            tree_id: self.tree_id,
            focus: self.focus,
        }
    }
}

fn tell(waiting: &RefCell<Vec<oneshot::Sender<()>>>) {
    for waiting in waiting.take() {
        let _ = waiting.send(());
    }
}

fn handed_on(
    kept: Arc<Mutex<A11yCallbacks>>,
    adapter_active: Arc<AtomicBool>,
    adapter_needs_whole: Arc<AtomicBool>,
) -> A11yCallbacks {
    let activation = kept.clone();
    let action = kept.clone();
    let activated = adapter_active.clone();
    A11yCallbacks {
        activation: Box::new(move || {
            activated.store(true, Ordering::SeqCst);
            adapter_needs_whole.store(true, Ordering::SeqCst);
            (activation.lock().activation)()
        }),
        action: Box::new(move |request| (action.lock().action)(request)),
        deactivation: Box::new(move || {
            adapter_active.store(false, Ordering::SeqCst);
            (kept.lock().deactivation)()
        }),
    }
}

struct A11yWindow {
    inner: Box<dyn PlatformWindow>,
    a11y: Rc<WindowA11y>,
}

impl A11yWindow {
    fn asks_for_the_next_frame(&self) {
        self.inner.schedule_frame();
        if let Some(wake) = self.inner.frame_waker() {
            wake();
        }
    }
}

impl Platform for A11yPlatform {
    fn background_executor(&self) -> BackgroundExecutor {
        self.inner.background_executor()
    }
    fn foreground_executor(&self) -> ForegroundExecutor {
        self.inner.foreground_executor()
    }
    fn text_system(&self) -> Arc<dyn PlatformTextSystem> {
        self.inner.text_system()
    }
    fn run(&self, on_finish_launching: Box<dyn 'static + FnOnce()>) {
        self.inner.run(on_finish_launching)
    }
    fn quit(&self) {
        self.inner.quit()
    }
    fn set_initial_windowing(&self, request: WindowingRequest) {
        self.inner.set_initial_windowing(request)
    }
    fn request_windowing(&self, request: WindowingRequest) -> Task<anyhow::Result<()>> {
        self.inner.request_windowing(request)
    }
    fn restart(&self, binary_path: Option<PathBuf>, arguments: Vec<OsString>) {
        self.inner.restart(binary_path, arguments)
    }
    fn activate(&self, ignoring_other_apps: bool) {
        self.inner.activate(ignoring_other_apps)
    }
    fn set_activation_policy(&self, policy: ActivationPolicy) {
        self.inner.set_activation_policy(policy)
    }
    fn hide(&self) {
        self.inner.hide()
    }
    fn hide_other_apps(&self) {
        self.inner.hide_other_apps()
    }
    fn unhide_other_apps(&self) {
        self.inner.unhide_other_apps()
    }
    fn displays(&self) -> Vec<Rc<dyn PlatformDisplay>> {
        self.inner.displays()
    }
    fn primary_display(&self) -> Option<Rc<dyn PlatformDisplay>> {
        self.inner.primary_display()
    }
    fn on_displays_changed(&self, callback: Box<dyn FnMut()>) {
        self.inner.on_displays_changed(callback)
    }
    fn active_window(&self) -> Option<AnyWindowHandle> {
        self.inner.active_window()
    }
    fn window_stack(&self) -> Option<Vec<AnyWindowHandle>> {
        self.inner.window_stack()
    }
    fn is_screen_capture_supported(&self) -> bool {
        self.inner.is_screen_capture_supported()
    }
    fn screen_capture_sources(
        &self,
    ) -> oneshot::Receiver<anyhow::Result<Vec<Rc<dyn ScreenCaptureSource>>>> {
        self.inner.screen_capture_sources()
    }
    fn open_window(
        &self,
        handle: AnyWindowHandle,
        options: WindowParams,
    ) -> anyhow::Result<Box<dyn PlatformWindow>> {
        let inner = self.inner.open_window(handle, options)?;
        let a11y = Rc::new(WindowA11y {
            hidden: Cell::new(!inner.visibility().is_visible()),
            frames: self.frames.clone(),
            waiting_anywhere: self.waiting_anywhere.clone(),
            ..WindowA11y::default()
        });
        let mut windows = self.windows.borrow_mut();
        windows.retain(|_, kept| kept.strong_count() > 0);
        windows.insert(handle.window_id(), Rc::downgrade(&a11y));
        drop(windows);
        tell(&self.waiting_anywhere);
        Ok(Box::new(A11yWindow { inner, a11y }))
    }
    fn window_appearance(&self) -> WindowAppearance {
        self.inner.window_appearance()
    }
    fn set_window_appearance(&self, appearance: Option<WindowAppearance>) {
        self.inner.set_window_appearance(appearance)
    }
    fn button_layout(&self) -> Option<WindowButtonLayout> {
        self.inner.button_layout()
    }
    fn open_url(&self, url: &str) {
        self.inner.open_url(url)
    }
    fn text_scale_factor(&self) -> f32 {
        self.inner.text_scale_factor()
    }
    fn on_text_scale_factor_change(&self, callback: Box<dyn FnMut()>) {
        self.inner.on_text_scale_factor_change(callback)
    }
    fn accessibility_preferences(&self) -> AccessibilityPreferences {
        self.inner.accessibility_preferences()
    }
    fn on_accessibility_preferences_change(&self, callback: Box<dyn FnMut()>) {
        self.inner.on_accessibility_preferences_change(callback)
    }
    fn on_open_urls(&self, callback: Box<dyn FnMut(Vec<String>)>) {
        self.inner.on_open_urls(callback)
    }
    fn register_url_scheme(&self, url: &str) -> Task<anyhow::Result<()>> {
        self.inner.register_url_scheme(url)
    }
    fn prompt_for_paths(
        &self,
        options: PathPromptOptions,
    ) -> oneshot::Receiver<anyhow::Result<Option<Vec<PathBuf>>>> {
        self.inner.prompt_for_paths(options)
    }
    fn prompt_for_new_path(
        &self,
        directory: &Path,
        suggested_name: Option<&str>,
    ) -> oneshot::Receiver<anyhow::Result<Option<PathBuf>>> {
        self.inner.prompt_for_new_path(directory, suggested_name)
    }
    fn can_select_mixed_files_and_dirs(&self) -> bool {
        self.inner.can_select_mixed_files_and_dirs()
    }
    fn reveal_path(&self, path: &Path) {
        self.inner.reveal_path(path)
    }
    fn open_with_system(&self, path: &Path) {
        self.inner.open_with_system(path)
    }
    fn on_quit(&self, callback: Box<dyn FnMut() -> bool>) {
        self.inner.on_quit(callback)
    }
    fn on_reopen(&self, callback: Box<dyn FnMut()>) {
        self.inner.on_reopen(callback)
    }
    fn on_system_sleep(&self, callback: Box<dyn FnMut()>) {
        self.inner.on_system_sleep(callback)
    }
    fn on_system_wake(&self, callback: Box<dyn FnMut()>) {
        self.inner.on_system_wake(callback)
    }
    fn on_app_lifecycle(&self, callback: Box<dyn FnMut(AppLifecyclePhase)>) {
        self.inner.on_app_lifecycle(callback)
    }
    fn on_memory_warning(&self, callback: Box<dyn FnMut()>) {
        self.inner.on_memory_warning(callback)
    }
    fn gestures(&self) -> Option<Rc<dyn PlatformGestures>> {
        self.inner.gestures()
    }
    fn set_menus(&self, menus: Vec<Menu>, keymap: &Keymap) {
        self.inner.set_menus(menus, keymap)
    }
    fn get_menus(&self) -> Option<Vec<OwnedMenu>> {
        self.inner.get_menus()
    }
    fn set_dock_menu(&self, menu: Vec<MenuItem>, keymap: &Keymap) {
        self.inner.set_dock_menu(menu, keymap)
    }
    fn perform_dock_menu_action(&self, action: usize) {
        self.inner.perform_dock_menu_action(action)
    }
    fn add_recent_document(&self, path: &Path) {
        self.inner.add_recent_document(path)
    }
    fn update_jump_list(
        &self,
        menus: Vec<MenuItem>,
        entries: Vec<SmallVec<[PathBuf; 2]>>,
    ) -> Task<Vec<SmallVec<[PathBuf; 2]>>> {
        self.inner.update_jump_list(menus, entries)
    }
    fn on_app_menu_action(&self, callback: Box<dyn FnMut(&dyn Action)>) {
        self.inner.on_app_menu_action(callback)
    }
    fn on_will_open_app_menu(&self, callback: Box<dyn FnMut()>) {
        self.inner.on_will_open_app_menu(callback)
    }
    fn on_validate_app_menu_command(&self, callback: Box<dyn FnMut(&dyn Action) -> bool>) {
        self.inner.on_validate_app_menu_command(callback)
    }
    fn thermal_state(&self) -> ThermalState {
        self.inner.thermal_state()
    }
    fn on_thermal_state_change(&self, callback: Box<dyn FnMut()>) {
        self.inner.on_thermal_state_change(callback)
    }
    fn power_mode(&self) -> PowerMode {
        self.inner.power_mode()
    }
    fn on_power_mode_change(&self, callback: Box<dyn FnMut()>) {
        self.inner.on_power_mode_change(callback)
    }
    fn debug_state(&self) -> serde_json::Value {
        self.inner.debug_state()
    }
    fn prevent_idle_sleep(&self, reason: &str) -> Task<anyhow::Result<ActivityGuard>> {
        self.inner.prevent_idle_sleep(reason)
    }
    fn set_app_identity(&self, identifier: &str, name: &str) {
        self.inner.set_app_identity(identifier, name)
    }
    fn show_system_notification(&self, notification: SystemNotification) {
        self.inner.show_system_notification(notification)
    }
    fn dismiss_system_notification(&self, tag: &str) -> Task<()> {
        self.inner.dismiss_system_notification(tag)
    }
    fn on_system_notification_response(
        &self,
        callback: Box<dyn FnMut(SystemNotificationResponse)>,
    ) {
        self.inner.on_system_notification_response(callback)
    }
    fn compositor_name(&self) -> &'static str {
        self.inner.compositor_name()
    }
    fn graphical_environment(&self) -> Option<GraphicalEnvironment> {
        self.inner.graphical_environment()
    }
    fn app_path(&self) -> anyhow::Result<PathBuf> {
        self.inner.app_path()
    }
    fn path_for_auxiliary_executable(&self, name: &str) -> anyhow::Result<PathBuf> {
        self.inner.path_for_auxiliary_executable(name)
    }
    fn set_cursor_style(&self, style: CursorStyle) {
        self.inner.set_cursor_style(style)
    }
    fn hide_cursor_until_mouse_moves(&self) {
        self.inner.hide_cursor_until_mouse_moves()
    }
    fn is_cursor_visible(&self) -> bool {
        self.inner.is_cursor_visible()
    }
    fn should_auto_hide_scrollbars(&self) -> bool {
        self.inner.should_auto_hide_scrollbars()
    }
    fn read_from_clipboard(&self) -> Option<ClipboardItem> {
        self.inner.read_from_clipboard()
    }
    fn write_to_clipboard(&self, item: ClipboardItem) {
        self.inner.write_to_clipboard(item)
    }
    fn read_from_clipboard_async(&self) -> Task<Result<Option<ClipboardItem>, ClipboardReadError>> {
        self.inner.read_from_clipboard_async()
    }
    #[cfg(any(target_os = "linux", target_os = "freebsd"))]
    fn read_from_primary(&self) -> Option<ClipboardItem> {
        self.inner.read_from_primary()
    }
    #[cfg(any(target_os = "linux", target_os = "freebsd"))]
    fn write_to_primary(&self, item: ClipboardItem) {
        self.inner.write_to_primary(item)
    }
    #[cfg(target_os = "macos")]
    fn read_from_find_pasteboard(&self) -> Option<ClipboardItem> {
        self.inner.read_from_find_pasteboard()
    }
    #[cfg(target_os = "macos")]
    fn write_to_find_pasteboard(&self, item: ClipboardItem) {
        self.inner.write_to_find_pasteboard(item)
    }
    fn write_credentials(
        &self,
        url: &str,
        username: &str,
        password: &[u8],
    ) -> Task<anyhow::Result<()>> {
        self.inner.write_credentials(url, username, password)
    }
    #[cfg(target_os = "macos")]
    fn write_credentials_if_not_exists(
        &self,
        url: &str,
        username: &str,
        password: &[u8],
    ) -> Task<anyhow::Result<bool>> {
        self.inner
            .write_credentials_if_not_exists(url, username, password)
    }
    fn read_credentials(&self, url: &str) -> Task<anyhow::Result<Option<(String, Vec<u8>)>>> {
        self.inner.read_credentials(url)
    }
    fn delete_credentials(&self, url: &str) -> Task<anyhow::Result<()>> {
        self.inner.delete_credentials(url)
    }
    fn platform_info(&self) -> PlatformInfo {
        self.inner.platform_info()
    }
    fn keyboard_layout(&self) -> Box<dyn PlatformKeyboardLayout> {
        self.inner.keyboard_layout()
    }
    fn keyboard_mapper(&self) -> Rc<dyn PlatformKeyboardMapper> {
        self.inner.keyboard_mapper()
    }
    fn on_keyboard_layout_change(&self, callback: Box<dyn FnMut()>) {
        self.inner.on_keyboard_layout_change(callback)
    }
}

impl HasWindowHandle for A11yWindow {
    fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
        self.inner.window_handle()
    }
}

impl HasDisplayHandle for A11yWindow {
    fn display_handle(&self) -> Result<DisplayHandle<'_>, HandleError> {
        self.inner.display_handle()
    }
}

impl PlatformWindow for A11yWindow {
    fn bounds(&self) -> Bounds<Pixels> {
        self.inner.bounds()
    }
    fn is_maximized(&self) -> bool {
        self.inner.is_maximized()
    }
    fn window_bounds(&self) -> WindowBounds {
        self.inner.window_bounds()
    }
    fn content_size(&self) -> Size<Pixels> {
        self.inner.content_size()
    }
    fn visual_viewport_bounds(&self) -> Bounds<Pixels> {
        self.inner.visual_viewport_bounds()
    }
    fn on_visual_viewport_changed(&self, callback: Box<dyn FnMut()>) {
        self.inner.on_visual_viewport_changed(callback)
    }
    fn prepare_frame(&self) -> bool {
        self.a11y.drawing();
        self.inner.prepare_frame()
    }
    fn resize(&mut self, size: Size<Pixels>) {
        self.inner.resize(size)
    }
    fn scale_factor(&self) -> f32 {
        self.inner.scale_factor()
    }
    fn appearance(&self) -> WindowAppearance {
        self.inner.appearance()
    }
    fn display(&self) -> Option<Rc<dyn PlatformDisplay>> {
        self.inner.display()
    }
    fn mouse_position(&self) -> Point<Pixels> {
        self.inner.mouse_position()
    }
    fn modifiers(&self) -> Modifiers {
        self.inner.modifiers()
    }
    fn capslock(&self) -> Capslock {
        self.inner.capslock()
    }
    fn keep_key(&self, key: &KeyDownEvent) -> Option<KeptKey> {
        self.inner.keep_key(key)
    }
    fn set_input_handler(&mut self, input_handler: PlatformInputHandler) {
        self.inner.set_input_handler(input_handler)
    }
    fn take_input_handler(&mut self) -> Option<PlatformInputHandler> {
        self.inner.take_input_handler()
    }
    fn set_text_input_configuration(&mut self, configuration: TextInputConfiguration) {
        self.inner.set_text_input_configuration(configuration)
    }
    fn prompt(
        &self,
        level: PromptLevel,
        msg: &str,
        detail: Option<&str>,
        answers: &[PromptButton],
    ) -> Option<oneshot::Receiver<usize>> {
        self.inner.prompt(level, msg, detail, answers)
    }
    fn activate(&self) {
        self.inner.activate()
    }
    fn request_attention(&self) {
        self.inner.request_attention()
    }
    fn is_active(&self) -> bool {
        self.inner.is_active()
    }
    fn visibility(&self) -> WindowVisibility {
        self.inner.visibility()
    }
    fn is_hovered(&self) -> bool {
        self.inner.is_hovered()
    }
    fn background_appearance(&self) -> WindowBackgroundAppearance {
        self.inner.background_appearance()
    }
    fn set_title(&mut self, title: &str) {
        self.inner.set_title(title)
    }
    fn set_background_appearance(&self, background_appearance: WindowBackgroundAppearance) {
        self.inner.set_background_appearance(background_appearance)
    }
    fn minimize(&self) {
        self.inner.minimize()
    }
    fn zoom(&self) {
        self.inner.zoom()
    }
    fn toggle_fullscreen(&self) {
        self.inner.toggle_fullscreen()
    }
    fn is_fullscreen(&self) -> bool {
        self.inner.is_fullscreen()
    }
    fn debug_state(&self) -> serde_json::Value {
        self.inner.debug_state()
    }
    fn frame_waker(&self) -> Option<Rc<dyn Fn()>> {
        let inner = self.inner.frame_waker();
        let a11y = self.a11y.clone();
        Some(Rc::new(move || {
            a11y.woken();
            if let Some(inner) = &inner {
                inner();
            }
        }))
    }
    fn on_request_frame(&self, mut callback: Box<dyn FnMut(RequestFrameOptions)>) {
        let a11y = self.a11y.clone();
        self.inner.on_request_frame(Box::new(move |mut options| {
            a11y.request_begins();
            options.require_presentation |= a11y.spreads.under_way();
            callback(options);
            a11y.request_ends();
        }))
    }
    fn on_geometry_read(&self, callback: Box<dyn FnMut()>) {
        self.inner.on_geometry_read(callback)
    }
    fn on_input(&self, mut callback: Box<dyn FnMut(PlatformInput) -> DispatchEventResult>) {
        let a11y = self.a11y.clone();
        self.inner.on_input(Box::new(move |input| {
            let pressed = match &input {
                PlatformInput::MouseDown(event) => Some(event.position),
                PlatformInput::MouseUp(event) => Some(event.position),
                PlatformInput::Touch(event) => Some(event.position),
                _ => None,
            };
            if let Some(at) = pressed {
                a11y.spreads.pressed.set(at);
            }
            callback(input)
        }))
    }
    fn on_active_status_change(&self, callback: Box<dyn FnMut(bool)>) {
        self.inner.on_active_status_change(callback)
    }
    fn on_visibility_change(&self, mut callback: Box<dyn FnMut(WindowVisibility)>) {
        let a11y = self.a11y.clone();
        self.inner.on_visibility_change(Box::new(move |visibility| {
            a11y.visibility_changed(visibility);
            callback(visibility);
        }))
    }
    fn on_hover_status_change(&self, callback: Box<dyn FnMut(bool)>) {
        self.inner.on_hover_status_change(callback)
    }
    fn on_resize(&self, callback: Box<dyn FnMut(Size<Pixels>, f32)>) {
        self.inner.on_resize(callback)
    }
    fn on_moved(&self, callback: Box<dyn FnMut()>) {
        self.inner.on_moved(callback)
    }
    fn on_display_changed(&self, callback: Box<dyn FnMut()>) {
        self.inner.on_display_changed(callback)
    }
    fn on_should_close(&self, callback: Box<dyn FnMut() -> bool>) {
        self.inner.on_should_close(callback)
    }
    fn on_hit_test_window_control(&self, callback: Box<dyn FnMut() -> Option<WindowControlArea>>) {
        self.inner.on_hit_test_window_control(callback)
    }
    fn on_close(&self, callback: Box<dyn FnOnce()>) {
        let a11y = self.a11y.clone();
        self.inner.on_close(Box::new(move || {
            callback();
            tell(&a11y.waiting_anywhere);
        }))
    }
    unsafe fn attach_native_view(
        &self,
        id: NativeViewId,
        view: NonNull<c_void>,
    ) -> Option<Box<dyn Any>> {
        // SAFETY: the caller's promise about `view` is the one the wrapped window asks for
        unsafe { self.inner.attach_native_view(id, view) }
    }
    fn set_focused_native_view(&self, id: Option<NativeViewId>) {
        self.inner.set_focused_native_view(id)
    }
    fn on_hit_test_native_view(
        &self,
        callback: Box<dyn FnMut(Point<Pixels>) -> Option<NativeViewId>>,
    ) {
        self.inner.on_hit_test_native_view(callback)
    }
    fn on_native_view_focused(&self, callback: Box<dyn FnMut(NativeViewId)>) {
        self.inner.on_native_view_focused(callback)
    }
    fn on_key_down_before_native_view(&self, callback: Box<dyn FnMut(KeyDownEvent) -> bool>) {
        self.inner.on_key_down_before_native_view(callback)
    }
    fn on_appearance_changed(&self, callback: Box<dyn FnMut()>) {
        self.inner.on_appearance_changed(callback)
    }
    fn on_button_layout_changed(&self, callback: Box<dyn FnMut()>) {
        self.inner.on_button_layout_changed(callback)
    }
    fn draw(&self, scene: &Scene) {
        let size = self.inner.content_size();
        let scale = self.inner.scale_factor();
        match self.a11y.spreads.over(scene, size, scale) {
            Some(both) => {
                self.inner.draw(&both);
                self.asks_for_the_next_frame();
            }
            None => self.inner.draw(scene),
        }
        self.a11y.presented();
    }
    fn draw_changed(&self, scene: &Scene, changed: &[Bounds<ScaledPixels>]) -> bool {
        let is_shown = !self.a11y.spreads.needs_whole() && self.inner.draw_changed(scene, changed);
        if is_shown {
            self.a11y.presented();
        }
        is_shown
    }
    fn schedule_frame(&self) {
        self.inner.schedule_frame()
    }
    fn sprite_atlas(&self) -> Arc<dyn PlatformAtlas> {
        self.inner.sprite_atlas()
    }
    fn is_subpixel_rendering_supported(&self) -> bool {
        self.inner.is_subpixel_rendering_supported()
    }
    fn get_title(&self) -> String {
        self.inner.get_title()
    }
    fn tabbed_windows(&self) -> Option<Vec<SystemWindowTab>> {
        self.inner.tabbed_windows()
    }
    fn tab_bar_visible(&self) -> bool {
        self.inner.tab_bar_visible()
    }
    fn set_edited(&mut self, edited: bool) {
        self.inner.set_edited(edited)
    }
    fn set_document_path(&self, path: Option<&Path>) {
        self.inner.set_document_path(path)
    }
    fn can_preview_files(&self) -> bool {
        self.inner.can_preview_files()
    }
    fn preview_file(&self, path: &Path, dismiss_keystrokes: Vec<KeybindingKeystroke>) {
        self.inner.preview_file(path, dismiss_keystrokes)
    }
    fn toggle_simple_fullscreen(&self) {
        self.inner.toggle_simple_fullscreen()
    }
    fn is_simple_fullscreen(&self) -> bool {
        self.inner.is_simple_fullscreen()
    }
    #[cfg(target_os = "macos")]
    fn set_traffic_light_position(&self, position: Point<Pixels>) {
        self.inner.set_traffic_light_position(position)
    }
    #[cfg(target_os = "macos")]
    fn set_native_titlebar_visibility(&self, visible: bool) {
        self.inner.set_native_titlebar_visibility(visible)
    }
    fn show_character_palette(&self) {
        self.inner.show_character_palette()
    }
    fn titlebar_double_click(&self, is_resizable: bool, is_minimizable: bool) {
        self.inner
            .titlebar_double_click(is_resizable, is_minimizable)
    }
    fn on_move_tab_to_new_window(&self, callback: Box<dyn FnMut()>) {
        self.inner.on_move_tab_to_new_window(callback)
    }
    fn on_merge_all_windows(&self, callback: Box<dyn FnMut()>) {
        self.inner.on_merge_all_windows(callback)
    }
    fn on_select_previous_tab(&self, callback: Box<dyn FnMut()>) {
        self.inner.on_select_previous_tab(callback)
    }
    fn on_select_next_tab(&self, callback: Box<dyn FnMut()>) {
        self.inner.on_select_next_tab(callback)
    }
    fn on_toggle_tab_bar(&self, callback: Box<dyn FnMut()>) {
        self.inner.on_toggle_tab_bar(callback)
    }
    fn merge_all_windows(&self) {
        self.inner.merge_all_windows()
    }
    fn move_tab_to_new_window(&self) {
        self.inner.move_tab_to_new_window()
    }
    fn toggle_window_tab_overview(&self) {
        self.inner.toggle_window_tab_overview()
    }
    fn set_tabbing_identifier(&self, identifier: Option<String>) {
        self.inner.set_tabbing_identifier(identifier)
    }
    fn native_window_state(&self) -> Option<Vec<u8>> {
        self.inner.native_window_state()
    }
    fn restore_native_window_state(&self, state: &[u8]) {
        self.inner.restore_native_window_state(state)
    }
    #[cfg(target_os = "windows")]
    fn get_raw_handle(&self) -> windows::Win32::Foundation::HWND {
        self.inner.get_raw_handle()
    }
    fn inner_window_bounds(&self) -> WindowBounds {
        self.inner.inner_window_bounds()
    }
    fn request_decorations(&self, decorations: WindowDecorations) {
        self.inner.request_decorations(decorations)
    }
    fn show_window_menu(&self, position: Point<Pixels>) {
        self.inner.show_window_menu(position)
    }
    fn start_window_move(&self) {
        self.inner.start_window_move()
    }
    fn can_start_external_drag(&self) -> bool {
        self.inner.can_start_external_drag()
    }
    fn start_external_drag(&self, payload: &ExternalDragPayload) -> bool {
        self.inner.start_external_drag(payload)
    }
    fn start_window_resize(&self, edge: ResizeEdge) {
        self.inner.start_window_resize(edge)
    }
    fn set_exclusive_zone(&self, zone: Pixels) {
        self.inner.set_exclusive_zone(zone)
    }
    fn set_input_region(&self, region: Option<&[Bounds<Pixels>]>) {
        self.inner.set_input_region(region)
    }
    fn window_decorations(&self) -> Decorations {
        self.inner.window_decorations()
    }
    fn set_app_id(&mut self, app_id: &str) {
        self.inner.set_app_id(app_id)
    }
    fn map_window(&mut self) -> anyhow::Result<()> {
        self.inner.map_window()
    }
    fn window_controls(&self) -> WindowControls {
        self.inner.window_controls()
    }
    fn set_client_inset(&self, inset: Pixels) {
        self.inner.set_client_inset(inset)
    }
    fn set_client_corner_radii(&self, radii: Corners<Pixels>) {
        self.inner.set_client_corner_radii(radii)
    }
    fn gpu_specs(&self) -> Option<GpuSpecs> {
        self.inner.gpu_specs()
    }
    fn update_ime_position(&self, bounds: Bounds<Pixels>) {
        self.inner.update_ime_position(bounds)
    }
    fn insets(&self) -> WindowInsets {
        self.inner.insets()
    }
    fn on_insets_changed(&self, callback: Box<dyn FnMut(WindowInsets)>) {
        self.inner.on_insets_changed(callback)
    }
    fn set_back_handler(&self, callback: Box<dyn FnMut()>) {
        self.inner.set_back_handler(callback)
    }
    fn set_back_enabled(&self, enabled: bool) {
        self.inner.set_back_enabled(enabled)
    }
    fn show_soft_keyboard(&self) {
        self.inner.show_soft_keyboard()
    }
    fn hide_soft_keyboard(&self) {
        self.inner.hide_soft_keyboard()
    }
    fn text_input_state_changed(&self, change: TextInputStateChange) {
        self.inner.text_input_state_changed(change)
    }
    fn play_system_bell(&self) {
        self.inner.play_system_bell()
    }
    fn a11y_init(&self, callbacks: A11yCallbacks) {
        let kept = Arc::new(Mutex::new(callbacks));
        *self.a11y.callbacks.borrow_mut() = Some(kept.clone());
        self.inner.a11y_init(handed_on(
            kept,
            self.a11y.wrapped_adapter_active.clone(),
            self.a11y.wrapped_adapter_needs_whole.clone(),
        ));
    }
    fn a11y_tree_update(&self, tree_update: accesskit::TreeUpdate) {
        let mut held_tree = self.a11y.tree.borrow_mut();
        let held = held_tree.get_or_insert_with(|| Held::empty(&tree_update));
        let changed = held.apply(tree_update);
        let wrapped_adapter_active = self.a11y.wrapped_adapter_active.load(Ordering::SeqCst);
        let handed_on = wrapped_adapter_active.then(|| {
            let needs_whole = self
                .a11y
                .wrapped_adapter_needs_whole
                .swap(false, Ordering::SeqCst);
            match needs_whole {
                true => held.whole(),
                false => changed,
            }
        });
        drop(held_tree);
        if let Some(tree_update) = handed_on {
            self.inner.a11y_tree_update(tree_update);
        }
    }
    fn a11y_update_window_bounds(&self) {
        self.inner.a11y_update_window_bounds()
    }
    #[cfg(feature = "test-support")]
    fn render_to_image(&self, scene: &Scene) -> anyhow::Result<image::RgbaImage> {
        self.inner.render_to_image(scene)
    }
}

#[cfg(test)]
mod handed_on_tests {
    fn methods<'a>(source: &'a str, opening: &str) -> Vec<&'a str> {
        let body = source.split_once(opening).unwrap().1;
        let body = body.split_once("\n}").unwrap().0;
        let mut names = Vec::new();
        let mut behind_a_feature = false;
        for line in body.lines() {
            if line.starts_with("    #[cfg(") {
                behind_a_feature = line.contains("feature = ");
            }
            let method = line
                .strip_prefix("    fn ")
                .or_else(|| line.strip_prefix("    unsafe fn "));
            let Some(method) = method else {
                continue;
            };
            if !behind_a_feature {
                names.push(method.split('(').next().unwrap());
            }
            behind_a_feature = false;
        }
        names
    }

    #[test]
    fn every_method_gpui_asks_of_a_platform_reaches_the_wrapped_one() {
        let gpui = include_str!("../../../vendor/gpui/src/platform.rs");
        let ours = include_str!("lib.rs");
        for (asked, handed) in [
            ("pub trait Platform:", "\nimpl Platform for A11yPlatform {"),
            (
                "pub trait PlatformWindow:",
                "\nimpl PlatformWindow for A11yWindow {",
            ),
        ] {
            let handed = methods(ours, handed);
            let mut kept = methods(gpui, asked);
            kept.retain(|method| !handed.contains(method));
            assert_eq!(kept, Vec::<&str>::new(), "{asked}");
        }
    }
}

#[cfg(test)]
mod frame_tests {
    use super::*;

    #[test]
    fn a_hidden_window_owes_no_frame() {
        let a11y = WindowA11y::default();
        a11y.visibility_changed(WindowVisibility::Hidden);
        let mut told = a11y.next_frame();
        assert_eq!(told.try_recv(), Ok(Some(())));
    }

    #[test]
    fn a_shown_window_owes_its_next_presented_frame() {
        let a11y = WindowA11y::default();
        a11y.visibility_changed(WindowVisibility::Visible);
        let mut told = a11y.next_frame();
        assert_eq!(told.try_recv(), Ok(None));
        a11y.request_begins();
        a11y.drawing();
        a11y.presented();
        assert_eq!(told.try_recv(), Ok(Some(())));
    }

    #[test]
    fn a_frame_drawn_between_requests_is_told_once_it_is_shown() {
        let a11y = WindowA11y::default();
        a11y.visibility_changed(WindowVisibility::Visible);
        let mut told = a11y.next_frame();
        a11y.drawing();
        a11y.request_begins();
        assert_eq!(told.try_recv(), Ok(None));
        a11y.presented();
        assert_eq!(told.try_recv(), Ok(Some(())));
        let mut moved = a11y.next_frame();
        a11y.request_begins();
        a11y.presented();
        assert_eq!(moved.try_recv(), Ok(None));
    }

    #[test]
    fn a_picture_shown_twice_is_drawn_once_and_shown_twice() {
        let a11y = WindowA11y::default();
        a11y.drawing();
        a11y.presented();
        a11y.presented();
        assert_eq!(a11y.frames.get(), Frames { drawn: 1, shown: 2 });
    }
}

#[cfg(test)]
mod held_tests {
    use super::*;
    use accesskit::{Node, NodeId, Role, Tree, TreeUpdate};

    fn update(nodes: Vec<(NodeId, Node)>) -> TreeUpdate {
        TreeUpdate {
            nodes,
            tree: Some(Tree::new(NodeId(0))),
            tree_id: accesskit::TreeId::ROOT,
            focus: NodeId(0),
        }
    }

    fn parent(children: &[u64]) -> Node {
        let mut node = Node::new(Role::Group);
        node.set_children(children.iter().copied().map(NodeId).collect::<Vec<_>>());
        node
    }

    fn named(label: &str) -> Node {
        let mut node = Node::new(Role::Label);
        node.set_label(label);
        node
    }

    fn ids(update: &TreeUpdate) -> Vec<u64> {
        update.nodes.iter().map(|(id, _)| id.0).collect()
    }

    #[test]
    fn a_frame_hands_on_only_the_nodes_it_changed() {
        let first = update(vec![
            (NodeId(0), parent(&[1, 2])),
            (NodeId(1), named("one")),
            (NodeId(2), named("two")),
        ]);
        let mut held = Held::empty(&first);
        assert_eq!(ids(&held.apply(first)), vec![0, 1, 2]);
        let second = update(vec![
            (NodeId(0), parent(&[1, 2])),
            (NodeId(1), named("one")),
            (NodeId(2), named("deux")),
        ]);
        assert_eq!(ids(&held.apply(second)), vec![2]);
        assert_eq!(ids(&held.whole()), vec![1, 2, 0]);
    }

    #[test]
    fn a_child_its_parent_lets_go_leaves_the_held_tree() {
        let first = update(vec![
            (NodeId(0), parent(&[1, 2])),
            (NodeId(1), named("one")),
            (NodeId(2), named("two")),
        ]);
        let mut held = Held::empty(&first);
        held.apply(first);
        let second = update(vec![(NodeId(0), parent(&[1])), (NodeId(1), named("one"))]);
        assert_eq!(ids(&held.apply(second)), vec![0]);
        assert_eq!(ids(&held.whole()), vec![1, 0]);
        assert!(!held.nodes.contains_key(&NodeId(2)));
    }
}
