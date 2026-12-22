//! Text as .NET sees it: lengths in UTF-16 units, searches that ignore case and accents.

use sha2::{Digest, Sha256};
use unicode_normalization::{char::is_combining_mark, UnicodeNormalization};

pub fn len16(text: &str) -> usize {
    text.encode_utf16().count()
}

/// At most `max` UTF-16 units, never cutting a character.
pub fn clip(text: &str, max: usize) -> &str {
    let mut units = 0;
    let end = text.char_indices().find(|(_, c)| {
        units += c.len_utf16();
        units > max
    });
    end.map_or(text, |(i, _)| &text[..i])
}

/// Lower case, without accents.
pub fn fold(text: &str) -> String {
    text.nfd().filter(|c| !is_combining_mark(*c)).flat_map(char::to_lowercase).collect()
}

pub fn contains(text: Option<&str>, part: &str) -> bool {
    text.is_some_and(|t| fold(t).contains(&fold(part)))
}

pub fn same(a: &str, b: &str) -> bool {
    a.trim().to_uppercase() == b.trim().to_uppercase()
}

/// As .NET's OrdinalIgnoreCase sorts.
pub fn order_key(text: &str) -> Vec<u16> {
    text.chars().flat_map(char::to_uppercase).collect::<String>().encode_utf16().collect()
}

pub fn sha256(data: &[u8]) -> String {
    Sha256::digest(data).iter().map(|b| format!("{b:02x}")).collect()
}
