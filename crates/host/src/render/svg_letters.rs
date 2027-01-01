//! Which face each letter of a view's SVG is set in: one the app carries, as in the app's own text,
//! and one of the computer's past those. So a picture's words look alike on every device, on a page
//! in a browser and on a phone too, where an SVG gets none of the faces there are.
use crate::fonts;
use skrifa::raw::{TableProvider, tables::head::Flags};
use skrifa::{FontRef, MetadataProvider};
use std::collections::{BTreeSet, HashMap};
use std::iter;
use std::sync::{Arc, LazyLock, Mutex, PoisonError};
use usvg::fontdb::{Database, Family, ID, Query, Source, Stretch, Style, Weight};
use usvg::{FontResolver, roxmltree::Document};

static CARRIED: LazyLock<Arc<Database>> = LazyLock::new(|| {
    let mut faces = Database::new();
    for face in fonts::BUNDLED_FACES {
        faces.load_font_source(Source::Binary(Arc::new(*face)));
    }
    Arc::new(faces)
});

/// Those, each known as it is there, then the computer's, which take a while to find.
static ALL: LazyLock<Arc<Database>> = LazyLock::new(|| {
    let mut faces = Database::clone(&CARRIED);
    faces.load_system_fonts();
    Arc::new(faces)
});

/// Has letters looked for in all of them. Each of `faces` is known there as it was, so what is set
/// already stays.
fn look_in_all(faces: &mut Arc<Database>) {
    if faces.len() < ALL.len() {
        *faces = Arc::clone(&ALL);
    }
}

/// The letters of `picture`: those some face here has, and those none has.
pub(super) fn letters_of(picture: &Document) -> (BTreeSet<char>, BTreeSet<char>) {
    let letters: BTreeSet<char> = { picture.descendants() }
        .filter(|part| part.is_text())
        .filter_map(|words| words.text())
        .flat_map(str::chars)
        .filter(|letter| !letter.is_ascii_whitespace())
        .collect();
    let set = Set {
        weight: Weight::NORMAL,
        style: Style::Normal,
    };
    letters.into_iter().partition(|letter| {
        let mut faces = Arc::clone(&CARRIED);
        let is_carried = faces.faces().any(|face| has(&faces, face.id, *letter));
        is_carried
            || set
                .face_for(*letter, fonts::FAMILY_UI, &mut faces)
                .is_some()
    })
}

/// `picture` with nothing to see in place of `letters`, which no face has: usvg would show an empty box
/// for one and look for none of the letters after it. What takes its place is a letter still, so a
/// picture that places each of its letters places the others as before. A name in the picture that has
/// one changes alike wherever it stands.
pub(super) fn without(letters: &BTreeSet<char>, picture: &str) -> String {
    const NOTHING: &str = "\u{200b}";
    let mut shown = picture.replace(|letter: char| letters.contains(&letter), NOTHING);
    // Each letter is looked for in the whole picture, photos and all, so only where any stands so.
    if !shown.contains("&#") {
        return shown;
    }
    for letter in letters.iter().copied().map(u32::from) {
        for by_number in [
            format!("&#{letter};"),
            format!("&#x{letter:x};"),
            format!("&#x{letter:X};"),
        ] {
            shown = shown.replace(&by_number, NOTHING);
        }
    }
    shown
}

/// The faces of a picture that has `letters`.
pub(super) fn faces(letters: BTreeSet<char>) -> FontResolver<'static> {
    let named = FontResolver::default_font_selector();
    FontResolver {
        select_font: Box::new(move |asked, faces| {
            if faces.is_empty() {
                *faces = Arc::clone(&CARRIED);
            }
            let set = Set {
                weight: Weight(asked.weight()),
                style: match asked.style() {
                    usvg::FontStyle::Normal => Style::Normal,
                    usvg::FontStyle::Italic => Style::Italic,
                    usvg::FontStyle::Oblique => Style::Oblique,
                },
            };
            let first = asked.families().first().and_then(|family| match family {
                usvg::FontFamily::Named(name) => set.face(&fonts::app_family(&name.into()), faces),
                _ => None,
            });
            first.or_else(|| {
                look_in_all(faces);
                named(asked, faces).or_else(|| set.face(fonts::FAMILY_UI, faces))
            })
        }),
        select_fallback: Box::new(move |letter, tried, faces| {
            instead(
                iter::once(letter).chain(letters.iter().copied()),
                tried,
                faces,
            )
        }),
    }
}

