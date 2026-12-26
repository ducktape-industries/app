//! Which panes a window holds, what is in each and where it stands
//! (`layout`): a plain value with no GPUI entity in it. Each window's
//! `Desk` keeps one and moves it; the windows, the notices, reaching a
//! node and signing in are `shell::entities`.

pub(crate) mod layout;
