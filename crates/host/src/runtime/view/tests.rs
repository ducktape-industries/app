use super::*;
use ducktape_locale::Tongue;
use noded_client::words::own;

/// The held tree passed sanitize when it arrived: an `unchanged` frame
/// takes it as it is, without another walk. Seen through a held tree no
/// frame could have brought (nested past the depth bound), which a walk
/// would cut.
#[test]
fn an_unchanged_frame_takes_the_held_tree_without_walking_it() {
    let oversized = (0..wire::MAX_DEPTH + 2).fold(wire::Node::empty(), |child, _| {
        wire::Node::Container(view_wire::ContainerNode {
            id: None,
            style: crate::render::plain_style(),
            interactivity: Default::default(),
            children: vec![child],
        })
    });
    let mut view = scripted_view();
    view.tree.put(oversized.clone());
    let unchanged = wire::Frame {
        unchanged: true,
        ..Default::default()
    };
    answer(&mut view, &unchanged);
    assert_eq!(view.fault, None);
    assert_eq!(view.root(), Some(&oversized), "the held tree, unwalked");
}

/// A view in WAT whose every tick answers the frame [`draw`] last wrote
/// into its memory: the test plays the view one frame at a time.
fn scripted_view() -> View {
    scripted_view_of("scripted")
}

fn scripted_view_of(program: &'static str) -> View {
    let module = crate::runtime::view::prepared_for_test(
        r#"(module
            (memory (export "memory") 40)
            (func (export "alloc") (param i32) (result i32) i32.const 64)
            (func (export "init"))
            (func (export "tick") (param i32 i32) (result i64) (i64.load (i32.const 8)))
            (func (export "snapshot") (result i64) unreachable)
            (func (export "restore") (param i32 i32) (result i64) unreachable))"#,
    );
    View::instantiate(
        &own_network(),
        program,
        crate::contract::runner(),
        module,
        program,
    )
    .unwrap()
}

#[test]
fn a_vm_dump_keeps_the_trap_stack_without_guest_memory() {
    let mut view = wat_view("unreachable", "unreachable", None);
    let secret = b"private-session-value";
    view.memory_mut_for_test()[1024..1024 + secret.len()].copy_from_slice(secret);
    view.init("wat").unwrap();
    view.tick();
    let fault = view
        .fault
        .as_ref()
        .map(ViewFault::words)
        .expect("tick traps");
    let failure = view.failure(own(fault));
    let Failure::Trapped(stopped) = failure else {
        panic!("a trap reports its VM diagnostics");
    };
    assert!(matches!(&stopped.stop, ScreenStop::Trace(Some(trace)) if trace.trap == "unreachable"));
    assert!(stopped.vm_dump.contains("Runner: Wasmtime"));
    assert!(stopped.vm_dump.contains("View SHA256:"));
    assert!(stopped.vm_dump.contains("wasm function"));
    assert!(stopped.vm_dump.contains("module offset Some("));
    assert!(
        !stopped
            .vm_dump
            .contains(std::str::from_utf8(secret).unwrap())
    );
}

#[test]
fn a_refused_drawing_reports_only_the_reason_and_child_indices() {
    use crate::crash::{Ran, of_a_screen};

    const PRIVATE_ID: &str = "row-with-someone-elses-words";
    let container = |id, children| {
        wire::Node::Container(wire::ContainerNode {
            id,
            children,
            style: crate::render::plain_style(),
            interactivity: None,
        })
    };
    let row = || container(Some(wire::ElementIdWire::Name(PRIVATE_ID.into())), vec![]);
    let root = container(
        None,
        vec![
            wire::Node::Space,
            wire::Node::Space,
            container(None, vec![row(), row()]),
        ],
    );
    let mut view = scripted_view();
    answer(
        &mut view,
        &crate::render::sent(wire::Frame {
            root: Some(root),
            ..Default::default()
        }),
    );
    let fault = view.fault.as_ref().expect("the drawing stops the view");
    assert!(fault.words().contains(PRIVATE_ID));
    let Failure::Trapped(stopped) = view.failure(own(fault)) else {
        panic!("the stopped view has a report");
    };
    let app = "4f1d0c6b2a9e8d7c5b3a190f8e6d4c2b0a917f35";
    let commit = "9c2e7a1b4d6f8035e1c9a7b5d3f10e2c4a6b8d70";
    let ran = Ran {
        program: "acme/orders",
        commit,
        code: abi::BlobId::Sha256([0x5e; 32]),
    };
    let report = of_a_screen(app, ran, &stopped.stop);
    let fields: serde_json::Value = serde_json::from_str(&report).unwrap();
    assert_eq!(
        fields,
        serde_json::json!({
            "app": app,
            "on": std::env::consts::OS,
            "program": "acme/orders",
            "commit": commit,
            "code": "5e".repeat(32),
            "trap": "frame_refused",
            "refusal": { "reason": "duplicate_id", "at": [2, 1] },
        })
    );
}

/// One tick of `view`, answering with a frame whose tree is `children`.
fn draw(view: &mut View, children: Vec<wire::Node>) {
    answer(
        view,
        &crate::render::sent(wire::Frame {
            root: Some(wire::Node::Container(view_wire::ContainerNode {
                id: None,
                style: crate::render::plain_style(),
                interactivity: Default::default(),
                children,
            })),
            ..Default::default()
        }),
    );
    assert_eq!(view.fault, None);
}

/// One tick of `view`, answering with `frame` as it stands.
fn answer(view: &mut View, frame: &wire::Frame) {
    answer_bytes(view, &wire::encode(frame));
}

/// One tick of `view`, answering with `frame`'s bytes as they stand.
fn answer_bytes(view: &mut View, frame: &[u8]) {
    let memory = view.memory_mut_for_test();
    let at = memory.len() - frame.len();
    memory[at..].copy_from_slice(frame);
    let answer = wire::abi::pack(at as u32, frame.len() as u32);
    memory[8..16].copy_from_slice(&answer.to_le_bytes());
    view.tick();
}

#[test]
fn a_tick_is_counted_to_its_program_with_the_counters_off() {
    let _off = crate::perf::off_for_test();
    let mut view = scripted_view_of("spent-ticks");
    draw(&mut view, Vec::new());
    let first = view.fuel_used();
    draw(&mut view, Vec::new());
    let spent = crate::spent::by_program()["spent-ticks"];
    assert_eq!((spent.ticks, spent.fuel), (2, first + view.fuel_used()));
    assert!(!spent.ticking.is_zero());
}