/// How the letters of a text are set, whatever their face.
struct Set {
    weight: Weight,
    style: Style,
}

impl Set {
    fn face(&self, family: &str, faces: &Database) -> Option<ID> {
        faces.query(&Query {
            families: &[Family::Name(family)],
            weight: self.weight,
            stretch: Stretch::Normal,
            style: self.style,
        })
    }

    /// The face for `letter` in a text in `family` that lacks it: of the families the app's own text
    /// falls back to, in their order, else any.
    fn face_for(&self, letter: char, family: &str, faces: &mut Arc<Database>) -> Option<ID> {
        let chain = fonts::fallbacks_for(family);
        let named = chain.fallback_list().iter().find_map(|family| {
            let face = self.face(family, faces).or_else(|| {
                look_in_all(faces);
                self.face(family, faces)
            });
            face.filter(|face| has(faces, *face, letter))
        });
        named.or_else(|| {
            look_in_all(faces);
            { faces.faces().map(|face| face.id) }.find(|face| has(faces, *face, letter))
        })
    }
}

/// A face for the first of `letters` that none of the `tried` has, if there is one. usvg asks till it
/// has all glyphs or there is no such face. For a mark it has no glyph for it names the letter under
/// it, whose face was tried, so the other letters of the picture come after that one.
fn instead(
    mut letters: impl Iterator<Item = char>,
    tried: &[ID],
    faces: &mut Arc<Database>,
) -> Option<ID> {
    let first = faces.face(*tried.first()?)?;
    let family = first.families.first()?.0.clone();
    let set = Set {
        weight: first.weight,
        style: first.style,
    };
    letters.find_map(
        |letter| match tried.iter().any(|face| has(faces, *face, letter)) {
            true => None,
            false => set.face_for(letter, &family, faces),
        },
    )
}

/// The first and the last of each row of letters a face has.
type Rows = Vec<[u32; 2]>;

/// Whether `face` has `letter`. A face is read once, for all its letters: opening a file of the
/// computer's takes longer than setting a text in it.
fn has(faces: &Database, face: ID, letter: char) -> bool {
    static READ: LazyLock<Mutex<HashMap<ID, Rows>>> = LazyLock::new(Mutex::default);
    let mut read = READ.lock().unwrap_or_else(PoisonError::into_inner);
    let rows = read.entry(face).or_insert_with(|| rows(faces, face));
    let letter = u32::from(letter);
    let begun = &rows[..rows.partition_point(|[from, _]| *from <= letter)];
    begun.last().is_some_and(|[_, to]| letter <= *to)
}

