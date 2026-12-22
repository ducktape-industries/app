// voice-call against a str0m peer: an offer's shape, the answer's candidates, which paths connect
// over a network in memory, and a whole call over UDP on this machine through `start`'s thread.
use std::collections::VecDeque;
use std::net::SocketAddr;

use str0m::Candidate;
use str0m::change::SdpOffer;
use str0m::net::{Protocol, TcpType};
use tokio::net::UdpSocket;

use super::paths::Remote;
use super::*;

const DATAGRAM_BYTES: usize = 2000;
const ANSWER: &str = "v=0\r\n\
    a=candidate:1 1 UDP 2130706431 192.0.2.7 3478 typ host\r\n\
    a=candidate:2 1 udp 2130706431 2001:db8::9 3478 typ host\r\n\
    a=candidate:3 1 TCP 1671430143 203.0.113.9 443 typ host tcptype passive\r\n\
    a=candidate:4 1 TCP 1671430143 203.0.113.9 9 typ host tcptype active\r\n\
    a=candidate:5 1 UDP 2130706431 voice.local 3478 typ host\r\n\
    m=application 9 UDP/DTLS/SCTP webrtc-datachannel\r\n\
    a=candidate:1 1 UDP 2130706431 192.0.2.7 3478 typ host\r\n";
const PACKET: [u8; 3] = [0xfc, 0xff, 0xfe];

fn peer() -> Rtc {
    RtcConfig::new()
        .clear_codecs()
        .enable_opus(true, false)
        .build(Instant::now())
}

fn opus(writer: &str0m::media::Writer<'_>) -> Pt {
    writer
        .payload_params()
        .find(|params| params.spec().codec == Codec::Opus)
        .map(|params| params.pt())
        .expect("the peer speaks opus")
}

#[test]
fn every_candidate_of_an_answer_that_takes_a_call_is_called_once() {
    assert_eq!(
        paths::remotes(ANSWER),
        [
            Remote::Udp(at("192.0.2.7:3478")),
            Remote::Udp(at("[2001:db8::9]:3478")),
            Remote::Tcp(at("203.0.113.9:443")),
        ]
    );
    assert_eq!(paths::remotes("v=0\r\n"), []);
}

fn answered_by(theirs: &mut Rtc, offer: &str) -> String {
    let offer = SdpOffer::from_sdp_string(offer).unwrap();
    theirs
        .sdp_api()
        .accept_offer(offer)
        .unwrap()
        .to_sdp_string()
}

fn at(at: &str) -> SocketAddr {
    at.parse().unwrap()
}

/// Whether a call from `ours` to a peer at `theirs` opens its channel before it would give up, the
/// network in memory carrying nothing to or from `dead`, its clock moving only to the next moment
/// either side waits for.
fn connects(ours: Candidate, theirs: &[Candidate], dead: &[SocketAddr]) -> bool {
    let Offered {
        mut rtc,
        channel,
        sdp,
        pending,
        ..
    } = offered("oai-events".into()).unwrap();
    let mut peer = peer();
    for candidate in theirs {
        peer.add_local_candidate(candidate.clone());
    }
    let answer = SdpAnswer::from_sdp_string(&answered_by(&mut peer, &sdp)).unwrap();
    rtc.sdp_api().accept_answer(pending, answer).unwrap();
    rtc.add_local_candidate(ours);
    let mut sides = [rtc, peer];
    let mut carried = VecDeque::new();
    let mut now = Instant::now();
    let gives_up = now + CONSENT;
    while now < gives_up {
        let mut next = gives_up;
        for (side, rtc) in sides.iter_mut().enumerate() {
            loop {
                match rtc.poll_output().unwrap() {
                    Output::Timeout(at) => {
                        next = next.min(at);
                        break;
                    }
                    Output::Transmit(out) => carried.push_back((1 - side, out)),
                    Output::Event(Event::ChannelOpen(opened, _)) if opened == channel => {
                        if side == 0 {
                            return true;
                        }
                    }
                    Output::Event(_) => {}
                }
            }
        }
        let Some((to, out)) = carried.pop_front() else {
            now = next.max(now + Duration::from_millis(1));
            for rtc in &mut sides {
                rtc.handle_input(Input::Timeout(now)).unwrap();
            }
            continue;
        };
        let lost = [out.source, out.destination]
            .iter()
            .any(|end| dead.contains(end));
        if lost {
            continue;
        }
        let receive = Receive {
            proto: out.proto,
            source: out.source,
            destination: out.destination,
            contents: (&*out.contents).try_into().unwrap(),
        };
        sides[to]
            .handle_input(Input::Receive(now, receive))
            .unwrap();
    }
    false
}