/// The host holds the style table of the tree it holds: a whole frame's
/// entries are the table, a patch frame's join it, and the next whole
/// frame's replace it. A node naming a style the table does not hold ends
/// the view; the host never draws it with a style of its own choosing.
#[test]
fn the_host_holds_a_trees_styles_and_refuses_a_style_it_does_not_hold() {
    use view_wire::gpui::Styled as _;
    let boxed = |style: u32| {
        wire::Node::Container(view_wire::ContainerNode {
            id: None,
            style: wire::StyleId(style),
            interactivity: Default::default(),
            children: Vec::new(),
        })
    };
    let wide = wire::Style::new(&view_wire::gpui::StyleRefinement::default().w_full());
    let tall = wire::Style::new(&view_wire::gpui::StyleRefinement::default().h_full());
    let whole = |style: u32| wire::Frame {
        root: Some(boxed(style)),
        styles: vec![wide.clone()],
        ..Default::default()
    };
    let mut view = scripted_view();
    answer(&mut view, &whole(0));
    assert_eq!((view.fault.is_none(), view.styles.len()), (true, 1));

    let patch = wire::Frame {
        patches: vec![wire::Patch::Replace {
            path: Vec::new(),
            node: boxed(1),
        }],
        styles: vec![tall],
        ..Default::default()
    };
    answer(&mut view, &patch);
    assert_eq!((view.fault.is_none(), view.styles.len()), (true, 2));
    assert_eq!(view.root(), Some(&boxed(1)));
    assert_eq!(
        view.styles[wire::StyleId(1)].size.height,
        view_wire::gpui::StyleRefinement::default()
            .h_full()
            .size
            .height,
        "the patch's node names the entry the patch brought"
    );

    answer(&mut view, &whole(0));
    assert_eq!(
        (view.fault.is_none(), view.styles.len()),
        (true, 1),
        "a whole frame's table is the table"
    );

    // the id the patch's entry had, in a table that no longer holds it
    answer(&mut view, &whole(1));
    assert_eq!(
        view.fault.as_ref().map(ViewFault::words),
        Some("Container at []: a node names a style its table does not hold")
    );
    assert_eq!(view.root(), Some(&boxed(0)), "the refused tree is not held");
}

/// The Sheet `id` holding `child`, opened at `detents`.
fn sheet(id: &str, detents: Vec<f32>, child: wire::Node) -> wire::Node {
    wire::Node::Sheet {
        id: wire::ElementIdWire::Name(id.into()),
        label: Some("Actions".into()),
        style: crate::render::plain_style(),
        detents,
        on_dismiss: Some(1),
        child: Box::new(child),
        docks_below: None,
    }
}

/// A container whose `on_back` is `handler`.
fn backed(handler: u32, children: Vec<wire::Node>) -> wire::Node {
    wire::Node::Container(view_wire::ContainerNode {
        id: None,
        style: crate::render::plain_style(),
        interactivity: Some(Box::new(wire::Interactivity {
            on_back: Some(handler),
            ..Default::default()
        })),
        children,
    })
}

/// The phone wire's shapes, as a view may break them: one sheet layer per
/// frame, its detents fractions of the body ascending, `on_back` on the
/// root alone. A whole tree that breaks one is refused and ends the view; a
/// patch that would make one is refused, the tree shown stays, and the view
/// is asked for a whole tree.
#[test]
fn a_hostile_sheet_or_back_is_refused() {
    let empty = || wire::Node::empty();
    let refused = |root: wire::Node| {
        let mut view = scripted_view();
        answer(
            &mut view,
            &crate::render::sent(wire::Frame {
                root: Some(root),
                ..Default::default()
            }),
        );
        view.fault.as_ref().map(|fault| fault.words.clone())
    };
    let holds = |children| backed(2, vec![sheet("s1", vec![0.6, 1.], children)]);
    assert_eq!(
        refused(holds(empty())),
        None,
        "a root with Back and one sheet"
    );
    for (root, why) in [
        (
            backed(
                2,
                vec![sheet("s2", vec![0.6], sheet("s3", vec![1.], empty()))],
            ),
            "a sheet inside a sheet",
        ),
        (
            backed(
                2,
                vec![
                    sheet("s4", vec![0.6], empty()),
                    sheet("s5", vec![1.], empty()),
                ],
            ),
            "a second sheet in one frame",
        ),
        (
            backed(2, vec![sheet("s6", vec![1., 0.6], empty())]),
            "sheet detents ascend",
        ),
        (
            backed(2, vec![sheet("s7", vec![0.], empty())]),
            "a sheet detent is a fraction of the body",
        ),
        (
            backed(2, vec![sheet("s8", vec![1.5], empty())]),
            "a sheet detent is a fraction of the body",
        ),
        (
            backed(2, vec![sheet("s0", vec![0.5; 9], empty())]),
            "a sheet has at most eight detents",
        ),
        (
            backed(2, vec![backed(3, Vec::new())]),
            "on_back below the root",
        ),
    ] {
        let fault = refused(root).unwrap_or_else(|| panic!("{why}: taken"));
        assert!(fault.contains(why), "{why}: {fault}");
    }

    // the same, brought as a patch onto a tree the host already holds
    let mut view = scripted_view();
    draw(&mut view, vec![sheet("s9", vec![0.6], empty())]);
    let shown = view.root().cloned();
    view.pending.clear();
    answer(
        &mut view,
        &crate::render::sent(wire::Frame {
            patches: vec![wire::Patch::Insert {
                path: Vec::new(),
                index: 1,
                node: sheet("s10", vec![1.], empty()),
            }],
            ..Default::default()
        }),
    );
    assert_eq!(view.fault, None);
    assert_eq!(
        view.root().cloned(),
        shown,
        "a second sheet by a patch is refused"
    );
    assert_eq!(view.pending, [wire::Event::Resync]);
}

/// An Image under `hash`, bringing `bytes` of picture or naming it alone.
fn image(hash: u64, bytes: Option<usize>) -> wire::Node {
    wire::Node::Image {
        id: None,
        hash,
        data: bytes.map(|len| wire::ImageData::Encoded(vec![hash as u8; len])),
        label: None,
        image_style: wire::ImageStyle {
            grayscale: false,
            object_fit: wire::ImageObjectFit::Contain,
        },
        loading: false,
        fallback: false,
        state_children: Vec::new(),
        style: crate::render::plain_style(),
        interactivity: Default::default(),
        plays: None,
    }
}

/// The picture bytes a tree carries in its own nodes.
fn inline_picture_bytes(mut root: wire::Node) -> usize {
    let mut bytes = 0;
    root.for_each_mut(&mut |node| match node {
        wire::Node::Image {
            data: Some(data), ..
        } => bytes += data.byte_len(),
        wire::Node::Svg {
            source: wire::SvgSource::Data {
                bytes: Some(data), ..
            },
            ..
        } => bytes += data.len(),
        _ => {}
    });
    bytes
}

