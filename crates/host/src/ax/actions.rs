//! What the AX door does to a window: reveal a private node's text, send
//! keys and drags through the window's own dispatch, list the shortcuts
//! focus can reach, read a window's tree, and perform an AccessKit action
//! on a node by id.

use super::*;

pub(super) fn reveal(name: &str, window: &Window, a11y: &WindowA11y, id: &str) -> Reply {
    let tree = a11y.tree();
    let shown = snapshot(name, tree.as_ref(), window, false);
    let Some(found) = shown.iter().find(|node| node.id == id) else {
        return Reply::new(
            404,
            json!({ "error": "no such node", "nearest": nearest(id, &shown) }),
        );
    };
    let node = tree
        .as_ref()
        .and_then(|update| update.nodes.iter().find(|(node, _)| *node == found.node))
        .map(|(_, node)| node);
    match node {
        Some(node) if node.role() == Role::PasswordInput => Reply::new(
            403,
            json!({ "error": "a secure input is never shown on screen" }),
        ),
        Some(node) if node.class_name() == Some(crate::a11y::AX_PRIVATE) => Reply::ok(json!({
            "id": id,
            "role": found.role,
            "name": node.label().unwrap_or_default(),
            "value": node.value(),
        })),
        _ => Reply::new(400, json!({ "error": "not private: the tree shows it" })),
    }
}

pub(super) fn press_keys(
    window: &mut Window,
    cx: &mut App,
    keys: &str,
    text: &str,
) -> Result<(), String> {
    let os = crate::render::key_os();
    let strokes = keys
        .split_whitespace()
        .map(|key| gpui_kit::Keystroke::parse_with_os(key, os).map_err(|error| error.to_string()))
        .collect::<Result<Vec<_>, _>>()?;
    for stroke in strokes {
        window.dispatch_keystroke(stroke.clone(), cx);
        window.dispatch_event(
            gpui_kit::PlatformInput::KeyUp(gpui_kit::KeyUpEvent { keystroke: stroke }),
            cx,
        );
    }
    type_text(window, cx, text);
    Ok(())
}

pub(super) fn drag_by_id(
    name: &str,
    window: &mut Window,
    cx: &mut App,
    a11y: Option<&WindowA11y>,
    drag: &Drag,
) -> Reply {
    let steps = match drag.checked() {
        Ok(steps) => steps,
        Err(reply) => return reply,
    };
    let origin = match &drag.id {
        Some(id) => {
            let tree = a11y.and_then(WindowA11y::tree);
            let bounds = snapshot(name, tree.as_ref(), window, true)
                .into_iter()
                .find(|node| node.id == *id)
                .and_then(|node| node.bounds);
            let Some([x, y, ..]) = bounds else {
                return Reply::new(404, json!({ "error": "no such node" }));
            };
            [x as f32, y as f32]
        }
        None => [0., 0.],
    };
    let from = [drag.from[0] + origin[0], drag.from[1] + origin[1]];
    let to = [drag.to[0] + origin[0], drag.to[1] + origin[1]];
    drag_pointer(window, cx, from, to, steps);
    Reply::ok(json!({ "from": from, "to": to, "steps": steps }))
}

fn drag_pointer(window: &mut Window, cx: &mut App, from: [f32; 2], to: [f32; 2], steps: u32) {
    use gpui_kit::{MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, PlatformInput};
    let at = |[x, y]: [f32; 2]| gpui_kit::point(gpui_kit::px(x), gpui_kit::px(y));
    window.dispatch_event(
        PlatformInput::MouseDown(MouseDownEvent {
            position: at(from),
            button: MouseButton::Left,
            modifiers: Default::default(),
            click_count: 1,
            first_mouse: false,
        }),
        cx,
    );
    for step in 1..=steps {
        let position = if step == steps {
            to
        } else {
            let t = step as f32 / steps as f32;
            [
                from[0] + (to[0] - from[0]) * t,
                from[1] + (to[1] - from[1]) * t,
            ]
        };
        window.dispatch_event(
            PlatformInput::MouseMove(MouseMoveEvent {
                position: at(position),
                pressed_button: Some(MouseButton::Left),
                modifiers: Default::default(),
            }),
            cx,
        );
    }
    window.dispatch_event(
        PlatformInput::MouseUp(MouseUpEvent {
            position: at(to),
            button: MouseButton::Left,
            modifiers: Default::default(),
            click_count: 1,
        }),
        cx,
    );
}

