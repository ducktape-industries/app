# gpui-pre-mobile

The Android host uses `wrap_platform` to let the app wrap `AndroidPlatform` before it builds the application. The accessibility adapter takes the same AccessKit types as the app through `accesskit_android`.

The mobile crate and its example use the app's GPUI pins. Mobile shares `vendor/gpui-wgpu` with the desktop instead of carrying another renderer: both need the offscreen API and the desktop also needs color emoji and dmabuf imports.

The phone takes this crate without default features for Android. On iOS it uses `vendor/gpui-ios` instead.