#[test]
fn a_call_whose_peer_takes_only_tcp_connects_over_it() {
    let theirs = Candidate::builder()
        .tcp()
        .host(at("192.0.2.7:443"))
        .tcptype(TcpType::Passive)
        .build()
        .unwrap();
    let ours = paths::dialed(at("192.0.2.1:5000")).unwrap();
    assert!(connects(ours, &[theirs], &[]));
}

#[test]
fn a_call_whose_first_candidate_is_dead_connects_on_the_next() {
    let udp = |at| Candidate::host(at, "udp").unwrap();
    let ours = udp(at("192.0.2.1:5000"));
    let (dead, alive) = (at("192.0.2.7:3478"), at("192.0.2.8:3478"));
    assert!(connects(ours.clone(), &[udp(dead), udp(alive)], &[dead]));
    assert!(!connects(ours, &[udp(dead)], &[dead]));
}

#[test]
fn an_offer_names_opus_audio_and_the_data_channel() {
    let offer = offered("oai-events".into()).unwrap();
    assert!(offer.sdp.contains("m=audio"));
    assert!(offer.sdp.contains("opus/48000"));
    assert!(offer.sdp.contains("m=application"));
}

#[test]
fn an_answer_with_no_candidate_is_malformed() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let (offer, call, _told) = start("oai-events".into(), Box::new(|_, _| {})).unwrap();
    let mut theirs = peer();
    let offer = SdpOffer::from_sdp_string(&offer).unwrap();
    let answer = theirs
        .sdp_api()
        .accept_offer(offer)
        .unwrap()
        .to_sdp_string();
    let refused = runtime.block_on(call.answer(answer)).unwrap_err();
    assert!(matches!(refused, Refused::Malformed(why) if why.contains("no candidate")));
    let early = runtime.block_on(call.send("{}".into())).unwrap_err();
    assert!(matches!(early, Refused::Malformed(why) if why.contains("not connected")));
}

