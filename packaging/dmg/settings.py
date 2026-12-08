# The Ducktape DMG's window, for dmgbuild (ops/sign-app-macos.sh): the app at left, an Applications link at right,
# and between them the arrow background.png draws, so the image opens to the usual drag-to-Applications screen.
# The caller defines `app` (the signed Ducktape.app) and `background` (background.png; its @2x sits beside it).
format = "UDZO"
files = [(defines["app"], "Ducktape.app")]
symlinks = {"Applications": "/Applications"}
background = defines["background"]
window_rect = ((200, 120), (600, 400))
default_view = "icon-view"
show_status_bar = False
show_tab_view = False
show_toolbar = False
show_pathbar = False
show_sidebar = False
icon_size = 128
icon_locations = {"Ducktape.app": (150, 190), "Applications": (450, 190)}
