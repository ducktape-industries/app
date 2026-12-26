//! A page read over a web of fixed answers: what its tags, its charset, its redirects and its
//! picture become, which addresses are asked for it, and which never are.
use std::collections::BTreeMap;
use std::io::Cursor;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use futures::StreamExt;
use image::{DynamicImage, ImageFormat, Rgba, RgbaImage};
use url::Url;

use crate::web::{Answer, Web};
use crate::{Page, internet, web};

const PAGE: &str = "https://example.com/post";
const PIECE: usize = 1 << 16;

struct Site {
    status: u16,
    location: Option<&'static str>,
    content_type: &'static str,
    body: Vec<u8>,
}

fn answers(status: u16, content_type: &'static str, body: &[u8]) -> Site {
    Site {
        status,
        location: None,
        content_type,
        body: body.to_vec(),
    }
}

fn html(body: &str) -> Site {
    answers(200, "text/html; charset=utf-8", body.as_bytes())
}

fn moved(to: &'static str) -> Site {
    Site {
        location: Some(to),
        ..answers(302, "", b"")
    }
}

fn picture(width: u32, height: u32, color: [u8; 4]) -> Vec<u8> {
    let drawn = RgbaImage::from_pixel(width, height, Rgba(color));
    let mut bytes = Cursor::new(Vec::new());
    DynamicImage::ImageRgba8(drawn)
        .write_to(&mut bytes, ImageFormat::Png)
        .unwrap();
    bytes.into_inner()
}