/// Nothing for a face that says it only stands in for what has no face, as the one of a Mac with a box
/// for each letter does.
fn rows(faces: &Database, face: ID) -> Rows {
    let read = |file: &[u8], index| {
        let face = FontRef::from_index(file, index).ok()?;
        let flags = face.head().map(|head| head.flags()).unwrap_or_default();
        if flags.contains(Flags::LAST_RESORT_FONT) {
            return None;
        }
        let mut letters: Vec<u32> = { face.charmap().mappings() }
            .map(|(letter, _)| letter)
            .collect();
        letters.sort_unstable();
        let mut rows = Rows::new();
        for letter in letters {
            match rows.last_mut() {
                Some([_, to]) if *to + 1 >= letter => *to = letter,
                _ => rows.push([letter; 2]),
            }
        }
        Some(rows)
    };
    faces
        .with_face_data(face, read)
        .flatten()
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::{ALL, CARRIED, faces, has};
    use crate::render::svg_check::parse;
    use resvg::tiny_skia::{Pixmap, Transform};
    use unicode_segmentation::UnicodeSegmentation;

    fn drawn(set: &str, words: &str) -> Vec<u8> {
        let svg = format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="90" height="30"><text x="2" y="22" font-size="20" {set}>{words}</text></svg>"#
        );
        let tree = parse(svg.as_bytes()).unwrap();
        let mut drawn = Pixmap::new(90, 30).unwrap();
        resvg::render(&tree, Transform::identity(), &mut drawn.as_mut());
        drawn.take()
    }

    const UI: &str = r#"font-family="Instrument Sans""#;
    const HANGUL: &str = r#"font-family="Pretendard""#;

    #[test]
    fn a_letter_its_face_lacks_is_set_in_the_apps_other_face_as_heavy() {
        let [normal, heavy] = [400, 600].map(|weight| {
            let set = |face| drawn(&format!(r#"{face} font-weight="{weight}""#), "안녕");
            assert_eq!(set(UI), set(HANGUL), "{weight}");
            set(UI)
        });
        assert_ne!(normal, heavy);
    }

    /// The first of `letters` that no face here has.
    fn nowhere(mut letters: impl Iterator<Item = char>) -> char {
        let lacks = |letter: &char| !ALL.faces().any(|face| has(&ALL, face.id, *letter));
        letters.find(lacks).unwrap()
    }

    #[test]
    fn a_letter_no_face_has_is_left_out_and_those_after_it_are_not() {
        let one = nowhere('\u{100000}'..);
        let other = nowhere('\u{100100}'..);
        let by_number = format!("&#{};&#x{:x};", one as u32, other as u32);
        for words in [one.to_string(), format!("{one}{other}"), by_number] {
            let left_out = drawn(UI, &words);
            assert!(left_out.iter().all(|part| *part == 0), "{words:?}");
            assert_eq!(drawn(UI, &format!("{words}안")), drawn(HANGUL, "안"));
            // Two letters its face draws as one.
            assert_eq!(drawn(UI, &format!("fi{words}")), drawn(UI, "fi"));
        }
        let as_a_picture = format!("{one}\u{fe0f}안");
        assert_eq!(drawn(UI, &as_a_picture), drawn(HANGUL, "안"));
    }

    #[test]
    fn a_mark_no_face_has_is_left_out_of_its_letter() {
        // A mark is part of the letter before it. All the rarer ones, since a computer may have the
        // faces of every script but the newest.
        let is_mark = |mark: &char| format!("A{mark}").graphemes(true).count() == 1;
        let mark = nowhere({ '\u{10000}'..='\u{1ffff}' }.filter(is_mark));
        let letter = nowhere('\u{100000}'..);
        assert_eq!(drawn(UI, &format!("A{mark}")), drawn(UI, "A"));
        assert_eq!(drawn(UI, &format!("{letter}{mark}안")), drawn(HANGUL, "안"));
    }

    #[test]
    fn a_mark_is_looked_for_past_the_faces_that_have_its_letter() {
        // Its letter is in all the faces, and the mark in those for code in Korean alone.
        let (letter, mark) = ('A', '\u{31f}');
        assert_ne!(drawn(UI, &format!("{letter}{mark}")), drawn(UI, "A"));
        let resolver = faces([letter, mark].into());
        let mut all = CARRIED.clone();
        let mut tried = vec![all.faces().next().unwrap().id];
        while let Some(face) = (resolver.select_fallback)(letter, &tried, &mut all) {
            tried.push(face);
        }
        assert_eq!(tried.len(), 2);
    }

    #[test]
    fn a_face_nobody_has_is_one_of_the_apps() {
        let letters = drawn(r#"font-family="Nobody Has This""#, "Ag");
        assert!(letters.iter().any(|part| *part != 0));
    }
}