/// One 1 MiB picture named by 8,000 nodes is held once: the tree the seat
/// hands its renderer names it by hash, and the bytes behind the hash are
/// the store's one copy, not one per node (8 GiB).
#[test]
fn a_picture_named_by_every_node_is_held_once() {
    const PICTURE: usize = 1 << 20;
    let mut view = scripted_view();
    draw(&mut view, vec![image(1, Some(PICTURE))]);
    draw(&mut view, (0..8_000).map(|_| image(1, None)).collect());
    let (tree, held) = view.drawn();
    let root = tree.held.root().clone();
    assert_eq!(root.count(), 8_001);
    assert_eq!(
        inline_picture_bytes(root),
        0,
        "the tree drawn names the picture by hash alone"
    );
    assert_eq!(held.raster.len(), 1);
    assert_eq!(view.pictures.bytes(), PICTURE as u64);
    assert!(
        Arc::ptr_eq(&held, &view.pictures.held()),
        "the renderer reads the store's own bytes"
    );
}

/// A view drawing a fresh 1 MiB picture on every tick holds no more than
/// the seat's budget. Past it the pictures its tree no longer names go,
/// and the view is told to resync: it forgets what it sent, so a picture
/// it draws again comes with its bytes and is held again.
#[test]
fn a_view_drawing_a_fresh_picture_every_tick_stays_in_its_budget() {
    use crate::runtime::pictures::charge;
    const PICTURE: usize = 1 << 20;
    let budget = crate::backend::memory_bounds().picture_bytes;
    let fitting = (1..)
        .find(|count: &u64| charge((count + 1) * PICTURE as u64, *count as usize + 1) > budget)
        .unwrap();
    let mut view = scripted_view();
    let mut told = None;
    for hash in 0..fitting + 2 {
        draw(&mut view, vec![image(hash, Some(PICTURE))]);
        assert!(
            view.pictures.bytes() <= budget,
            "{} bytes held after picture {hash}",
            view.pictures.bytes()
        );
        if told.is_none() && view.pending.contains(&wire::Event::Resync) {
            told = Some(hash);
        }
    }
    let told = told.expect("past the budget the view is told to resync");
    assert_eq!(told, fitting, "the first picture past it");
    let held = view.pictures.held();
    assert!(held.raster.contains_key(&told), "what the tree names stays");
    assert!(
        !held.raster.contains_key(&0),
        "what it no longer names went"
    );

    draw(&mut view, vec![image(0, Some(PICTURE))]);
    assert!(
        view.pictures.held().raster.contains_key(&0),
        "drawn again, held again"
    );
}

/// A program's minimum width is its drawn or compiled view's: none while the
/// seat loads.
#[test]
fn a_view_says_its_min_width_once_it_is_drawn() {
    let network = crate::runtime::Network::new();
    let seat = Mounted::seat();
    lock(&network.seats).insert(("min-width-seat", 7), seat.clone());
    assert_eq!(network.min_width("min-width-seat"), None, "loading");
    seat.lock().unwrap().slot = Slot::Compiled(ViewCode::for_test("", "", 640));
    assert_eq!(
        network.min_width("min-width-seat"),
        Some(640.),
        "its manifest's"
    );
    let mut view = wat_view("unreachable", "unreachable", None);
    view.listing.min_width = 680;
    seat.lock().unwrap().slot = Slot::Ready(Box::new(view));
    assert_eq!(network.min_width("min-width-seat"), Some(680.));
    lock(&network.seats).remove(&("min-width-seat", 7));
    assert_eq!(network.min_width("min-width-seat"), None, "gone");
}

/// A view built against another wire than this app's runs. Where the two
/// read its frame differently it stops, and its seat says what failed, at
/// which node, and both wires; one on this app's wire says what failed.
#[test]
fn a_view_on_another_wire_runs_and_its_failure_names_the_node_and_both_wires() {
    // [`scripted_view`], its manifest naming wire 0
    let bytes = wat::parse_str(format!(
        r#"(module
            (@custom "{}" "ducktape.view.manifest\nForeign\n\n\n320\n0\n\n\nnone")
            (memory (export "memory") 40)
            (func (export "alloc") (param i32) (result i32) i32.const 64)
            (func (export "init"))
            (func (export "tick") (param i32 i32) (result i64) (i64.load (i32.const 8)))
            (func (export "snapshot") (result i64) unreachable)
            (func (export "restore") (param i32 i32) (result i64) unreachable))"#,
        wire::manifest::MANIFEST_SECTION
    ))
    .unwrap();
    let mut view = View::from_bytes(&own_network(), "foreign", &bytes, "foreign")
        .expect("loaded all the same");
    assert_eq!(
        (
            view.listing.name.english().as_str(),
            view.listing.wire.as_str()
        ),
        ("Foreign", "0")
    );
    // a tree whose second child is a node kind this app does not know
    let space = wire::encode(&wire::Node::Space)[0];
    let mut frame = wire::encode(&crate::render::sent(wire::Frame {
        root: Some(wire::Node::Container(view_wire::ContainerNode {
            id: None,
            style: crate::render::plain_style(),
            interactivity: Default::default(),
            children: vec![wire::Node::Space, wire::Node::Space],
        })),
        ..Default::default()
    }));
    let second = frame
        .windows(3)
        .rposition(|bytes| bytes == [0x92, space, space])
        .expect("the two children")
        + 2;
    frame[second] = 0x7f;
    answer_bytes(&mut view, &frame);
    assert_eq!(
        view.fault, None,
        "a node kind a later wire added draws nothing"
    );
    assert_eq!(view.unknown_logged.len(), 1, "{:?}", view.unknown_logged);
    frame[second] = 0xc1;
    answer_bytes(&mut view, &frame);
    let fault = view
        .fault
        .as_ref()
        .expect("the view stopped")
        .words()
        .to_owned();
    assert!(fault.starts_with("node at [1]: "), "{fault}");

    let says_both = |built: u32| {
        let read = wire::WIRE_LEVEL;
        format!(
            "{fault} (this view was built at wire level {built} ({built}); this app reads level {read})"
        )
    };
    let earlier = view.failure(own(&fault));
    assert_eq!(earlier.title().english(), "This screen stopped");
    assert_eq!(earlier.to_string(), says_both(0));
    let next = wire::WIRE_LEVEL + 1;
    view.listing.wire = next.to_string();
    let later = view.failure(own(&fault));
    assert_eq!(
        later.title().english(),
        "This screen was made for a newer version of Ducktape and stopped"
    );
    assert_eq!(later.to_string(), says_both(next));
    view.listing.wire = wire::WIRE_LEVEL.to_string();
    let Failure::Trapped(stopped) = view.failure(own(&fault)) else {
        panic!("the stopped view has a report");
    };
    assert_eq!(stopped.reason, own(&fault));
    assert!(matches!(
        stopped.stop,
        ScreenStop::Refusal(DrawingRefusal {
            reason: DrawingReason::UnreadableDrawing,
            at: None
        })
    ));
}

