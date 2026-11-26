//! The C library functions a grammar's scanner calls that arborium's wasm sysroot leaves undefined, each behind its
//! own feature: `build.py` turns on exactly the ones a module's link names.
macro_rules! byte_class {
    ($feature:literal, $name:ident, $test:expr) => {
        #[cfg(feature = $feature)]
        #[unsafe(no_mangle)]
        pub extern "C" fn $name(c: i32) -> i32 {
            let test: fn(u8) -> bool = $test;
            i32::from(u8::try_from(c).is_ok_and(test))
        }
    };
}

macro_rules! byte_map {
    ($feature:literal, $name:ident, $map:expr) => {
        #[cfg(feature = $feature)]
        #[unsafe(no_mangle)]
        pub extern "C" fn $name(c: i32) -> i32 {
            let map: fn(u8) -> u8 = $map;
            u8::try_from(c).map_or(c, |byte| i32::from(map(byte)))
        }
    };
}

macro_rules! wide_class {
    ($feature:literal, $name:ident, $test:expr) => {
        #[cfg(feature = $feature)]
        #[unsafe(no_mangle)]
        pub extern "C" fn $name(c: u32) -> i32 {
            let test: fn(char) -> bool = $test;
            i32::from(char::from_u32(c).is_some_and(test))
        }
    };
}

macro_rules! wide_map {
    ($feature:literal, $name:ident, $map:expr) => {
        #[cfg(feature = $feature)]
        #[unsafe(no_mangle)]
        pub extern "C" fn $name(c: u32) -> u32 {
            let map: fn(char) -> Option<char> = $map;
            char::from_u32(c).and_then(map).map_or(c, u32::from)
        }
    };
}

byte_class!("c-isalpha", isalpha, |b| b.is_ascii_alphabetic());
byte_class!("c-isalnum", isalnum, |b| b.is_ascii_alphanumeric());
byte_class!("c-isdigit", isdigit, |b| b.is_ascii_digit());
byte_class!("c-isxdigit", isxdigit, |b| b.is_ascii_hexdigit());
byte_class!("c-isspace", isspace, |b| b.is_ascii_whitespace()
    | (b == 0x0b));
byte_class!("c-isupper", isupper, |b| b.is_ascii_uppercase());
byte_class!("c-islower", islower, |b| b.is_ascii_lowercase());
byte_class!("c-ispunct", ispunct, |b| b.is_ascii_punctuation());
byte_class!("c-isprint", isprint, |b| b.is_ascii_graphic() | (b == b' '));
byte_class!("c-isgraph", isgraph, |b| b.is_ascii_graphic());
byte_class!("c-iscntrl", iscntrl, |b| b.is_ascii_control());
byte_map!("c-tolower", tolower, |b| b.to_ascii_lowercase());
byte_map!("c-toupper", toupper, |b| b.to_ascii_uppercase());
wide_class!("c-iswalpha", iswalpha, char::is_alphabetic);
wide_class!("c-iswalnum", iswalnum, char::is_alphanumeric);
wide_class!("c-iswdigit", iswdigit, |c| c.is_ascii_digit());
wide_class!("c-iswxdigit", iswxdigit, |c| c.is_ascii_hexdigit());
wide_class!("c-iswspace", iswspace, char::is_whitespace);
wide_class!("c-iswupper", iswupper, char::is_uppercase);
wide_class!("c-iswlower", iswlower, char::is_lowercase);
wide_class!("c-iswpunct", iswpunct, |c| {
    !(c.is_alphanumeric() | c.is_whitespace() | c.is_control())
});
wide_map!("c-towlower", towlower, |c| c.to_lowercase().next());
wide_map!("c-towupper", towupper, |c| c.to_uppercase().next());
