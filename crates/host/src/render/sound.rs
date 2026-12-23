//! The view's sound pieces (`wire::Node::Sound`): each node's file read from the network and played
//! on the app's speaker by `ducktape_av::Player`, from the frame that first places the node to the
//! frame that no longer does; a build without it says so.

use super::*;

#[derive(Default)]
pub(super) struct Sounds {
    #[cfg(feature = "av")]
    pieces: HashMap<AuthoredPath, Playing>,
    unplayed: std::collections::HashSet<AuthoredPath>,
}

#[cfg(feature = "av")]
struct Playing {
    file: wire::VideoFile,
    player: Entity<ducktape_av::Player>,
    on_state: std::rc::Rc<std::cell::Cell<Option<u32>>>,
    _state: Subscription,
    _reading: futures::channel::oneshot::Sender<()>,
}

impl Sounds {
    pub(super) fn retain(&mut self, placed: &placed::Placed) {
        let kept = |path: &AuthoredPath| placed.has(path, &placed::Opens::Sound);
        #[cfg(feature = "av")]
        self.pieces.retain(|path, _| kept(path));
        self.unplayed.retain(kept);
    }

    pub(super) fn release(&mut self) {
        #[cfg(feature = "av")]
        self.pieces.clear();
        self.unplayed.clear();
    }

    #[cfg(test)]
    pub(super) fn opened(&self) -> usize {
        #[cfg(feature = "av")]
        let playing = self.pieces.len();
        #[cfg(not(feature = "av"))]
        let playing = 0;
        playing + self.unplayed.len()
    }
}

impl ViewTree {
    pub(super) fn sound(&mut self, node: &wire::Node, cx: &mut Context<Self>) -> AnyElement {
        if self.places(node) {
            #[cfg(feature = "av")]
            self.played(node, cx);
            #[cfg(not(feature = "av"))]
            self.soundless(node, cx);
        }
        gpui_kit::Empty.into_any_element()
    }

    #[cfg_attr(feature = "av", allow(dead_code))]
    fn soundless(&mut self, node: &wire::Node, cx: &mut Context<Self>) {
        let wire::Node::Sound { on_state, .. } = node else {
            unreachable!()
        };
        let first_time = self.sounds.unplayed.insert(self.authored_path.clone());
        if let Some(handler) = on_state.filter(|_| first_time) {
            let state = wire::MediaState {
                status: wire::MediaStatus::Unsupported,
                ..Default::default()
            };
            cx.emit(wire::Event::Media { handler, state });
        }
    }

    #[cfg(feature = "av")]
    fn played(&mut self, node: &wire::Node, cx: &mut Context<Self>) {
        let wire::Node::Sound {
            file,
            paused,
            on_state,
            ..
        } = node
        else {
            unreachable!()
        };
        let path = self.authored_path.clone();
        let playing = self.sounds.pieces.get(&path);
        if playing.is_none_or(|playing| playing.file != *file) {
            self.sounds.pieces.remove(&path);
            let (_reading, stopped) = futures::channel::oneshot::channel();
            let opens = opens(self.reader.clone(), file, stopped);
            let player = cx.new(|cx| ducktape_av::Player::new(opens, *paused, cx));
            let on_state = std::rc::Rc::new(std::cell::Cell::new(*on_state));
            let heard = on_state.clone();
            let _state = cx.subscribe(&player, move |_, _, now: &ducktape_av::Heard, cx| {
                if let Some(handler) = heard.get() {
                    let state = ducktape_av::State {
                        status: now.status.clone(),
                        ..Default::default()
                    };
                    let mut state = av::told(&state, ducktape_av::Kind::Microphone, Tongue::of(cx));
                    state.at_ms = now.at_ms;
                    cx.emit(wire::Event::Media { handler, state });
                }
            });
            let playing = Playing {
                file: file.clone(),
                player,
                on_state,
                _state,
                _reading,
            };
            self.sounds.pieces.insert(path.clone(), playing);
        }
        if let Some(playing) = self.sounds.pieces.get(&path) {
            playing.on_state.set(*on_state);
            playing
                .player
                .update(cx, |player, _| player.set_paused(*paused));
        }
    }
}

