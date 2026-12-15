//! The redraw contract for a test seat answering missing-row requests.
use super::*;

#[derive(Default)]
pub(super) struct ListRequests(std::collections::HashMap<u32, wire::ListRequest>);

impl ListRequests {
    pub(super) fn from_tick(view: &View) -> Self {
        let mut requests = Self::default();
        for event in view.ticked_with.last().into_iter().flatten() {
            if let wire::Event::ListRequest { handler, request } = event {
                requests.0.insert(*handler, *request);
            }
        }
        requests
    }

    pub(super) fn check_redraw(&self, program: &str, root: &wire::Node) {
        if self.0.is_empty() {
            return;
        }
        crate::render::walk_authored_paths(root, None, &mut Vec::new(), &mut |node, _| {
            let wire::Node::List {
                path,
                request_handler,
                item_count,
                range_start,
                children,
                ..
            } = node
            else {
                return;
            };
            let Some(request) = self.0.get(request_handler) else {
                return;
            };
            let needed = request.start..request.end.min(*item_count);
            let sent = *range_start..range_start.saturating_add(children.len());
            let covered = sent.start <= needed.start && needed.end <= sent.end;
            assert!(
                needed.is_empty() || covered,
                "layout stalled: {program} redrew list {path:?} with rows {sent:?} \
                 instead of answering ListRequest {needed:?} or returning unchanged"
            );
        });
    }
}