#[tokio::test]
#[ignore = "needs UDP, which the pods sandbox refuses: integration.toml runs it"]
async fn a_call_answered_by_a_peer_on_this_machine_carries_text_and_audio_both_ways() {
    let (played_to, played) = std::sync::mpsc::channel();
    let sink: Played = Box::new(move |_, packet| {
        let _ = played_to.send(packet);
    });
    let (offer, call, mut told) = start("oai-events".into(), sink).unwrap();
    let socket = UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let local = socket.local_addr().unwrap();
    let mut theirs = peer();
    theirs.add_local_candidate(Candidate::host(local, "udp").unwrap());
    let offer = SdpOffer::from_sdp_string(&offer).unwrap();
    let answer = theirs.sdp_api().accept_offer(offer).unwrap();
    call.answer(answer.to_sdp_string()).await.unwrap();
    let mut connected = false;
    let mut mid = None;
    let mut app_heard = Vec::new();
    let mut peer_heard = Vec::new();
    let mut peer_audio = Vec::new();
    let mut app_audio = Vec::new();
    let mut spoken = 0u64;
    let mut buffer = vec![0; DATAGRAM_BYTES];
    for _ in 0..50_000 {
        let deadline = loop {
            match theirs.poll_output().unwrap() {
                Output::Timeout(at) => break at,
                Output::Transmit(out) => {
                    socket
                        .send_to(&out.contents, out.destination)
                        .await
                        .unwrap();
                }
                Output::Event(Event::ChannelOpen(id, _)) => {
                    let mut channel = theirs.channel(id).unwrap();
                    channel.write(false, b"hello from the peer").unwrap();
                }
                Output::Event(Event::ChannelData(data)) => peer_heard.push(data.data.to_vec()),
                Output::Event(Event::MediaAdded(added)) => mid = Some(added.mid),
                Output::Event(Event::MediaData(data)) => peer_audio.push(data.data.to_vec()),
                Output::Event(_) => {}
            }
        };
        app_audio.extend(played.try_iter());
        let crossed = [
            &app_heard.len(),
            &peer_heard.len(),
            &app_audio.len(),
            &peer_audio.len(),
        ];
        let crossed_both_ways = crossed.iter().all(|&&count| count > 0);
        if crossed_both_ways {
            break;
        }
        let speaking = connected && peer_audio.is_empty();
        if speaking {
            call.speak(PACKET.to_vec());
        }
        let peer_speaks = connected && app_audio.is_empty();
        let writer = mid
            .filter(|_| peer_speaks)
            .and_then(|mid| theirs.writer(mid));
        if let Some(writer) = writer {
            let pt = opus(&writer);
            let at = MediaTime::new(spoken, Frequency::FORTY_EIGHT_KHZ);
            spoken += PACKET_SAMPLES;
            writer
                .write(pt, Instant::now(), at, PACKET.to_vec())
                .unwrap();
        }
        tokio::select! {
            heard = told.recv() => match heard.unwrap() {
                Heard::Connected => {
                    connected = true;
                    call.send("hello from the app".into()).await.unwrap();
                }
                Heard::Event(text) => app_heard.push(text),
                Heard::Reconnecting => panic!("the call lost its path on this machine"),
                Heard::Closed(reason) => panic!("the call closed: {reason}"),
            },
            received = socket.recv_from(&mut buffer) => {
                let (length, source) = received.unwrap();
                let receive = Receive {
                    proto: Protocol::Udp,
                    source,
                    destination: local,
                    contents: buffer[..length].try_into().unwrap(),
                };
                theirs.handle_input(Input::Receive(Instant::now(), receive)).unwrap();
            }
            () = tokio::time::sleep_until(tokio::time::Instant::from_std(deadline)) => {
                theirs.handle_input(Input::Timeout(Instant::now())).unwrap();
            }
        }
    }
    assert_eq!(app_heard, vec!["hello from the peer".to_owned()]);
    assert_eq!(peer_heard, vec![b"hello from the app".to_vec()]);
    assert_eq!(peer_audio.first(), Some(&PACKET.to_vec()));
    assert_eq!(app_audio.first(), Some(&PACKET.to_vec()));
    assert!(call.farewell("goodbye".into()));
    drop(told);
    let mut farewell_heard = false;
    loop {
        let deadline = loop {
            match theirs.poll_output().unwrap() {
                Output::Timeout(at) => break at,
                Output::Transmit(out) => {
                    socket
                        .send_to(&out.contents, out.destination)
                        .await
                        .unwrap();
                }
                Output::Event(Event::ChannelData(data)) => {
                    farewell_heard |= data.data.to_vec() == b"goodbye".to_vec();
                }
                Output::Event(_) => {}
            }
        };
        tokio::select! {
            () = call.commands.closed() => break,
            received = socket.recv_from(&mut buffer) => {
                let (length, source) = received.unwrap();
                let receive = Receive {
                    proto: Protocol::Udp,
                    source,
                    destination: local,
                    contents: buffer[..length].try_into().unwrap(),
                };
                theirs.handle_input(Input::Receive(Instant::now(), receive)).unwrap();
            }
            () = tokio::time::sleep_until(tokio::time::Instant::from_std(deadline)) => {
                theirs.handle_input(Input::Timeout(Instant::now())).unwrap();
            }
        }
    }
    assert!(
        farewell_heard,
        "the peer heard the farewell before the call let go"
    );
    assert!(call.ended());
    assert!(!call.speak(PACKET.to_vec()));
}