fn growing_past_memory(in_init: bool) -> View {
    let pages = crate::backend::view_bytes() / 65536 + 1;
    let grow = format!("(drop (memory.grow (i32.const {pages})))");
    let (init, tick) = match in_init {
        true => (grow.as_str(), ""),
        false => ("", grow.as_str()),
    };
    let bytes = wat::parse_str(format!(
        r#"(module
            (@custom "{}" "ducktape.view.manifest\nForeign\n\n\n320\n0\n\n\nnone")
            (memory (export "memory") 1)
            (func (export "alloc") (param i32) (result i32) i32.const 64)
            (func (export "init") {init})
            (func (export "tick") (param i32 i32) (result i64) {tick} (i64.const 0))
            (func (export "snapshot") (result i64) unreachable)
            (func (export "restore") (param i32 i32) (result i64) unreachable))"#,
        wire::manifest::MANIFEST_SECTION
    ))
    .unwrap();
    let runner = crate::contract::runner();
    let bytes = crate::backend::blobs::Blob::from(bytes);
    let code = bytes.sha256();
    let prepared = View::prepare(
        &**runner,
        code,
        bytes.code(),
        "past-memory",
        crate::contract::Preparation::Needed,
    );
    let _held = futures::executor::block_on(prepared).expect("prepared");
    let mut view = View::instantiate(&own_network(), "past-memory", runner, code, "past-memory")
        .expect("instantiated");
    view.listing.wire = "0".into();
    view
}

#[test]
fn a_view_past_its_memory_in_init_stops_as_that_whatever_wire_it_was_built_at() {
    let mut view = growing_past_memory(true);
    let mut timing = LoadTiming::default();
    let failure = futures::executor::block_on(view.timed_inited("past-memory", &mut timing))
        .expect_err("the grow stopped the view's init");
    assert_eq!(failure.title().english(), "This screen stopped");
    assert!(
        failure.to_string().ends_with(&Fault::Memory.to_string()),
        "{failure}"
    );
}

#[test]
fn a_view_past_its_memory_stops_as_that_whatever_wire_it_was_built_at() {
    let mut view = growing_past_memory(false);
    view.init("past-memory").expect("init grows nothing");
    view.tick();
    let fault = view
        .fault
        .as_ref()
        .map(ViewFault::words)
        .expect("the grow stopped the view");
    assert_eq!(fault, Fault::Memory.to_string());
    let failure = view.failure(own(fault));
    assert_eq!(failure.title().english(), "This screen stopped");
    assert_eq!(failure.said().english(), fault);
    assert_eq!(
        failure.said().said(Tongue::brought("ko")),
        "이 화면의 메모리 사용량이 이 기기에 설정된 프로그램 한도를 초과했습니다"
    );
}

// The host reads a manifest's line 6 as `Manifest::level` does: a level
// in canonical decimal, else a view built before J-085, at 0.
#[test]
fn a_wire_level_reads_as_the_manifest_reads_it() {
    for line in ["1", "7", "cd5911c62028048f", "01", "0123abcd", "0"] {
        let manifest = wire::manifest::Manifest::parse(&format!(
            "ducktape.view.manifest\nA\n\n\n480\n{line}\n\n\nnone\n"
        ))
        .unwrap();
        assert_eq!(super::level(line), manifest.level(), "{line}");
    }
}

// A node this app could not read is found wherever a frame carries one, by
// what it was, so the view logs each once.
#[test]
fn a_frame_names_the_nodes_this_app_could_not_read() {
    let unknown = |what: &str| wire::Node::Unknown { what: what.into() };
    let frame = wire::Frame {
        root: Some(wire::Node::Container(view_wire::ContainerNode {
            id: None,
            style: wire::StyleId(0),
            interactivity: None,
            children: vec![wire::Node::Space, unknown("Node: a")],
        })),
        patches: vec![wire::Patch::Insert {
            path: Vec::new(),
            index: 0,
            node: unknown("Node: b"),
        }],
        ..Default::default()
    };
    assert_eq!(super::unknowns(&frame), ["Node: a", "Node: b"]);
}

/// A large state the swap tests carry over.
const SNAPSHOT_BYTES: usize = 8 << 20;

/// Pages a view's memory holds for the swap tests: the large state plus
/// its tag byte, with room to spare for the events and the frame.
const SWAP_PAGES: usize = SNAPSHOT_BYTES / 65536 + 1;

/// The code of a view in WAT whose `snapshot`, `restore` and `tick` are
/// the bodies given, each leaving the packed `i64` it answers with. Memory
/// byte 0 is a result's Ok tag and byte 1 a refusal's; `init` marks byte 2
/// so a test sees whether it ran; `tick`'s frame sits at the top of memory,
/// clear of the buffer `alloc` hands out at 64.
fn wat_code(snapshot: &str, restore: &str, tick: Option<&[u8]>) -> [u8; 32] {
    let top = SWAP_PAGES * 65536;
    let (tick_body, frame) = match tick {
        Some(frame) => (
            format!(
                "i64.const {}",
                wire::abi::pack((top - frame.len()) as u32, frame.len() as u32)
            ),
            format!(
                r#"(data (i32.const {}) "{}")"#,
                top - frame.len(),
                frame
                    .iter()
                    .map(|byte| format!("\\{byte:02x}"))
                    .collect::<String>()
            ),
        ),
        None => ("unreachable".to_string(), String::new()),
    };
    crate::runtime::view::prepared_for_test(format!(
        r#"(module
            (memory (export "memory") {SWAP_PAGES})
            (data (i32.const 1) "\01")
            {frame}
            (func (export "alloc") (param i32) (result i32) i32.const 64)
            (func (export "init") (i32.store8 (i32.const 2) (i32.const 1)))
            (func (export "tick") (param i32 i32) (result i64) {tick_body})
            (func (export "snapshot") (result i64) {snapshot})
            (func (export "restore") (param i32 i32) (result i64) {restore}))"#
    ))
}