#[cfg(feature = "av")]
fn opens(
    reader: Option<crate::runtime::pictures::PictureReader>,
    file: &wire::VideoFile,
    stopped: futures::channel::oneshot::Receiver<()>,
) -> ducktape_av::Opens {
    use futures::StreamExt as _;
    let ids = file.blobs.clone();
    let chunks = futures::stream::iter(ids)
        .then(move |id| {
            let read = reader
                .as_ref()
                .map(|reader| reader.read(vec![abi::BlobId::Sha256(id)]));
            async move {
                match read {
                    Some(read) => read.await,
                    None => Err(av::READS_NO_FILES.into()),
                }
            }
        })
        .take_until(stopped);
    #[cfg(not(feature = "browser"))]
    {
        let name = file.name.clone();
        Box::new(move || ducktape_av::Sound::open(&name, av::ChunksRead::of(chunks)))
    }
    #[cfg(feature = "browser")]
    Box::pin(async move {
        let mut chunks = std::pin::pin!(chunks);
        let mut bytes = Vec::new();
        while let Some(chunk) = chunks.next().await {
            bytes.extend(chunk?);
        }
        Ok(bytes)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::px;

    fn sound(blob: u8, paused: bool) -> wire::Node {
        wire::Node::Sound {
            id: wire::ElementIdWire::Name("sound".into()),
            file: wire::VideoFile {
                name: "recording.ogg".into(),
                blobs: vec![[blob; 32]],
                lengths: Vec::new(),
            },
            paused,
            on_state: Some(5),
        }
    }

    fn holder(children: Vec<wire::Node>) -> wire::Node {
        wire::Node::Container(view_wire::ContainerNode {
            id: Some(wire::ElementIdWire::Name("root".into())),
            style: crate::render::plain_style(),
            interactivity: Default::default(),
            children,
        })
    }

    #[gpui_kit::test]
    fn a_sound_the_window_cannot_play_says_so_once_and_goes_with_its_node(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        cx.update(gpui_kit::init);
        let window = cx.open_window(gpui_kit::size(px(400.), px(300.)), |_, _| {
            ViewTree::new(holder(Vec::new()))
        });
        let tree = window.root(cx).unwrap();
        let (tell, mut told) = futures::channel::mpsc::unbounded();
        cx.update(|cx| {
            cx.subscribe(&tree, move |_, event: &wire::Event, _| {
                let _ = tell.unbounded_send(event.clone());
            })
            .detach()
        });
        cx.executor().allow_parking();
        let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
        let show = |native: &mut gpui_kit::VisualTestContext, children: Vec<wire::Node>| {
            native
                .cx
                .update(|cx| tree.update(cx, |tree, cx| tree.replace(holder(children), &[], cx)));
            native.update(|window, cx| window.draw(cx).clear(cx));
            tree.read_with(native, |tree, _| tree.sounds.opened())
        };
        let mut heard = |native: &mut gpui_kit::VisualTestContext| {
            let next = futures::StreamExt::next(&mut told);
            match native.foreground_executor().block_test(next) {
                Some(wire::Event::Media { handler: 5, state }) => state.status,
                other => panic!("not the sound: {other:?}"),
            }
        };
        assert_eq!(show(&mut native, vec![sound(7, false)]), 1);
        let first = heard(&mut native);
        assert!(matches!(
            first,
            wire::MediaStatus::Failed | wire::MediaStatus::Unsupported
        ));
        assert_eq!(show(&mut native, vec![sound(7, true)]), 1, "kept");
        assert_eq!(show(&mut native, Vec::new()), 0, "gone with its node");
        assert_eq!(show(&mut native, vec![sound(7, false)]), 1);
        assert_eq!(heard(&mut native), first, "placed again, it is told again");
    }

    #[cfg(all(feature = "av", not(feature = "browser")))]
    #[gpui_kit::test]
    fn a_sound_whose_file_does_not_read_says_why_in_the_readers_language(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        cx.update(gpui_kit::init);
        cx.update(|cx| cx.set_global(ducktape_locale::Languages(vec!["ko".into()])));
        let reader = crate::runtime::pictures::PictureReader::of(|_| {
            Box::pin(futures::future::ready(Err(noded_client::words::no_node())))
        });
        let window = cx.open_window(gpui_kit::size(px(400.), px(300.)), |_, _| {
            ViewTree::new(holder(vec![sound(7, false)])).with_reader(reader)
        });
        let tree = window.root(cx).unwrap();
        let (tell, mut told) = futures::channel::mpsc::unbounded();
        cx.update(|cx| {
            cx.subscribe(&tree, move |_, event: &wire::Event, _| {
                let _ = tell.unbounded_send(event.clone());
            })
            .detach()
        });
        cx.executor().allow_parking();
        let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
        native.update(|window, cx| window.draw(cx).clear(cx));
        let next = futures::StreamExt::next(&mut told);
        let Some(wire::Event::Media { handler: 5, state }) =
            native.foreground_executor().block_test(next)
        else {
            panic!("not the sound");
        };
        assert_eq!(state.status, wire::MediaStatus::Failed);
        assert_eq!(
            state.detail,
            "이 소리를 재생할 수 없습니다: 연결된 노드가 없습니다"
        );
    }
}
