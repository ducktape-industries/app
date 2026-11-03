# gpui-pre-wgpu, ducktape's

gpui-pre-wgpu as the gpui-pre fork carried it (moved here from duck://duckpond-725bcad1/forge/gpui-pre vendor/gpui-pre-wgpu at cc1441fd, J-857), for vendor/gpui-mobile: its headless renderer is behind an `offscreen` feature instead of `test-support` / `bench-support`, a constructor takes the wgpu instance (iOS needs Metal), and methods release its render target and clear its sprite atlas between captures.