/// A drawn instance of [`wat_code`].
fn wat_view(snapshot: &str, restore: &str, tick: Option<&[u8]>) -> View {
    View::instantiate(
        &own_network(),
        "wat",
        crate::contract::runner(),
        wat_code(snapshot, restore, tick),
        "wat",
    )
    .unwrap()
}

/// An instance of `code` prepared as the replacement of `old`, seated as a
/// drawn view that ticked.
fn swap(mut old: View, code: [u8; 32]) -> (Result<View, Failure>, Arc<Mutex<Mounted>>) {
    old.ticks = 1;
    let alive = old.alive.clone();
    let mounted = Mounted::seat();
    mounted.lock().unwrap().slot = Slot::Ready(Box::new(old));
    let mut deployment = ViewCode::for_test("", "", 0);
    deployment.hash = code;
    let mut timing = LoadTiming::default();
    let swapped = futures::executor::block_on(View::replacement(
        "wat",
        &deployment,
        &alive,
        &mounted,
        0,
        "wat",
        &mut timing,
    ));
    (
        swapped.expect("nobody acts in it").map(|(fresh, _)| fresh),
        mounted,
    )
}

fn init_ran(view: &View) -> bool {
    view.memory_for_test()[2] == 1
}

/// Every arm of `View::replacement` a real view cannot be made to take on
/// demand: a large state carried whole, the view refusing the state, the
/// restore trapping and the drawn view's own snapshot trapping (each of
/// those starts clean), and the first frame trapping (no replacement).
#[test]
fn a_replacement_takes_the_state_it_is_handed_or_says_why_not() {
    let frame = wire::encode(&wire::Frame {
        root: Some(wire::Node::empty()),
        ..Default::default()
    });
    let ok = |len: usize| format!("i64.const {}", wire::abi::pack(0, len as u32));
    let refused = format!("i64.const {}", wire::abi::pack(1, 1));

    // a large state (the tag not counted) carries over whole
    let (swapped, _) = swap(
        wat_view(&ok(SNAPSHOT_BYTES + 1), &ok(1), Some(&frame)),
        wat_code(&ok(1), &ok(1), Some(&frame)),
    );
    let fresh = swapped.expect("a large state carries over");
    assert!(fresh.staged && !init_ran(&fresh), "restored, not inited");

    // the view refuses the state as not its own: it inits instead
    let (swapped, _) = swap(
        wat_view(&ok(1), &ok(1), Some(&frame)),
        wat_code(&ok(1), &refused, Some(&frame)),
    );
    let fresh = swapped.expect("a refused state starts clean");
    assert!(
        fresh.staged && init_ran(&fresh),
        "inited in the state's place"
    );

    // the restore traps, its memory half-written (byte 3): a new instance,
    // never entered before, inits
    let (swapped, _) = swap(
        wat_view(&ok(1), &ok(1), Some(&frame)),
        wat_code(
            &ok(1),
            "(i32.store8 (i32.const 3) (i32.const 1)) unreachable",
            Some(&frame),
        ),
    );
    let fresh = swapped.expect("a restore that traps starts clean");
    assert!(fresh.staged && fresh.fault.is_none() && init_ran(&fresh));
    assert_eq!(
        fresh.memory_for_test()[3],
        0,
        "not the instance the trap left half-written"
    );

    // the first frame traps: no replacement
    let (swapped, _) = swap(
        wat_view(&ok(1), &ok(1), Some(&frame)),
        wat_code(&ok(1), &ok(1), None),
    );
    assert!(matches!(swapped.err(), Some(Failure::Trapped(_))));

    // the drawn view's snapshot traps: the view it leaves seated is
    // faulted rather than entered again, and the replacement starts clean
    let (swapped, mounted) = swap(
        wat_view("unreachable", &ok(1), Some(&frame)),
        wat_code(&ok(1), &ok(1), Some(&frame)),
    );
    let fresh = swapped.expect("a snapshot that traps starts clean");
    assert!(fresh.staged && init_ran(&fresh));
    assert!(matches!(
        &mounted.lock().unwrap().slot,
        Slot::Ready(old) if old.fault.is_some()
    ));
}

/// A view that stopped is replaced by the next deployment, which starts
/// clean: the stopped instance is not entered for a snapshot. Before, a
/// trap held every replacement off ("pending work") until a manual Retry.
#[test]
fn a_stopped_view_is_replaced_by_the_next_deployment() {
    let frame = wire::encode(&wire::Frame {
        root: Some(wire::Node::empty()),
        ..Default::default()
    });
    let ok = |len: usize| format!("i64.const {}", wire::abi::pack(0, len as u32));
    let mut old = wat_view(&ok(1), &ok(1), Some(&frame));
    old.fault = Some("trapped for the test".to_owned().into());
    let (swapped, _) = swap(old, wat_code(&ok(1), &ok(1), Some(&frame)));
    let fresh = swapped.expect("a stopped view is replaced");
    assert!(fresh.staged && init_ran(&fresh), "started clean");
}

#[test]
fn a_busy_view_swaps_with_its_state_and_one_refusing_its_snapshot_starts_clean() {
    let frame = wire::encode(&wire::Frame {
        root: Some(wire::Node::empty()),
        ..Default::default()
    });
    let ok = |len: usize| format!("i64.const {}", wire::abi::pack(0, len as u32));
    let refused = format!("i64.const {}", wire::abi::pack(1, 1));
    let mut old = wat_view(&ok(1), &ok(1), Some(&frame));
    old.frame.busy = true;
    let (swapped, _) = swap(old, wat_code(&ok(1), &ok(1), Some(&frame)));
    let fresh = swapped.expect("a busy view whose snapshot answers is swapped");
    assert!(fresh.staged && !init_ran(&fresh), "restored, not inited");

    let mut old = wat_view(&refused, &ok(1), Some(&frame));
    old.frame.busy = true;
    let (swapped, _) = swap(old, wat_code(&ok(1), &ok(1), Some(&frame)));
    let fresh = swapped.expect("a view that refuses its snapshot is replaced");
    assert!(fresh.staged && init_ran(&fresh), "started clean");
}

