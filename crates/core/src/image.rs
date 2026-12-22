//! What an uploaded file really is. Only whole, still JPEG, PNG and WebP images pass, with nothing after their end.

use crate::{Error, Result};

const MIN_SIDE: u32 = 100;
const MAX_SIDE: u32 = 8192;
const MAX_PIXELS: u64 = 16_000_000;

#[derive(Debug, Clone, PartialEq)]
pub struct Info {
    pub content_type: &'static str,
    pub extension: &'static str,
    pub width: u32,
    pub height: u32,
}

fn bad<T>(why: impl Into<String>) -> Result<T> {
    Err(Error::invalid(why))
}

pub fn inspect(data: &[u8]) -> Result<Info> {
    if data.is_empty() {
        return bad("The file is empty.");
    }
    let info = match data {
        [0x89, b'P', b'N', b'G', ..] => png(data)?,
        [0xff, 0xd8, 0xff, ..] => jpeg(data)?,
        [b'R', b'I', b'F', b'F', _, _, _, _, b'W', b'E', b'B', b'P', ..] => webp(data)?,
        _ => return bad("The file is not a JPEG, PNG or WebP image (SVG, scripts, executables and other formats are not accepted)."),
    };
    let (w, h) = (info.width, info.height);
    if w < MIN_SIDE || h < MIN_SIDE {
        return bad(format!("The image is {w} x {h} pixels; at least {MIN_SIDE} x {MIN_SIDE} is needed."));
    }
    if w > MAX_SIDE || h > MAX_SIDE || u64::from(w) * u64::from(h) > MAX_PIXELS {
        return bad(format!("The image is {w} x {h} pixels; at most {MAX_SIDE} x {MAX_SIDE} (and {} megapixels) is accepted.", MAX_PIXELS / 1_000_000));
    }
    Ok(info)
}

fn be32(d: &[u8]) -> u32 {
    d.iter().take(4).fold(0, |n, b| n << 8 | u32::from(*b))
}

fn le(d: &[u8], bytes: usize) -> u32 {
    d.iter().take(bytes).rev().fold(0, |n, b| n << 8 | u32::from(*b))
}

fn crc(d: &[u8]) -> u32 {
    let step = |c: u32, b: &u8| (0..8).fold(c ^ u32::from(*b), |c, _| if c & 1 != 0 { 0xedb8_8320 ^ c >> 1 } else { c >> 1 });
    !d.iter().fold(!0, step)
}

fn png(d: &[u8]) -> Result<Info> {
    let Some(mut rest) = d.strip_prefix(b"\x89PNG\r\n\x1a\n") else { return bad("The PNG file is damaged (bad signature).") };
    let (mut size, mut pixels) = (None, false);
    loop {
        if rest.len() < 12 {
            return bad("The PNG file is truncated.");
        }
        let len = be32(rest) as usize;
        if len > rest.len() - 12 {
            return bad("The PNG file is damaged (a chunk runs past the end).");
        }
        let (kind, data) = (&rest[4..8], &rest[8..8 + len]);
        if crc(&rest[4..8 + len]) != be32(&rest[8 + len..]) {
            return bad(format!("The PNG file is damaged (checksum mismatch in {}).", String::from_utf8_lossy(kind)));
        }
        rest = &rest[12 + len..];
        match (kind, size) {
            (b"IHDR", None) if len == 13 => {
                let (w, h) = (be32(data), be32(&data[4..]));
                if !(1..=1_000_000).contains(&w) || !(1..=1_000_000).contains(&h) {
                    return bad("The PNG file reports impossible dimensions.");
                }
                let depth_fits = match data[9] {
                    0 => matches!(data[8], 1 | 2 | 4 | 8 | 16),
                    2 | 4 | 6 => matches!(data[8], 8 | 16),
                    3 => matches!(data[8], 1 | 2 | 4 | 8),
                    _ => false,
                };
                if !depth_fits || data[10] != 0 || data[11] != 0 || data[12] > 1 {
                    return bad("The PNG file is damaged (invalid header values).");
                }
                size = Some((w, h));
            }
            (_, None) => return bad("The PNG file is damaged (no header first)."),
            (b"IHDR", _) => return bad("The PNG file is damaged (a second header)."),
            (b"acTL", _) => return bad("Animated PNG files are not supported; use a still image."),
            (b"IDAT", _) => pixels = true,
            (b"IEND", Some((width, height))) => {
                if len != 0 || !pixels {
                    return bad("The PNG file is damaged (no image data).");
                }
                if !rest.is_empty() {
                    return bad("The PNG file has extra data after its end, which is not accepted.");
                }
                return Ok(Info { content_type: "image/png", extension: "png", width, height });
            }
            _ => {}
        }
    }
}