#[derive(Debug, Serialize, PartialEq)]
pub(super) struct Shortcut {
    keys: String,
    action: String,
}

pub(super) fn shortcuts(window: &Window, cx: &App) -> Vec<Shortcut> {
    let focus = window.focused(cx);
    let os = crate::render::key_os();
    let mut out: Vec<Shortcut> = Vec::new();
    for action in window.available_actions(cx) {
        let bindings = match &focus {
            Some(focus) => window.bindings_for_action_in(&*action, focus),
            None => window.bindings_for_action(&*action),
        };
        for binding in bindings {
            let keys = binding
                .keystrokes()
                .iter()
                .map(|key| key.unparse(os))
                .collect::<Vec<_>>()
                .join(" ");
            let shortcut = Shortcut {
                keys,
                action: action.name().to_owned(),
            };
            if !out.contains(&shortcut) {
                out.push(shortcut);
            }
        }
    }
    out
}

pub(super) async fn read(
    door: &super::Door<'_>,
    filter: &Filter,
    bounds: bool,
    until: Option<std::time::Instant>,
    seen: &mut Seen,
    cx: &mut AsyncApp,
) -> Vec<AxNode> {
    let reached: Vec<super::Reached> = cx
        .update(|cx| (door.windows)(cx))
        .into_iter()
        .filter(|(name, _, _)| filter.window.as_deref().is_none_or(|want| want == name))
        .filter_map(|(name, _, handle)| Some((name, handle, (door.reach)(handle)?)))
        .collect();
    super::presented(&reached, door, until, cx).await;
    let mut out = Vec::new();
    for (name, handle, a11y) in &reached {
        let nodes = handle.update(cx, |_, window, _| current(name, window, a11y, bounds, seen));
        out.extend(nodes.unwrap_or_default());
    }
    out.retain(|node| filter.keeps(&node.scope));
    out
}

pub(super) fn current(
    name: &str,
    window: &Window,
    a11y: &WindowA11y,
    bounds: bool,
    seen: &mut Seen,
) -> Vec<AxNode> {
    let Some(tree) = a11y.tree() else {
        return Vec::new();
    };
    seen.saw(name, &tree);
    snapshot(name, Some(&tree), window, bounds)
}

#[cfg(test)]
pub(super) fn drawn(
    name: &str,
    window: &mut Window,
    cx: &mut App,
    a11y: &WindowA11y,
    bounds: bool,
    seen: &mut Seen,
) -> Vec<AxNode> {
    if !window.is_a11y_active() {
        a11y.activate();
        window.refresh();
    }
    window.draw(cx).clear(cx);
    current(name, window, a11y, bounds, seen)
}

pub(super) fn perform(a11y: &WindowA11y, node: NodeId, action: &str, value: &str) -> bool {
    let request = |action, data| ActionRequest {
        action,
        target_tree: TreeId::ROOT,
        target_node: node,
        data,
    };
    match action {
        "set_value" => {
            let value = Some(ActionData::Value(value.into()));
            a11y.act(request(Action::Focus, None)) && a11y.act(request(Action::SetValue, value))
        }
        "type" => a11y.act(request(Action::Focus, None)),
        word => super::tree::ACTIONS
            .iter()
            .find(|(_, w)| *w == word)
            .is_some_and(|(action, _)| a11y.act(request(*action, None))),
    }
}

pub(super) fn type_text(window: &mut Window, cx: &mut App, text: &str) {
    for ch in text.chars() {
        let (key, text) = match ch {
            '\n' => ("enter".to_owned(), None),
            '\t' => ("tab".to_owned(), None),
            ' ' => ("space".to_owned(), Some(" ".to_owned())),
            ch => (ch.to_string(), Some(ch.to_string())),
        };
        window.dispatch_keystroke(
            gpui_kit::Keystroke {
                modifiers: Default::default(),
                key,
                key_char: text,
            },
            cx,
        );
    }
}

#[cfg(test)]
mod tests;