/// A view's code in WAT that counts its ticks in memory byte 16 and hands
/// the count over as its state: `init` starts it at 100, `restore` at the
/// count handed over. Its first tick asks for `clock.ticks` every 16 ms;
/// every tick draws an empty tree.
fn counting_code() -> [u8; 32] {
    let frame = |requests| wire::Frame {
        root: Some(wire::Node::empty()),
        requests,
        ..Default::default()
    };
    let clock = wire::Request {
        id: 1,
        kind: "clock.ticks".into(),
        payload: wire::encode(&16i64),
    };
    let (first, first_len) = wat_frame(&frame(vec![clock]));
    let (then, then_len) = wat_frame(&frame(Vec::new()));
    let first_tick = wire::abi::pack(65536, first_len);
    let then_tick = wire::abi::pack(69632, then_len);
    let state = wire::abi::pack(32, 2);
    let restored = wire::abi::pack(48, 1);
    crate::runtime::view::prepared_for_test(format!(
        r#"(module
            (memory (export "memory") 2)
            (global $n (mut i32) (i32.const 0))
            (data (i32.const 65536) "{first}")
            (data (i32.const 69632) "{then}")
            (func (export "alloc") (param i32) (result i32) i32.const 64)
            (func (export "init") (i32.store8 (i32.const 16) (i32.const 100)))
            (func (export "tick") (param i32 i32) (result i64)
                (i32.store8 (i32.const 16) (i32.add (i32.load8_u (i32.const 16)) (i32.const 1)))
                global.get $n i32.const 1 i32.add global.set $n
                global.get $n i32.const 1 i32.le_u
                if (result i64) i64.const {first_tick} else i64.const {then_tick} end)
            (func (export "snapshot") (result i64)
                (i32.store8 (i32.const 33) (i32.load8_u (i32.const 16)))
                i64.const {state})
            (func (export "restore") (param i32 i32) (result i64)
                (i32.store8 (i32.const 16) (i32.load8_u (local.get 0)))
                i64.const {restored}))"#
    ))
}

/// The count a [`counting_code`] view holds.
fn count(view: &View) -> u8 {
    view.memory_for_test()[16]
}

/// A seat holding a [`counting_code`] view of `program`, inited and drawn
/// once, so it ticks on its clock; the code, the view's `alive`, and the
/// load a block would start for a new deployment of it.
fn counting_seat(program: &'static str) -> ([u8; 32], Arc<()>, Load) {
    let code = counting_code();
    let mut old = View::instantiate(
        &own_network(),
        program,
        crate::contract::runner(),
        code,
        program,
    )
    .unwrap();
    old.listing.capabilities = vec![Capability::Clock];
    old.init(program).unwrap();
    old.redraw(&None);
    assert_eq!((old.ticks, count(&old), old.clocks.len()), (1, 101, 1));
    let alive = old.alive.clone();
    let seat = Mounted::seat();
    lock(&seat).slot = Slot::Ready(Box::new(old));
    let generation = lock(&seat).start();
    let load = Load {
        program,
        seat,
        generation,
        asked_of: lock(&own_network().connection).clone(),
        code: Some((::abi::BlobId::Sha256([7; 32]), false)),
    };
    (code, alive, load)
}

/// The window thread's turn of the drawn view in `seat`, `after` a pause:
/// what its clock, or an event, makes it do.
fn turn_drawn(seat: &Mutex<Mounted>, after: Duration) -> u64 {
    std::thread::sleep(after);
    let mut locked = lock(seat);
    let Slot::Ready(old) = &mut locked.slot else {
        panic!("no view drawn");
    };
    old.redraw(&None);
    old.ticks
}

/// The code a new deployment of a [`counting_code`] view prepares.
fn counting_deployment(code: [u8; 32]) -> Box<ViewCode> {
    let mut view = ViewCode::for_test("", "", 320);
    view.hash = code;
    view
}

/// The swap a load parked on `seat`, run as the seat's thread runs it.
fn swap_now(seat: &Arc<Mutex<Mounted>>, program: &'static str) {
    futures::executor::block_on(crate::runtime::seat::swap_in(seat.clone(), program));
}

/// A new deployment lands on a view that ticks on a clock, WITH its state:
/// the load parks the prepared code, the drawn view goes on ticking, and
/// the seat's thread swaps it in with the state it holds then. Before, the
/// install refused a view that ticked meanwhile ("the view moved…") and no
/// later block asked again: the person kept the old code for good.
#[test]
fn a_view_ticking_on_a_clock_swaps_to_new_code_with_its_state() {
    let (code, alive, load) = counting_seat("ticking-swap");
    let seat = load.seat.clone();
    load.land(|load, _| {
        Ok(Loaded::Swap {
            code: counting_deployment(code),
            shown: load.program.into(),
        })
    });
    assert!(lock(&seat).swap.is_some(), "the prepared code is parked");
    // the drawn view's clock fires while the replacement waits
    assert_eq!(turn_drawn(&seat, Duration::from_millis(20)), 2);
    swap_now(&seat, "ticking-swap");
    let locked = lock(&seat);
    let Slot::Ready(seated) = &locked.slot else {
        panic!("no view seated");
    };
    assert!(
        !Arc::ptr_eq(&seated.alive, &alive),
        "the new code took the seat"
    );
    assert_eq!(
        count(seated),
        103,
        "with the state the drawn view held at the swap, ticked once"
    );
    assert!(locked.retry.is_none() && locked.swap.is_none() && locked.step.is_none());
}

#[test]
fn a_swap_refused_at_the_handover_stays_parked_and_swaps_with_the_state_once_the_view_ticked() {
    let (code, alive, load) = counting_seat("refused-swap");
    let seat = load.seat.clone();
    let parked = |load: Load| {
        load.land(|load, _| {
            Ok(Loaded::Swap {
                code: counting_deployment(code),
                shown: load.program.into(),
            })
        })
    };
    parked(load);
    {
        let Slot::Ready(old) = &mut lock(&seat).slot else {
            panic!("no view drawn");
        };
        old.pending.push(wire::Event::Resync);
    }
    swap_now(&seat, "refused-swap");
    {
        let locked = lock(&seat);
        assert!(matches!(&locked.slot, Slot::Ready(old) if Arc::ptr_eq(&old.alive, &alive)));
        let code = code_digest(&::abi::BlobId::Sha256([7; 32]));
        let retry = locked.retry.as_ref().expect("the refused swap is marked");
        assert_eq!(retry.code, None, "no code is held off");
        assert!(
            locked.reload_due(true, true, Some(code)),
            "the next roster read asks again"
        );
    }
    swap_now(&seat, "refused-swap");
    assert!(lock(&seat).swap.is_some(), "held while the view has work");
    turn_drawn(&seat, Duration::ZERO);
    swap_now(&seat, "refused-swap");
    let locked = lock(&seat);
    let Slot::Ready(seated) = &locked.slot else {
        panic!("no view seated");
    };
    assert!(
        !Arc::ptr_eq(&seated.alive, &alive),
        "asked again, it landed"
    );
    assert_eq!(count(seated), 103, "with the state the view held then");
    assert!(locked.retry.is_none());
}

