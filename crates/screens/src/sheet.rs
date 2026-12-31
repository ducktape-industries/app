//! Many screens on few sheets, none larger than whoever looks at one gets to see whole.
use anyhow::Result;
use image::{RgbaImage, imageops};

const WIDE: u32 = 1568;
/// A network that bounds what one read may spend, as each does once it is founded, refuses its agents a
/// picture much larger than this.
const TALL: u32 = 1200;
const GAP: u32 = 16;
/// Neither a light page's ground nor a dark one's, so that the edge of each is seen.
const GROUND: [u8; 4] = [0xdc, 0xdc, 0xdc, 0xff];
pub const LABEL: f32 = 20.;

pub struct Sheet<'a> {
    pub picture: RgbaImage,
    pub names: Vec<&'a str>,
}

/// The size a screen is laid down in: two wide ones or six phones a row.
fn laid(picture: &RgbaImage) -> (u32, u32) {
    let a_row = if picture.width() > picture.height() {
        2
    } else {
        6
    };
    let width = (WIDE - GAP * (a_row + 1)) / a_row;
    let most = TALL - 2 * GAP - LABEL as u32;
    let height = width * picture.height() / picture.width();
    if height > most {
        return (most * picture.width() / picture.height(), most);
    }
    (width, height)
}

pub fn of<'a>(
    drawn: &[(&'a str, RgbaImage)],
    label: impl Fn(&str, f32) -> Result<RgbaImage>,
) -> Result<Vec<Sheet<'a>>> {
    let mut sheets: Vec<Sheet> = Vec::new();
    let (mut left, mut top, mut row) = (GAP, GAP, 0);
    for (name, picture) in drawn {
        let (width, height) = laid(picture);
        let needs = height + LABEL as u32 + GAP;
        if left + width + GAP > WIDE {
            (left, top, row) = (GAP, top + row, 0);
        }
        if sheets.is_empty() || top + needs > TALL {
            sheets.push(Sheet {
                picture: RgbaImage::from_pixel(WIDE, TALL, image::Rgba(GROUND)),
                names: Vec::new(),
            });
            (left, top, row) = (GAP, GAP, 0);
        }
        let sheet = sheets.last_mut().expect("one was just begun");
        let words = label(name, width as f32)?;
        let words = imageops::resize(&words, width, LABEL as u32, imageops::FilterType::Triangle);
        let small = imageops::resize(picture, width, height, imageops::FilterType::Lanczos3);
        imageops::replace(&mut sheet.picture, &words, left.into(), top.into());
        imageops::replace(
            &mut sheet.picture,
            &small,
            left.into(),
            i64::from(top + LABEL as u32),
        );
        sheet.names.push(name);
        (left, row) = (left + width + GAP, row.max(needs));
    }
    for sheet in &mut sheets {
        let end = sheet
            .picture
            .rows()
            .rposition(|mut row| row.any(|pixel| pixel.0 != GROUND));
        let end = (end.map_or(0, |end| end as u32 + 1) + GAP).min(TALL);
        sheet.picture = imageops::crop_imm(&sheet.picture, 0, 0, WIDE, end).to_image();
    }
    Ok(sheets)
}