fn jpeg(d: &[u8]) -> Result<Info> {
    let (mut pos, mut size, mut scanned) = (2, None, false);
    let at = |i: usize| d.get(i).copied();
    while pos < d.len() {
        if d[pos] != 0xff {
            return bad("The JPEG file is damaged (expected a marker).");
        }
        while at(pos + 1) == Some(0xff) {
            pos += 1;
        }
        let Some(marker) = at(pos + 1) else { break };
        pos += 2;
        match marker {
            0xd9 => {
                let (Some((width, height)), true) = (size, scanned) else { return bad("The JPEG file is damaged (no image data).") };
                if pos != d.len() {
                    return bad("The JPEG file has extra data after its end, which is not accepted.");
                }
                return Ok(Info { content_type: "image/jpeg", extension: "jpg", width, height });
            }
            0x00 | 0x01 | 0xd0..=0xd8 => return bad("The JPEG file is damaged (unexpected marker)."),
            _ => {}
        }
        if pos + 2 > d.len() {
            return bad("The JPEG file is truncated.");
        }
        let segment = usize::from(d[pos]) << 8 | usize::from(d[pos + 1]);
        if segment < 2 || pos + segment > d.len() {
            return bad("The JPEG file is damaged (a segment runs past the end).");
        }
        match marker {
            0xc0..=0xc2 => {
                if segment < 8 || d[pos + 2] != 8 {
                    return bad("The JPEG file uses an unsupported precision.");
                }
                let two = |i: usize| u32::from(d[i]) << 8 | u32::from(d[i + 1]);
                let (h, w) = (two(pos + 3), two(pos + 5));
                if w == 0 || h == 0 || !matches!(d[pos + 7], 1 | 3) {
                    return bad("The JPEG file is damaged or uses an unsupported colour model.");
                }
                size = Some((w, h));
            }
            0xc3 | 0xc5..=0xc7 | 0xc9..=0xcb | 0xcd..=0xcf => return bad("This kind of JPEG (lossless, arithmetic or hierarchical) is not supported by browsers; export it as a normal JPEG."),
            _ => {}
        }
        pos += segment;
        if marker == 0xda {
            if size.is_none() {
                return bad("The JPEG file is damaged (image data before the frame header).");
            }
            scanned = true;
            while pos < d.len() {
                match (d[pos], at(pos + 1)) {
                    (0xff, None) => return bad("The JPEG file is truncated."),
                    (0xff, Some(0x00 | 0xd0..=0xd7)) => pos += 2,
                    (0xff, Some(0xff)) => pos += 1,
                    (0xff, _) => break,
                    _ => pos += 1,
                }
            }
        }
    }
    bad("The JPEG file is truncated (no end marker).")
}

fn webp(d: &[u8]) -> Result<Info> {
    if le(&d[4..], 4) as usize + 8 != d.len() {
        return bad("The WebP file is damaged (its size does not match, or data follows its end).");
    }
    let (mut rest, mut size, mut canvas) = (&d[12..], None, None);
    while !rest.is_empty() {
        if rest.len() < 8 {
            return bad("The WebP file is truncated.");
        }
        let len = le(&rest[4..], 4) as usize;
        let Some(data) = rest.get(8..8 + len) else { return bad("The WebP file is damaged (a chunk runs past the end).") };
        match &rest[..4] {
            b"VP8X" => {
                if len < 10 {
                    return bad("The WebP file is damaged (short header).");
                }
                if data[0] & 2 != 0 {
                    return bad("Animated WebP files are not supported; use a still image.");
                }
                canvas = Some((le(&data[4..], 3) + 1, le(&data[7..], 3) + 1));
            }
            b"ANIM" | b"ANMF" => return bad("Animated WebP files are not supported; use a still image."),
            b"VP8 " => {
                if len < 10 || data[0] & 1 != 0 || data[3..6] != [0x9d, 0x01, 0x2a] {
                    return bad("The WebP file is damaged (bad lossy frame).");
                }
                size = Some((le(&data[6..], 2) & 0x3fff, le(&data[8..], 2) & 0x3fff));
            }
            b"VP8L" => {
                if len < 5 || data[0] != 0x2f {
                    return bad("The WebP file is damaged (bad lossless frame).");
                }
                let bits = le(&data[1..], 4);
                size = Some(((bits & 0x3fff) + 1, (bits >> 14 & 0x3fff) + 1));
            }
            _ => {}
        }
        let Some(next) = rest.get(8 + len + (len & 1)..) else { return bad("The WebP file is damaged (no image data).") };
        rest = next;
    }
    match size {
        Some((width, height)) if width > 0 && height > 0 => {
            if canvas.is_some_and(|c| c != (width, height)) {
                return bad("The WebP file is damaged (canvas and image sizes differ).");
            }
            Ok(Info { content_type: "image/webp", extension: "webp", width, height })
        }
        _ => bad("The WebP file is damaged (no image data)."),
    }
}
