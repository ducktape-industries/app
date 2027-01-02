//! The view's video pieces (`wire::Node::Video`): each node's file played by the shell's player
//! (`contract::Videos`), which reads the ranges it plays from the file's chunks on the network, from
//! the frame that first has the node to the frame that no longer does; a shell with none says so.

use super::*;

#[derive(Default)]
pub(super) struct Videos {
    #[cfg(feature = "av")]
    pieces: HashMap<AuthoredPath, Playing>,
    unplayed: HashMap<AuthoredPath, u32>,
}

#[cfg(feature = "av")]
struct Playing {
    file: wire::VideoFile,
    movie: Entity<ducktape_av::Movie>,
    on_state: std::rc::Rc<std::cell::Cell<Option<u32>>>,
    _state: Subscription,
}

#[derive(Default)]
pub(super) struct Film {
    #[cfg(feature = "av")]
    playing: Option<Playing>,
    unplayed: Option<u32>,
}

impl Videos {
    pub(super) fn retain(&mut self, placed: &placed::Placed) {
        let kept = |path: &AuthoredPath| placed.has(path, &placed::Opens::Video);
        #[cfg(feature = "av")]
        self.pieces.retain(|path, _| kept(path));
        self.unplayed.retain(|path, _| kept(path));
    }

    pub(super) fn take(&mut self, path: &AuthoredPath) -> Film {
        Film {
            #[cfg(feature = "av")]
            playing: self.pieces.remove(path),
            unplayed: self.unplayed.remove(path),
        }
    }

    pub(super) fn place(&mut self, path: &AuthoredPath, film: Film) {
        #[cfg(feature = "av")]
        if let Some(playing) = film.playing {
            self.pieces.insert(path.clone(), playing);
        }
        if let Some(handler) = film.unplayed {
            self.unplayed.insert(path.clone(), handler);
        }
    }

    /// Where the videos are that a player plays.
    pub(super) fn playing(&self) -> impl Iterator<Item = &AuthoredPath> {
        #[cfg(feature = "av")]
        let playing = self.pieces.keys();
        #[cfg(not(feature = "av"))]
        let playing = std::iter::empty();
        playing
    }

    pub(super) fn reached(&self, path: &AuthoredPath, cx: &App) -> Option<plays::Reached> {
        #[cfg(feature = "av")]
        let reached = self.pieces.get(path).map(|playing| {
            let movie = playing.movie.read(cx);
            let ducktape_av::Reached { at_ms, length_ms } = movie.reached();
            plays::Reached {
                at: std::time::Duration::from_millis(at_ms),
                lasts: std::time::Duration::from_millis(length_ms),
                goes: movie.runs(),
            }
        });
        #[cfg(not(feature = "av"))]
        let reached = None;
        let _ = (path, cx);
        reached
    }

    #[cfg(test)]
    pub(super) fn opened(&self) -> usize {
        #[cfg(feature = "av")]
        let playing = self.pieces.len();
        #[cfg(not(feature = "av"))]
        let playing = 0;
        playing + self.unplayed.len()
    }

    pub(super) fn release(&mut self) {
        #[cfg(feature = "av")]
        self.pieces.clear();
        self.unplayed.clear();
    }
}

impl ViewTree {
    pub(super) fn video(&mut self, node: &wire::Node, cx: &mut Context<Self>) -> AnyElement {
        let wire::Node::Video { id, style, .. } = node else {
            unreachable!()
        };
        let element = div()
            .refine_style(&self.style(*style))
            .id(native_id(id))
            .overflow_hidden();
        if !self.places(node) {
            return element.into_any_element();
        }
        #[cfg(feature = "av")]
        let element = element.children(self.movie(node, cx));
        #[cfg(not(feature = "av"))]
        self.unplayed(node, cx);
        element.into_any_element()
    }

    fn unplayed(&mut self, node: &wire::Node, cx: &mut Context<Self>) {
        let wire::Node::Video { on_state, .. } = node else {
            unreachable!()
        };
        let Some(handler) = *on_state else {
            self.videos.unplayed.remove(&self.authored_path);
            return;
        };
        let was = self
            .videos
            .unplayed
            .insert(self.authored_path.clone(), handler);
        if was != Some(handler) {
            let state = wire::MediaState {
                status: wire::MediaStatus::Unsupported,
                ..Default::default()
            };
            cx.emit(wire::Event::Media { handler, state });
        }
    }