/// A frame with a web, camera or microphone piece ends a view whose
/// manifest does not declare that piece's capability (another one does
/// not stand in), as a frame the host cannot take does; a view that
/// declares it draws it.
#[test]
fn a_piece_from_a_view_without_its_capability_ends_the_view() {
    let style = crate::render::plain_style();
    let pieces = [
        (
            Capability::Web,
            wire::Node::Web {
                id: wire::ElementIdWire::Name("page".into()),
                url: "https://example.com/".into(),
                style,
                revision: 0,
                commands: Vec::new(),
                on_state: None,
                serves: Vec::new(),
                on_socket: None,
                retired_on_open: None,
            },
        ),
        (
            Capability::Artifact,
            wire::Node::Artifact {
                id: wire::ElementIdWire::Name("plan".into()),
                link: "duck://duckpond-725bcad1/files/shared/plan.html".into(),
                style,
                open: false,
            },
        ),
        (
            Capability::Camera,
            wire::Node::Camera {
                id: wire::ElementIdWire::Name("camera".into()),
                style,
                device: None,
                mirror: true,
                object_fit: wire::ImageObjectFit::Cover,
                on_state: None,
                publish: None,
            },
        ),
        (
            Capability::Microphone,
            wire::Node::Microphone {
                id: wire::ElementIdWire::Name("mic".into()),
                style,
                device: None,
                output: None,
                monitor: false,
                revision: 0,
                commands: Vec::new(),
                on_state: None,
                publish: None,
                muted: false,
                on_level: None,
            },
        ),
    ];
    for (own, piece) in &pieces {
        let mut declaring = scripted_view();
        declaring.listing.capabilities = vec![*own];
        draw(&mut declaring, vec![piece.clone()]);

        let others: Vec<Capability> = pieces
            .iter()
            .map(|(capability, _)| *capability)
            .filter(|capability| capability != own)
            .collect();
        let mut view = scripted_view();
        view.listing.capabilities = others;
        answer(
            &mut view,
            &crate::render::sent(wire::Frame {
                root: Some(piece.clone()),
                ..Default::default()
            }),
        );
        let name = format!("`{}`", own.as_str());
        assert!(
            view.fault
                .as_ref()
                .is_some_and(|fault| fault.words().contains(&name)),
            "{name}: {:?}",
            view.fault
        );
    }
}

#[test]
fn a_swap_keeps_the_network_of_the_view_it_replaces() {
    let frame = wire::encode(&wire::Frame {
        root: Some(wire::Node::empty()),
        ..Default::default()
    });
    let ok = |len: usize| format!("i64.const {}", wire::abi::pack(0, len as u32));
    let network = crate::runtime::Network::new();
    let client = crate::backend::rpc_client("http://127.0.0.1:9");
    let mut old = wat_view(&ok(1), &ok(1), Some(&frame));
    old.connection = network.take(
        &client,
        &crate::backend::KeySeats::default().of("other#1", "other"),
        false,
    );
    let (swapped, _) = swap(old, wat_code(&ok(1), &ok(1), Some(&frame)));
    let fresh = swapped.expect("the view is replaced");
    assert_eq!(
        fresh.connection.chain, "other#1",
        "the replacement is on the network in hand"
    );
}

#[test]
fn a_restarted_view_keeps_its_network() {
    let network = crate::runtime::Network::new();
    let client = crate::backend::rpc_client("http://127.0.0.1:9");
    let mut view = crate::runtime::kernel::tests::view();
    view.connection = network.take(
        &client,
        &crate::backend::KeySeats::default().of("other#1", "other"),
        false,
    );
    let fresh = futures::executor::block_on(view.restarted("restarted")).expect("it starts again");
    assert_eq!(
        fresh.connection.chain, "other#1",
        "the restart is on the network in hand"
    );
}

#[test]
fn a_seek_moves_with_its_film_even_when_the_frame_that_sent_it_was_never_drawn() {
    let name = |name: &str| wire::ElementIdWire::Name(name.into());
    let path = |place| vec![name("root"), name(place), name("film")];
    let goes = |at_ms| wire::PlayCommand::GoTo { at_ms };
    let holder = |id, children| {
        wire::Node::Container(wire::ContainerNode {
            id: Some(name(id)),
            style: wire::StyleId(0),
            interactivity: None,
            children,
        })
    };
    let film = |place, blob, revision, at: Option<u64>| {
        let node = wire::Node::Video {
            id: name("film"),
            style: wire::StyleId(0),
            file: wire::VideoFile {
                name: "clip.mp4".into(),
                blobs: vec![[blob; 32]],
                lengths: vec![100],
            },
            object_fit: wire::ImageObjectFit::Contain,
            paused: true,
            on_state: None,
            revision,
            commands: at.map(goes).into_iter().collect(),
        };
        holder(place, vec![node])
    };
    let mut held = revised::NodeCommands::default();
    let mut before = None;
    let mut show = |films| {
        let now = wire::Held::new(holder("root", films));
        let moved = before.as_ref().map(|was| wire::Moved::between(was, &now));
        held.arrived(before.as_ref(), &now, &moved.unwrap_or_default());
        before = Some(now);
    };
    show(vec![
        film("tile", 1, 1, Some(100)),
        film("large", 2, 1, Some(200)),
    ]);
    show(vec![
        film("tile", 2, 1, Some(200)),
        film("large", 1, 2, Some(300)),
    ]);
    show(vec![film("tile", 2, 1, None), film("large", 1, 2, None)]);
    let given = held.take();
    assert_eq!(given.to_what_plays(&path("tile"), &[]), [goes(200)]);
    assert_eq!(
        given.to_what_plays(&path("large"), &[]),
        [goes(100), goes(300)]
    );
    let was = before.unwrap();
    let other = wire::Held::new(holder("root", vec![film("large", 3, 2, Some(400))]));
    held.arrived(Some(&was), &other, &wire::Moved::between(&was, &other));
    let given = held.take();
    assert_eq!(given.to_what_plays(&path("large"), &[]), [goes(400)]);
    let again = wire::Held::new(holder("root", vec![film("large", 3, 3, Some(500))]));
    held.arrived(Some(&other), &again, &wire::Moved::between(&other, &again));
    let two = wire::Held::new(holder(
        "root",
        vec![film("left", 3, 3, None), film("right", 3, 3, None)],
    ));
    held.arrived(Some(&again), &two, &wire::Moved::between(&again, &two));
    let given = held.take();
    for place in ["left", "right", "large"] {
        assert!(given.to_what_plays(&path(place), &[]).is_empty());
    }
}

