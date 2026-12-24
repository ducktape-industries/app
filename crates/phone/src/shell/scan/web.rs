//! A browser's page is at its node's address already: nothing here reads an invite, and the join shows no scan.

use super::Root;
use gpui_kit::{Context, Window};

pub(super) fn open(_: &mut Root, _: &mut Window, _: &mut Context<Root>) {}