    #[cfg(feature = "av")]
    fn movie(
        &mut self,
        node: &wire::Node,
        cx: &mut Context<Self>,
    ) -> Option<Entity<ducktape_av::Movie>> {
        let wire::Node::Video {
            file,
            object_fit,
            paused,
            on_state,
            ..
        } = node
        else {
            unreachable!()
        };
        let Some(videos) = crate::contract::os().videos() else {
            self.unplayed(node, cx);
            return None;
        };
        let path = self.authored_path.clone();
        let fit = || super::pictures::primitive_object_fit(*object_fit);
        let again = self
            .videos
            .pieces
            .get(&path)
            .is_none_or(|playing| playing.file != *file);
        if again {
            self.videos.pieces.remove(&path);
            let chunks = Chunks {
                reader: self.supplies.reader.clone(),
                starts: file.starts(),
                length: file.length(),
                ids: (file.blobs.iter().copied())
                    .map(abi::BlobId::Sha256)
                    .collect(),
            };
            let (paused, opened) = (*paused, fit());
            let movie = videos.open(&file.name, std::sync::Arc::new(chunks), paused, opened, cx);
            let on_state = std::rc::Rc::new(std::cell::Cell::new(*on_state));
            let heard = on_state.clone();
            let _state = cx.subscribe(&movie, move |this, _, now: &ducktape_av::Watched, cx| {
                this.touch_followers(cx);
                if let Some(handler) = heard.get() {
                    tell(handler, now, cx);
                }
            });
            let playing = Playing {
                file: file.clone(),
                movie,
                on_state,
                _state,
            };
            self.videos.pieces.insert(path.clone(), playing);
        }
        let playing = self.videos.pieces.get_mut(&path)?;
        let changed = playing.on_state.replace(*on_state) != *on_state;
        let movie = playing.movie.clone();
        let asked = self.plays.take(&path);
        let mut seeks = asked.into_iter().filter_map(|command| match command {
            wire::PlayCommand::GoTo { at_ms } => Some(at_ms),
            wire::PlayCommand::Hold | wire::PlayCommand::GoOn => None,
        });
        let listener = on_state.filter(|_| changed);
        let last = listener.map(|_| movie.read(cx).reported());
        movie.update(cx, |movie, cx| {
            movie.set_playback(*paused, seeks.next(), cx);
            for at_ms in seeks {
                movie.go_to(at_ms, cx);
            }
            movie.set_fit(fit(), cx);
        });
        let unchanged = last.filter(|last| &movie.read(cx).reported() == last);
        if let Some((handler, last)) = listener.zip(unchanged) {
            tell(handler, &last, cx);
        }
        Some(movie)
    }
}

#[cfg(feature = "av")]
fn tell(handler: u32, now: &ducktape_av::Watched, cx: &mut Context<ViewTree>) {
    let t = ducktape_locale::Tongue::of(cx);
    let mut state = super::av::told(&now.state, ducktape_av::Kind::Camera, t);
    state.at_ms = now.reached.at_ms;
    state.length_ms = now.reached.length_ms;
    cx.emit(wire::Event::Media { handler, state });
}

#[cfg(feature = "av")]
struct Chunks {
    reader: Option<crate::runtime::pictures::PictureReader>,
    ids: Vec<abi::BlobId>,
    starts: Vec<u64>,
    length: Option<u64>,
}

#[cfg(feature = "av")]
impl ducktape_av::MovieBytes for Chunks {
    fn length(&self, answer: Box<dyn FnOnce(Result<u64, ducktape_locale::Phrase>) + Send>) {
        let Some(reader) = &self.reader else {
            return answer(Err(super::av::READS_NO_FILES));
        };
        if let Some(length) = self.length {
            return answer(Ok(length));
        }
        let (Some(last), Some(before)) = (self.ids.last(), self.starts.last().copied()) else {
            return answer(Ok(0));
        };
        let read = reader.read(vec![*last]);
        rt::task::spawn(async move { answer(read.await.map(|body| before + body.len() as u64)) });
    }