#[test]
fn commands_of_frames_merged_before_a_draw_reach_the_drawn_tree_once() {
    let name = |name: &str| wire::ElementIdWire::Name(name.into());
    let splice = |count| wire::ListCommand::Splice {
        start: 0,
        end: 0,
        count,
    };
    let accept = wire::WebCommand::SocketAccept;
    let record = |seconds| wire::MicCommand::Record { seconds };
    let goes = |at_ms| wire::PlayCommand::GoTo { at_ms };
    let scroll = |index| wire::list::UniformListScrollRequest {
        index,
        strategy: wire::list::UniformListScrollStrategy::Top,
        offset: 0,
        strict: false,
    };
    let frame = |revision: u64, given: Option<u8>| {
        let list = wire::Node::List {
            id: name("rows"),
            path: vec![name("root"), name("rows")],
            item_count: 3,
            alignment: wire::ListAlignment::Bottom,
            overdraw: 0.,
            sizing: wire::ListSizingBehavior::Auto,
            following_tail: true,
            revision,
            commands: given.map(|n| splice(n.into())).into_iter().collect(),
            request_handler: 1,
            scroll_handler: None,
            range_start: 0,
            style: wire::StyleId(0),
            interactivity: None,
            children: Vec::new(),
        };
        let uniform = wire::Node::UniformList {
            id: name("lines"),
            path: vec![name("root"), name("lines")],
            route: 2,
            style: wire::StyleId(0),
            interactivity: None,
            count: 3,
            measure_index: 0,
            sizing: wire::list::UniformListSizing::Auto,
            horizontal_sizing: wire::list::UniformListHorizontalSizing::FitList,
            y_flipped: false,
            scroll_request: given.map(|n| scroll(n.into())),
            revision,
            indices: Vec::new(),
            children: Vec::new(),
        };
        let web = wire::Node::Web {
            id: name("page"),
            url: String::new(),
            style: wire::StyleId(0),
            revision,
            commands: given.map(|n| accept(n.into())).into_iter().collect(),
            on_state: None,
            serves: Vec::new(),
            on_socket: None,
            retired_on_open: None,
        };
        let microphone = wire::Node::Microphone {
            id: name("mic"),
            style: wire::StyleId(0),
            device: None,
            output: None,
            monitor: false,
            revision,
            commands: given.map(record).into_iter().collect(),
            on_state: None,
            publish: None,
            muted: false,
            on_level: None,
        };
        let commands: Vec<_> = given.map(|n| goes(n.into())).into_iter().collect();
        let film = wire::Node::Video {
            id: name("film"),
            style: wire::StyleId(0),
            file: wire::VideoFile {
                name: "film.mp4".into(),
                blobs: Vec::new(),
                lengths: Vec::new(),
            },
            object_fit: wire::ImageObjectFit::Contain,
            paused: false,
            on_state: None,
            revision,
            commands: commands.clone(),
        };
        let picture = wire::Node::Image {
            id: Some(name("picture")),
            hash: 0,
            data: None,
            label: None,
            image_style: wire::ImageStyle {
                grayscale: false,
                object_fit: wire::ImageObjectFit::Contain,
            },
            loading: false,
            fallback: false,
            state_children: Vec::new(),
            style: wire::StyleId(0),
            interactivity: None,
            plays: Some(Box::new(wire::Plays {
                revision,
                commands,
                ..Default::default()
            })),
        };
        wire::Node::Container(view_wire::ContainerNode {
            id: Some(name("root")),
            style: wire::StyleId(0),
            interactivity: None,
            children: vec![list, uniform, web, microphone, film, picture],
        })
    };
    let mut held = revised::NodeCommands::default();
    let mut before = None;
    for frame in [frame(1, Some(1)), frame(2, Some(2)), frame(2, Some(2))] {
        let now = wire::Held::new(frame);
        let moved = before.as_ref().map(|was| wire::Moved::between(was, &now));
        held.arrived(before.as_ref(), &now, &moved.unwrap_or_default());
        before = Some(now);
    }
    let at = |id: &str| vec![name("root"), name(id)];
    let given = held.take();
    assert_eq!(given.to_list(&at("rows"), &[]), [splice(1), splice(2)]);
    assert_eq!(given.to_uniform_list(&at("lines")), Some(&scroll(2)));
    assert_eq!(given.to_web(&at("page"), &[]), [accept(1), accept(2)]);
    assert_eq!(given.to_microphone(&at("mic"), &[]), [record(1), record(2)]);
    for id in ["film", "picture"] {
        assert_eq!(given.to_what_plays(&at(id), &[]), [goes(1), goes(2)]);
    }
    let later = held.take();
    let newest = [splice(3)];
    assert_eq!(
        later.to_list(&at("rows"), &newest),
        newest,
        "a batch reaches the tree once"
    );
    assert!(later.to_uniform_list(&at("lines")).is_none());
    assert!(later.to_web(&at("page"), &[]).is_empty());
    assert!(later.to_microphone(&at("mic"), &[]).is_empty());
    assert!(later.to_what_plays(&at("film"), &[]).is_empty());
}

#[test]
fn a_parked_swap_lets_the_drawn_view_take_its_input_first_and_never_waits_on_answers() {
    let (code, alive, load) = counting_seat("input-first-swap");
    let seat = load.seat.clone();
    load.land(|load, _| {
        Ok(Loaded::Swap {
            code: counting_deployment(code),
            shown: load.program.into(),
        })
    });
    {
        let Slot::Ready(old) = &mut lock(&seat).slot else {
            panic!("no view drawn");
        };
        old.pending.push(wire::Event::Resync);
    }
    swap_now(&seat, "input-first-swap");
    {
        let locked = lock(&seat);
        let Slot::Ready(old) = &locked.slot else {
            panic!("no view drawn");
        };
        assert!(
            Arc::ptr_eq(&old.alive, &alive),
            "the drawn view takes the input it heard first"
        );
        assert!(locked.swap.is_some(), "the swap stays parked");
    }
    turn_drawn(&seat, Duration::ZERO);
    {
        let Slot::Ready(old) = &mut lock(&seat).slot else {
            panic!("no view drawn");
        };
        old.pending.push(wire::Event::Response {
            id: u64::MAX,
            result: Ok(Vec::new()),
            done: true,
        });
    }
    swap_now(&seat, "input-first-swap");
    let locked = lock(&seat);
    let Slot::Ready(seated) = &locked.slot else {
        panic!("no view seated");
    };
    assert!(
        !Arc::ptr_eq(&seated.alive, &alive),
        "an answer owed to the drawn view holds nothing back"
    );
    assert!(locked.swap.is_none() && locked.outdated.is_none() && locked.step.is_none());
}

use crate::runtime::kernel::tests::own_network;