fn titled(title: &str) -> String {
    format!(r#"<html><head><meta property="og:title" content="{title}"></head></html>"#)
}

fn pictured(title: &str, at: &str) -> String {
    format!(
        r#"{}<meta property="og:image" content="{at}">"#,
        titled(title)
    )
}

#[derive(Default)]
struct Sites {
    sites: BTreeMap<String, Site>,
    asked: Mutex<Vec<String>>,
    read: Arc<AtomicUsize>,
}

impl Sites {
    fn of<const N: usize>(sites: [(&str, Site); N]) -> Self {
        let sites = sites.into_iter();
        Self {
            sites: sites.map(|(at, site)| (at.to_owned(), site)).collect(),
            ..Self::default()
        }
    }

    async fn said(&self) -> Option<Page> {
        self.said_at(PAGE).await
    }

    async fn said_at(&self, address: &str) -> Option<Page> {
        web::read(self, address).await
    }

    fn asked(&self) -> Vec<String> {
        self.asked.lock().unwrap().clone()
    }
}

impl Web for Sites {
    async fn open(&self, at: &Url, _accept: &'static str) -> Option<Answer> {
        self.asked.lock().unwrap().push(at.to_string());
        let site = self.sites.get(at.as_str())?;
        let pieces: Vec<Vec<u8>> = site.body.chunks(PIECE).map(<[u8]>::to_vec).collect();
        let read = self.read.clone();
        let pieces = futures::stream::iter(pieces).map(move |piece| {
            read.fetch_add(piece.len(), Ordering::Relaxed);
            Ok(piece)
        });
        Some(Answer {
            status: site.status,
            location: site.location.map(str::to_owned),
            content_type: site.content_type.to_owned(),
            pieces: pieces.boxed(),
        })
    }
}

#[tokio::test]
async fn a_page_says_its_title_description_and_picture() {
    let page = r#"<!doctype html><html><head>
        <title>Not this one</title>
        <!-- <meta property="og:title" content="Nor this one"> -->
        <meta property="og:title" content="Tea &amp; biscuits">
        <meta property="og:title" content="A second title">
        <meta name="og:description" content="  Two
            lines ">
        <meta property="og:image" content="/cover.png">
    </head></html>"#;
    let cover = answers(200, "image/png", &picture(1440, 720, [200, 10, 10, 255]));
    let sites = Sites::of([(PAGE, html(page)), ("https://example.com/cover.png", cover)]);
    let said = sites.said().await.unwrap();
    assert_eq!(said.title, "Tea & biscuits");
    assert_eq!(said.description.as_deref(), Some("Two lines"));
    let picture = said.picture.unwrap();
    assert_eq!((picture.width, picture.height), (720, 360));
    let drawn = image::load_from_memory_with_format(&picture.jpeg, ImageFormat::Jpeg).unwrap();
    assert_eq!((drawn.width(), drawn.height()), (720, 360));
}

#[tokio::test]
async fn a_small_picture_keeps_its_size_and_a_clear_one_is_drawn_on_white() {
    let clear = answers(200, "", &picture(40, 30, [0, 0, 0, 0]));
    let sites = Sites::of([
        (PAGE, html(&pictured("Clear", "https://cdn.example/a.png"))),
        ("https://cdn.example/a.png", clear),
    ]);
    let picture = sites.said().await.unwrap().picture.unwrap();
    assert_eq!((picture.width, picture.height), (40, 30));
    let drawn = image::load_from_memory(&picture.jpeg).unwrap().to_rgb8();
    assert!(drawn.pixels().all(|pixel| pixel.0.iter().all(|&c| c > 250)));
}

#[tokio::test]
async fn a_picture_that_is_none_leaves_the_words() {
    let mut vast = picture(1, 1, [0; 4]);
    vast.resize((8 << 20) + 1, 0);
    for cover in [
        answers(404, "", b"gone"),
        answers(200, "image/png", b"<svg/>"),
        answers(200, "image/png", &vast),
    ] {
        let sites = Sites::of([
            (PAGE, html(&pictured("Words alone", "/cover.png"))),
            ("https://example.com/cover.png", cover),
        ]);
        let said = sites.said().await.unwrap();
        assert_eq!(said.title, "Words alone");
        assert_eq!(said.picture, None);
    }
}

#[tokio::test]
async fn each_redirect_is_asked_anew_and_a_circle_of_them_ends() {
    let sites = Sites::of([
        (PAGE, moved("/new?from=post")),
        (
            "https://example.com/new?from=post",
            moved("https://www.example.com/new"),
        ),
        ("https://www.example.com/new", html(&titled("Moved"))),
    ]);
    assert_eq!(sites.said().await.unwrap().title, "Moved");
    let asked = [
        PAGE,
        "https://example.com/new?from=post",
        "https://www.example.com/new",
    ];
    assert_eq!(sites.asked(), asked);
    let circle = Sites::of([(PAGE, moved(PAGE))]);
    assert_eq!(circle.said().await, None);
    assert_eq!(circle.asked().len(), 21);
}

#[tokio::test]
async fn what_a_page_names_over_http_is_asked_over_https() {
    let cover = answers(200, "image/png", &picture(4, 4, [9, 9, 9, 255]));
    let sites = Sites::of([
        (PAGE, moved("http://www.example.com/")),
        (
            "https://www.example.com/",
            html(&pictured("Safe", "http://cdn.example/a.png")),
        ),
        ("https://cdn.example/a.png", cover),
    ]);
    assert!(sites.said().await.unwrap().picture.is_some());
    assert!(sites.asked().iter().all(|at| at.starts_with("https://")));
}

#[tokio::test]
async fn a_name_and_password_in_an_address_are_not_sent() {
    let sites = Sites::of([(PAGE, html(&titled("Open")))]);
    let said = sites.said_at("https://who:secret@example.com/post").await;
    assert_eq!(said.unwrap().title, "Open");
    assert_eq!(sites.asked(), [PAGE]);
}

#[tokio::test]
async fn nothing_of_the_readers_own_network_is_asked() {
    for private in [
        "https://127.0.0.1/",
        "https://192.168.0.1/admin",
        "https://[fd00::1]/",
        "https://router.localhost/",
        "file:///etc/passwd",
    ] {
        let sites = Sites::of([(PAGE, moved(private)), (private, html(&titled("Inside")))]);
        assert_eq!(sites.said().await, None);
        assert_eq!(sites.said_at(private).await, None);
        assert_eq!(sites.asked(), [PAGE]);
        let page = html(&pictured("Outside", private));
        let sites = Sites::of([(PAGE, page), (private, answers(200, "", b""))]);
        assert_eq!(sites.said().await.unwrap().picture, None);
        assert_eq!(sites.asked(), [PAGE]);
    }
}

#[test]
fn a_name_leads_to_its_public_addresses_alone() {
    let at = |address: &str| address.parse::<SocketAddr>().unwrap();
    let named = vec![
        at("192.168.0.7:443"),
        at("93.184.215.14:443"),
        at("[::1]:443"),
        at("[2606:2800:21f:cb07:6820:80da:af6b:8b2c]:443"),
    ];
    let public = [named[1], named[3]];
    assert_eq!(internet::public(named), public);
}

#[tokio::test]
async fn a_page_that_cannot_be_read_or_names_no_title_says_nothing() {
    let untitled = html("<title>Only a title tag</title>");
    let blank = html(&titled("   "));
    let file = answers(200, "application/pdf", b"%PDF");
    let gone = answers(404, "text/html", titled("Gone").as_bytes());
    for site in [untitled, blank, file, gone] {
        assert_eq!(Sites::of([(PAGE, site)]).said().await, None);
    }
    assert_eq!(Sites::default().said().await, None);
    assert_eq!(Sites::default().said_at("not an address").await, None);
}

#[tokio::test]
async fn a_page_is_read_by_the_charset_its_server_or_the_page_itself_names() {
    let (korean, _, _) = encoding_rs::EUC_KR.encode("제목");
    let page = |declared: &str| {
        let mut page = declared.as_bytes().to_vec();
        page.extend(br#"<meta property="og:title" content=""#);
        page.extend(korean.iter());
        page.extend(br#"">"#);
        page
    };
    let by_its_server = answers(200, "text/html; charset=EUC-KR", &page(""));
    let by_itself = answers(200, "text/html", &page(r#"<meta charset="euc-kr">"#));
    for site in [by_its_server, by_itself] {
        let said = Sites::of([(PAGE, site)]).said().await;
        assert_eq!(said.unwrap().title, "제목");
    }
}

#[tokio::test]
async fn an_endless_page_is_read_no_further_than_its_first_megabyte() {
    let mut endless = titled("First").into_bytes();
    endless.resize(3 << 20, b' ');
    let sites = Sites::of([(PAGE, answers(200, "text/html", &endless))]);
    assert_eq!(sites.said().await.unwrap().title, "First");
    assert!(sites.read.load(Ordering::Relaxed) <= (1 << 20) + PIECE);
}

#[tokio::test]
async fn a_long_title_is_cut_and_says_so() {
    let sites = Sites::of([(PAGE, html(&titled(&"가".repeat(300))))]);
    let cut = format!("{}…", "가".repeat(200));
    assert_eq!(sites.said().await.unwrap().title, cut);
}