    fn read(
        &self,
        offset: u64,
        len: u64,
        mut piece: ducktape_av::MoviePiece,
        end: ducktape_av::MovieEnd,
    ) -> Box<dyn Send> {
        let Some(reader) = &self.reader else {
            end(Err(super::av::READS_NO_FILES));
            return Box::new(());
        };
        let stop = offset.saturating_add(len);
        let holding = |byte: u64| {
            let after = self.starts.partition_point(|start| *start <= byte);
            after.saturating_sub(1)
        };
        let first = holding(offset);
        let last = holding(stop.saturating_sub(1)).max(first);
        let ids = (self.ids.iter().copied())
            .skip(first)
            .take(last - first + 1)
            .collect();
        let mut at = self.starts.get(first).copied().unwrap_or(0);
        let each = Box::new(move |body: Vec<u8>| {
            let size = body.len() as u64;
            let from = offset.saturating_sub(at).min(size) as usize;
            let to = stop.saturating_sub(at).min(size) as usize;
            if from < to {
                piece(&body[from..to]);
            }
            at += size;
        });
        Box::new(reader.stream(ids, each, end))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn video() -> wire::Node {
        wire::Node::Video {
            id: wire::ElementIdWire::Name("video".into()),
            style: crate::render::plain_style(),
            file: wire::VideoFile {
                name: "IMG_1369.mov".into(),
                blobs: vec![[7; 32]],
                lengths: vec![1],
            },
            object_fit: wire::ImageObjectFit::Contain,
            paused: false,
            on_state: Some(5),
            revision: 0,
            commands: Vec::new(),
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

    #[cfg(feature = "av")]
    #[gpui_kit::test]
    fn a_film_taken_to_another_place_goes_on_there_and_is_opened_once(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        cx.update(gpui_kit::init);
        let videos = crate::contract::testing::videos_for_test();
        let sent_to = |number, at_ms| {
            let mut film = video();
            let wire::Node::Video {
                revision, commands, ..
            } = &mut film
            else {
                unreachable!()
            };
            (*revision, *commands) = (number, vec![wire::PlayCommand::GoTo { at_ms }]);
            film
        };
        let over_all = |film| {
            let mut whole = holder(vec![film]);
            if let wire::Node::Container(whole) = &mut whole {
                whole.id = Some(wire::ElementIdWire::Name("whole".into()));
            }
            holder(vec![whole])
        };
        let window = cx.open_window(
            gpui_kit::size(gpui_kit::px(400.), gpui_kit::px(300.)),
            |_, _| ViewTree::new(holder(vec![video()])),
        );
        let tree = window.root(cx).unwrap();
        let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
        native.update(|window, cx| window.draw(cx).clear(cx));
        assert_eq!(videos.opened(), 1);
        let path = |names: &[&str]| -> AuthoredPath {
            let names = names.iter();
            names
                .map(|name| wire::ElementIdWire::Name((*name).into()))
                .collect()
        };
        let line = path(&["root", "video"]);
        let whole = path(&["root", "whole", "video"]);
        let goto = |at_ms| wire::PlayCommand::GoTo { at_ms };
        for (shown, at, expected) in [
            (over_all(video()), &whole, vec![]),
            (holder(vec![sent_to(1, 4_000)]), &line, vec![goto(4_000)]),
            (over_all(sent_to(1, 4_000)), &whole, vec![]),
            (holder(vec![sent_to(2, 5_000)]), &line, vec![goto(5_000)]),
        ] {
            native.cx.update(|cx| {
                tree.update(cx, |tree, cx| {
                    tree.replace(shown, &[], cx);
                    assert_eq!(tree.plays.take(at), expected);
                })
            });
            native.update(|window, cx| window.draw(cx).clear(cx));
            assert_eq!(videos.opened(), 1);
        }
        native.cx.update(|cx| {
            tree.update(cx, |tree, cx| {
                tree.replace(holder(vec![sent_to(3, 600)]), &[], cx);
                tree.replace(over_all(sent_to(4, 900)), &[], cx);
                assert_eq!(tree.plays.take(&whole), [goto(600), goto(900)]);
                tree.replace(holder(vec![sent_to(5, 1_000)]), &[], cx);
            })
        });
        let mut another = video();
        if let wire::Node::Video { file, .. } = &mut another {
            file.blobs = vec![[8; 32]];
        }
        native.cx.update(|cx| {
            tree.update(cx, |tree, cx| {
                tree.replace(over_all(another), &[], cx);
                assert!(tree.plays.take(&whole).is_empty());
            })
        });
        native.update(|window, cx| window.draw(cx).clear(cx));
        assert_eq!(videos.opened(), 2, "another file is another film");
    }

    #[gpui_kit::test]
    fn a_host_that_plays_no_video_says_so_once_each_time_one_is_placed(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        use gpui_kit::px;
        cx.update(gpui_kit::init);
        let window = cx.open_window(gpui_kit::size(px(400.), px(300.)), |_, _| {
            ViewTree::new(holder(Vec::new()))
        });
        let tree = window.root(cx).unwrap();
        let heard = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let into = heard.clone();
        cx.update(|cx| {
            cx.subscribe(&tree, move |_, event: &wire::Event, _| {
                into.borrow_mut().push(event.clone())
            })
            .detach()
        });
        let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
        native.update(|window, cx| window.draw(cx).clear(cx));
        native.run_until_parked();
        let mut show = |children: Vec<wire::Node>| {
            native
                .cx
                .update(|cx| tree.update(cx, |tree, cx| tree.replace(holder(children), &[], cx)));
            native.update(|window, cx| window.draw(cx).clear(cx));
            native.run_until_parked();
        };
        let unsupported = |who| {
            heard
                .borrow()
                .iter()
                .filter(|event| {
                    matches!(
                        event,
                        wire::Event::Media {
                            handler,
                            state: wire::MediaState {
                                status: wire::MediaStatus::Unsupported,
                                ..
                            },
                        } if *handler == who
                    )
                })
                .count()
        };
        show(vec![video()]);
        assert_eq!(unsupported(5), 1, "the first frame with it is told");
        show(vec![video()]);
        assert_eq!(unsupported(5), 1, "a frame that keeps it is not told again");
        let mut held = video();
        if let wire::Node::Video {
            on_state, paused, ..
        } = &mut held
        {
            *on_state = Some(7);
            *paused = true;
        }
        show(vec![held.clone()]);
        show(vec![held]);
        assert_eq!(
            unsupported(7),
            1,
            "the new listener learns of the refusal once"
        );
        show(Vec::new());
        show(vec![video()]);
        assert_eq!(unsupported(5), 2, "placed again, it is told again");
    }
}