#[tokio::test]
#[ignore = "needs UDP, which the pods sandbox refuses: integration.toml runs it"]
async fn a_call_whose_peer_goes_quiet_says_reconnecting_and_is_live_again_once_it_answers() {
    let (offer, call, mut told) = start("oai-events".into(), Box::new(|_, _| {})).unwrap();
    let socket = UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let local = socket.local_addr().unwrap();
    let mut theirs = peer();
    theirs.add_local_candidate(Candidate::host(local, "udp").unwrap());
    let offer = SdpOffer::from_sdp_string(&offer).unwrap();
    let answer = theirs.sdp_api().accept_offer(offer).unwrap();
    call.answer(answer.to_sdp_string()).await.unwrap();
    let mut path = Vec::new();
    let mut buffer = vec![0; DATAGRAM_BYTES];
    while path != [Heard::Connected, Heard::Reconnecting, Heard::Connected] {
        let quiet = path == [Heard::Connected];
        let deadline = loop {
            match theirs.poll_output().unwrap() {
                Output::Timeout(at) => break at,
                Output::Transmit(out) if !quiet => {
                    socket
                        .send_to(&out.contents, out.destination)
                        .await
                        .unwrap();
                }
                Output::Transmit(_) | Output::Event(_) => {}
            }
        };
        tokio::select! {
            heard = told.recv() => match heard.unwrap() {
                Heard::Closed(reason) => panic!("the call closed: {reason}"),
                Heard::Event(_) => {}
                heard => path.push(heard),
            },
            received = socket.recv_from(&mut buffer) => {
                let (length, source) = received.unwrap();
                if !quiet {
                    let receive = Receive {
                        proto: Protocol::Udp,
                        source,
                        destination: local,
                        contents: buffer[..length].try_into().unwrap(),
                    };
                    theirs.handle_input(Input::Receive(Instant::now(), receive)).unwrap();
                }
            }
            () = tokio::time::sleep_until(tokio::time::Instant::from_std(deadline)) => {
                theirs.handle_input(Input::Timeout(Instant::now())).unwrap();
            }
        }
    }
    assert!(!call.ended());
}

#[tokio::test]
#[ignore = "needs UDP, which the pods sandbox refuses: integration.toml runs it"]
async fn an_answer_whose_candidates_never_answer_ends_the_call_rather_than_connecting_forever() {
    let (offer, call, mut told) = start("oai-events".into(), Box::new(|_, _| {})).unwrap();
    let silent = UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let mut theirs = peer();
    theirs.add_local_candidate(Candidate::host(silent.local_addr().unwrap(), "udp").unwrap());
    let offer = SdpOffer::from_sdp_string(&offer).unwrap();
    let answer = theirs.sdp_api().accept_offer(offer).unwrap();
    call.answer(answer.to_sdp_string()).await.unwrap();
    let heard = told.recv().await;
    assert!(matches!(heard, Some(Heard::Closed(_))), "{heard:?}");
}

#[test]
#[ignore = "needs UDP, which the pods sandbox refuses: integration.toml runs it"]
fn an_answer_refused_as_malformed_leaves_the_offer_open_for_the_right_one() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let (offer, call, _told) = start("oai-events".into(), Box::new(|_, _| {})).unwrap();
    let garbled = runtime.block_on(call.answer("not sdp".into())).unwrap_err();
    assert!(matches!(garbled, Refused::Malformed(_)));
    let mut theirs = peer();
    let local = std::net::UdpSocket::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap();
    theirs.add_local_candidate(Candidate::host(local, "udp").unwrap());
    let offer = SdpOffer::from_sdp_string(&offer).unwrap();
    let answer = theirs
        .sdp_api()
        .accept_offer(offer)
        .unwrap()
        .to_sdp_string();
    runtime.block_on(call.answer(answer.clone())).unwrap();
    let again = runtime.block_on(call.answer(answer)).unwrap_err();
    assert!(matches!(again, Refused::Malformed(why) if why.contains("answer already")));
}

#[test]
#[ignore = "needs UDP, which the pods sandbox refuses: integration.toml runs it"]
fn an_answer_str0m_refuses_while_applying_it_ends_the_call() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let (offer, call, mut told) = start("oai-events".into(), Box::new(|_, _| {})).unwrap();
    let mut theirs = peer();
    let local = std::net::UdpSocket::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap();
    theirs.add_local_candidate(Candidate::host(local, "udp").unwrap());
    let offer = SdpOffer::from_sdp_string(&offer).unwrap();
    let answer = theirs
        .sdp_api()
        .accept_offer(offer)
        .unwrap()
        .to_sdp_string();
    let unsigned: String = answer
        .lines()
        .filter(|line| !line.starts_with("a=fingerprint"))
        .map(|line| format!("{line}\r\n"))
        .collect();
    let refused = runtime.block_on(call.answer(unsigned)).unwrap_err();
    assert!(matches!(refused, Refused::Malformed(why) if why.contains("fingerprint")));
    let closed = runtime.block_on(told.recv());
    assert!(matches!(closed, Some(Heard::Closed(reason)) if reason.contains("fingerprint")));
    let again = runtime.block_on(call.answer(answer)).unwrap_err();
    assert_eq!(again, ended());
}
