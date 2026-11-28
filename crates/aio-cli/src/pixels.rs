//! PNG read, scaled and written: an app's own icon and splash made into
//! each package's sizes, a window's screenshots compared (`ax shot`).
//! flate2, which ax has anyway, inflates and deflates; the rest is the PNG
//! format's own rules, so no image library is built for it.
use std::io::{Read, Write};

/// RGBA pixels, row after row, 4 bytes each.
#[derive(Clone, Debug, PartialEq)]
pub struct Image {
    pub w: u32,
    pub h: u32,
    pub px: Vec<u8>,
}

/// The largest image read: 64 M pixels (256 MB).
const MAX_PIXELS: u64 = 64 << 20;

impl Image {
    /// `w` by `h` of the colour `rgba`.
    pub fn filled(w: u32, h: u32, rgba: [u8; 4]) -> Image {
        Image { w, h, px: rgba.repeat(w as usize * h as usize) }
    }

    /// The pixel at `x`, `y`.
    pub fn at(&self, x: u32, y: u32) -> [u8; 4] {
        let i = (y as usize * self.w as usize + x as usize) * 4;
        [self.px[i], self.px[i + 1], self.px[i + 2], self.px[i + 3]]
    }
}

/// `png` as RGBA: every colour type and bit depth, interlaced or not
/// (16-bit samples rounded to 8), transparency (`tRNS`) applied.
pub fn decode(png: &[u8]) -> Result<Image, String> {
    let body = png.strip_prefix(b"\x89PNG\r\n\x1a\n").ok_or("no PNG signature")?;
    let (mut head, mut palette, mut trns, mut idat) = (None, &[][..], &[][..], Vec::new());
    let mut at = 0;
    while let Some(len) = body.get(at..at + 4) {
        let len = u32::from_be_bytes(len.try_into().unwrap_or_default()) as usize;
        let kind = body.get(at + 4..at + 8).ok_or("a PNG cut short")?;
        let data = body.get(at + 8..(at + 8).saturating_add(len)).ok_or("a PNG cut short")?;
        match kind {
            b"IHDR" if data.len() == 13 => head = Some(data),
            b"PLTE" => palette = data,
            b"tRNS" => trns = data,
            b"IDAT" => idat.extend_from_slice(data),
            b"IEND" => break,
            _ => {}
        }
        at += 12 + len;
    }
    let h = head.ok_or("a PNG without its header")?;
    let be = |i: usize| u32::from_be_bytes([h[i], h[i + 1], h[i + 2], h[i + 3]]);
    let (w, ht, depth, color, interlaced) = (be(0), be(4), h[8], h[9], h[12] == 1);
    let channels = match (color, depth) {
        (0, 1 | 2 | 4 | 8 | 16) | (3, 1 | 2 | 4 | 8) => 1,
        (2 | 4 | 6, 8 | 16) => [0, 0, 3, 0, 2, 0, 4][color as usize],
        _ => return Err(format!("a PNG of colour type {color} at {depth} bits is not one")),
    };
    if w == 0 || ht == 0 || u64::from(w) * u64::from(ht) > MAX_PIXELS {
        return Err(format!("a PNG of {w}×{ht} px: at most {} M pixels", MAX_PIXELS >> 20));
    }
    if color == 3 && palette.is_empty() {
        return Err("a palette PNG without its palette".into());
    }
    let bits = usize::from(depth) * channels;
    let passes: &[(u32, u32, u32, u32)] = match interlaced {
        false => &[(0, 0, 1, 1)],
        true => &[(0, 0, 8, 8), (4, 0, 8, 8), (0, 4, 4, 8), (2, 0, 4, 4), (0, 2, 2, 4), (1, 0, 2, 2), (0, 1, 1, 2)],
    };
    let size =
        |p: &(u32, u32, u32, u32)| ((w.saturating_sub(p.0)).div_ceil(p.2), (ht.saturating_sub(p.1)).div_ceil(p.3));
    let expected: usize = passes
        .iter()
        .map(size)
        .filter(|(pw, ph)| *pw > 0 && *ph > 0)
        .map(|(pw, ph)| (1 + (pw as usize * bits).div_ceil(8)) * ph as usize)
        .sum();
    let mut raw = Vec::with_capacity(expected);
    flate2::read::ZlibDecoder::new(&idat[..])
        .take(expected as u64)
        .read_to_end(&mut raw)
        .map_err(|e| format!("a PNG's pixels: {e}"))?;
    if raw.len() < expected {
        return Err("a PNG's pixels cut short".into());
    }
    // A sample's value: `bits` wide at bit `i` of `row`.
    let sample = |row: &[u8], i: usize| -> u16 {
        match depth {
            16 => u16::from_be_bytes([row[i / 8], row[i / 8 + 1]]),
            8 => u16::from(row[i / 8]),
            d => u16::from(row[i / 8] >> (8 - d as usize - i % 8)) & ((1 << d) - 1),
        }
    };
    let to8 = |v: u16| match depth {
        16 => ((u32::from(v) * 255 + 32767) / 65535) as u8,
        d => (u32::from(v) * 255 / ((1 << d) - 1)) as u8,
    };
    let key = |i: usize| trns.get(i * 2..i * 2 + 2).map(|b| u16::from_be_bytes([b[0], b[1]]));
    let mut img = Image::filled(w, ht, [0; 4]);
    let mut rest = &raw[..];
    for p in passes {
        let (pw, ph) = size(p);
        if pw == 0 || ph == 0 {
            continue;
        }
        let stride = (pw as usize * bits).div_ceil(8);
        let mut prev = vec![0u8; stride];
        for y in 0..ph {
            let (line, more) = rest.split_at(stride + 1);
            rest = more;
            let mut row = line[1..].to_vec();
            unfilter(line[0], &mut row, &prev, bits.div_ceil(8))?;
            for x in 0..pw {
                let s = |c: usize| sample(&row, (x as usize * channels + c) * usize::from(depth));
                let rgba = match color {
                    0 => {
                        let g = s(0);
                        [to8(g), to8(g), to8(g), if key(0) == Some(g) { 0 } else { 255 }]
                    }
                    2 => {
                        let rgb = [s(0), s(1), s(2)];
                        let clear = (0..3).all(|c| key(c) == Some(rgb[c]));
                        [to8(rgb[0]), to8(rgb[1]), to8(rgb[2]), if clear { 0 } else { 255 }]
                    }
                    3 => {
                        let i = usize::from(s(0));
                        let c = palette.get(i * 3..i * 3 + 3).ok_or("a PNG's colour beyond its palette")?;
                        [c[0], c[1], c[2], trns.get(i).copied().unwrap_or(255)]
                    }
                    4 => [to8(s(0)), to8(s(0)), to8(s(0)), to8(s(1))],
                    _ => [to8(s(0)), to8(s(1)), to8(s(2)), to8(s(3))],
                };
                let (ix, iy) = (p.0 + x * p.2, p.1 + y * p.3);
                let i = (iy as usize * w as usize + ix as usize) * 4;
                img.px[i..i + 4].copy_from_slice(&rgba);
            }
            prev = row;
        }
    }
    Ok(img)
}

/// A PNG row's filter undone, `prev` the row above (unfiltered), `bpp`
/// bytes a pixel (at least 1).
fn unfilter(kind: u8, row: &mut [u8], prev: &[u8], bpp: usize) -> Result<(), String> {
    for i in 0..row.len() {
        let (a, b) = (if i >= bpp { row[i - bpp] } else { 0 }, prev[i]);
        let c = if i >= bpp { prev[i - bpp] } else { 0 };
        row[i] = row[i].wrapping_add(match kind {
            0 => 0,
            1 => a,
            2 => b,
            3 => ((u16::from(a) + u16::from(b)) / 2) as u8,
            4 => {
                let (p, pa, pb, pc) = (i16::from(a) + i16::from(b) - i16::from(c), 0, 0, 0);
                let (pa, pb, pc) =
                    (pa + (p - i16::from(a)).abs(), pb + (p - i16::from(b)).abs(), pc + (p - i16::from(c)).abs());
                if pa <= pb && pa <= pc {
                    a
                } else if pb <= pc {
                    b
                } else {
                    c
                }
            }
            k => return Err(format!("a PNG row filtered with {k}, which is none")),
        });
    }
    Ok(())
}

/// `img` as a PNG: RGBA, or with `alpha` false its colour alone, opaque
/// (an App Store icon, a launch image); `level` zlib's (1 fast, 9 small).
pub fn encode(img: &Image, alpha: bool, level: u32) -> Vec<u8> {
    let channels = if alpha { 4 } else { 3 };
    let mut raw = Vec::with_capacity((img.w as usize * channels + 1) * img.h as usize);
    for row in img.px.chunks(img.w as usize * 4) {
        raw.push(0); // filter: none
        row.chunks(4).for_each(|p| raw.extend_from_slice(&p[..channels]));
    }
    let mut z = flate2::write::ZlibEncoder::new(vec![], flate2::Compression::new(level));
    _ = z.write_all(&raw);
    let chunk = |kind: &[u8; 4], data: &[u8]| {
        let mut c = (data.len() as u32).to_be_bytes().to_vec();
        c.extend_from_slice(kind);
        c.extend_from_slice(data);
        let mut crc = flate2::Crc::new();
        crc.update(&c[4..]);
        c.extend(crc.sum().to_be_bytes());
        c
    };
    let mut ihdr = [img.w.to_be_bytes(), img.h.to_be_bytes()].concat();
    ihdr.extend([8, if alpha { 6 } else { 2 }, 0, 0, 0]);
    let idat = z.finish().unwrap_or_default();
    [b"\x89PNG\r\n\x1a\n".to_vec(), chunk(b"IHDR", &ihdr), chunk(b"IDAT", &idat), chunk(b"IEND", &[])].concat()
}

/// `img` scaled to `w` by `h` (Lanczos, 3 lobes: sharp when it shrinks, no
/// blocks when it grows), its colours weighed by their alpha.
pub fn resize(img: &Image, w: u32, h: u32) -> Image {
    let premul: Vec<f32> = img
        .px
        .chunks(4)
        .flat_map(|p| {
            let a = f32::from(p[3]) / 255.0;
            [f32::from(p[0]) * a, f32::from(p[1]) * a, f32::from(p[2]) * a, f32::from(p[3])]
        })
        .collect();
    let across = pass(&premul, (img.w, img.h), w, true);
    let both = pass(&across, (w, img.h), h, false);
    let px = both
        .chunks(4)
        .flat_map(|p| {
            let a = p[3].clamp(0.0, 255.0);
            let un = |c: f32| if a > 0.0 { (c * 255.0 / a).round().clamp(0.0, 255.0) as u8 } else { 0 };
            [un(p[0]), un(p[1]), un(p[2]), a.round() as u8]
        })
        .collect();
    Image { w, h, px }
}

/// One direction of [`resize`]: `px` (`size`, 4 floats a pixel) to `to`
/// columns (`across`) or rows.
fn pass(px: &[f32], (w, h): (u32, u32), to: u32, across: bool) -> Vec<f32> {
    let from = if across { w } else { h };
    let lanczos = |x: f32| match x.abs() {
        0.0 => 1.0,
        a if a < 3.0 => {
            let pi = std::f32::consts::PI * x;
            3.0 * pi.sin() * (pi / 3.0).sin() / (pi * pi)
        }
        _ => 0.0,
    };
    let scale = from as f32 / to as f32;
    let support = 3.0 * scale.max(1.0);
    // Each output position's (first source index, weights), the same for every line.
    let taps: Vec<(usize, Vec<f32>)> = (0..to)
        .map(|o| {
            let center = (o as f32 + 0.5) * scale;
            let lo = (center - support).floor().max(0.0) as usize;
            let hi = ((center + support).ceil() as usize).min(from as usize);
            let ws: Vec<f32> = (lo..hi).map(|i| lanczos((i as f32 + 0.5 - center) / scale.max(1.0))).collect();
            let sum: f32 = ws.iter().sum();
            (lo, ws.into_iter().map(|x| if sum != 0.0 { x / sum } else { 0.0 }).collect())
        })
        .collect();
    let (ow, oh) = if across { (to, h) } else { (w, to) };
    let mut out = vec![0.0; ow as usize * oh as usize * 4];
    for line in 0..(if across { h } else { w }) as usize {
        for (o, (lo, ws)) in taps.iter().enumerate() {
            let mut acc = [0.0f32; 4];
            for (k, wt) in ws.iter().enumerate() {
                let i = if across { line * w as usize + lo + k } else { (lo + k) * w as usize + line };
                (0..4).for_each(|c| acc[c] += px[i * 4 + c] * wt);
            }
            let j = if across { line * ow as usize + o } else { o * ow as usize + line };
            out[j * 4..j * 4 + 4].copy_from_slice(&acc);
        }
    }
    out
}

/// `top` drawn over `img` with its top left at `x`, `y` (what falls
/// outside is left out).
pub fn overlay(img: &mut Image, top: &Image, x: u32, y: u32) {
    for ty in 0..top.h.min(img.h.saturating_sub(y)) {
        for tx in 0..top.w.min(img.w.saturating_sub(x)) {
            let s = top.at(tx, ty);
            let i = (((y + ty) as usize) * img.w as usize + (x + tx) as usize) * 4;
            let a = u32::from(s[3]);
            for (c, v) in s[..3].iter().enumerate() {
                img.px[i + c] = ((u32::from(*v) * a + u32::from(img.px[i + c]) * (255 - a)) / 255) as u8;
            }
            img.px[i + 3] = (a + u32::from(img.px[i + 3]) * (255 - a) / 255) as u8;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A PNG of header `(w, h, depth, colour, interlace)` and `extra` chunks,
    /// its packed `rows` each filtered with `filter` (`bpp` bytes a pixel).
    fn png(
        head: (u32, u32, u8, u8, u8),
        extra: &[(&[u8; 4], &[u8])],
        rows: &[Vec<u8>],
        filter: u8,
        bpp: usize,
    ) -> Vec<u8> {
        let mut raw = vec![];
        let mut prev: Vec<u8> = vec![];
        for row in rows {
            if prev.len() != row.len() {
                prev = vec![0; row.len()];
            }
            raw.push(filter);
            for i in 0..row.len() {
                let (a, b) = (if i >= bpp { row[i - bpp] } else { 0 }, prev[i]);
                let c = if i >= bpp { prev[i - bpp] } else { 0 };
                let p = i16::from(a) + i16::from(b) - i16::from(c);
                let (pa, pb, pc) = ((p - i16::from(a)).abs(), (p - i16::from(b)).abs(), (p - i16::from(c)).abs());
                let predicted = match filter {
                    0 => 0,
                    1 => a,
                    2 => b,
                    3 => ((u16::from(a) + u16::from(b)) / 2) as u8,
                    _ if pa <= pb && pa <= pc => a,
                    _ if pb <= pc => b,
                    _ => c,
                };
                raw.push(row[i].wrapping_sub(predicted));
            }
            prev = row.clone();
        }
        let mut z = flate2::write::ZlibEncoder::new(vec![], flate2::Compression::fast());
        z.write_all(&raw).unwrap();
        let chunk = |kind: &[u8; 4], data: &[u8]| {
            let mut c = (data.len() as u32).to_be_bytes().to_vec();
            c.extend_from_slice(kind);
            c.extend_from_slice(data);
            c.extend([0; 4]); // the CRC is not checked
            c
        };
        let (w, h, depth, colour, interlace) = head;
        let ihdr = [&w.to_be_bytes()[..], &h.to_be_bytes(), &[depth, colour, 0, 0, interlace]].concat();
        let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
        out.extend(chunk(b"IHDR", &ihdr));
        extra.iter().for_each(|(k, d)| out.extend(chunk(k, d)));
        out.extend(chunk(b"IDAT", &z.finish().unwrap()));
        out.extend(chunk(b"IEND", &[]));
        out
    }

    fn sample() -> Image {
        let px = (0..9 * 7).flat_map(|i: u32| [(i * 37) as u8, (i * 11) as u8, 255 - i as u8, (i * 3) as u8]).collect();
        Image { w: 9, h: 7, px }
    }

    #[test]
    fn rgba_is_read_through_every_row_filter_and_written_back() {
        let img = sample();
        let rows: Vec<Vec<u8>> = img.px.chunks(9 * 4).map(<[u8]>::to_vec).collect();
        for filter in 0..5 {
            assert_eq!(decode(&png((9, 7, 8, 6, 0), &[], &rows, filter, 4)).unwrap(), img, "filter {filter}");
        }
        assert_eq!(decode(&encode(&img, true, 6)).unwrap(), img);
        let opaque = decode(&encode(&img, false, 1)).unwrap();
        assert!(opaque.px.chunks(4).zip(img.px.chunks(4)).all(|(o, i)| o[..3] == i[..3] && o[3] == 255));
    }

    #[test]
    fn an_interlaced_png_is_the_same_picture() {
        let img = sample();
        let passes = [(0, 0, 8, 8), (4, 0, 8, 8), (0, 4, 4, 8), (2, 0, 4, 4), (0, 2, 2, 4), (1, 0, 2, 2), (0, 1, 1, 2)];
        let rows: Vec<Vec<u8>> = passes
            .iter()
            .flat_map(|&(x0, y0, dx, dy)| {
                let img = &img;
                (y0..img.h)
                    .step_by(dy)
                    .filter(move |_| x0 < img.w)
                    .map(move |y| (x0..img.w).step_by(dx as usize).flat_map(|x| img.at(x, y)).collect::<Vec<u8>>())
            })
            .collect();
        assert_eq!(decode(&png((9, 7, 8, 6, 1), &[], &rows, 4, 4)).unwrap(), img);
    }

    #[test]
    fn gray_palette_and_deep_pngs_read_as_rgba_with_their_transparency() {
        let gray = |v: u8| [v, v, v, 255];
        // 1, 2 and 4 bits a pixel, a row's last byte part padding.
        let one = decode(&png((3, 1, 1, 0, 0), &[], &[vec![0b1010_0000]], 0, 1)).unwrap();
        assert_eq!(one.px, [gray(255), gray(0), gray(255)].concat());
        let two = decode(&png((3, 1, 2, 0, 0), &[], &[vec![0b0001_1011]], 1, 1)).unwrap();
        assert_eq!(two.px, [gray(0), gray(85), gray(170)].concat());
        let four = decode(&png((2, 1, 4, 0, 0), &[], &[vec![0xf7]], 2, 1)).unwrap();
        assert_eq!(four.px, [gray(255), gray(119)].concat());
        // A palette, its second colour see-through.
        let plte: &[u8] = &[1, 2, 3, 4, 5, 6, 7, 8, 9];
        let pal = decode(&png((3, 1, 2, 3, 0), &[(b"PLTE", plte), (b"tRNS", &[255, 0])], &[vec![0b0001_1000]], 0, 1));
        assert_eq!(pal.unwrap().px, [1, 2, 3, 255, 4, 5, 6, 0, 7, 8, 9, 255]);
        // 16 bits: rounded to 8; gray's tRNS a 16-bit key.
        let deep = decode(&png((2, 1, 16, 0, 0), &[(b"tRNS", &[0x12, 0x34])], &[vec![0x12, 0x34, 0xab, 0xcd]], 3, 2));
        assert_eq!(deep.unwrap().px, [0x12, 0x12, 0x12, 0, 0xab, 0xab, 0xab, 255]);
        let rgb16 = decode(&png((1, 1, 16, 2, 0), &[], &[vec![1, 0, 2, 0, 3, 0]], 0, 6)).unwrap();
        assert_eq!(rgb16.px, [1, 2, 3, 255]);
        let ga = decode(&png((1, 1, 8, 4, 0), &[], &[vec![9, 128]], 0, 2)).unwrap();
        assert_eq!(ga.px, [9, 9, 9, 128]);
    }

    #[test]
    fn what_is_not_a_readable_png_is_refused_never_a_panic() {
        let good = encode(&sample(), true, 6);
        assert_eq!(decode(b"GIF89a").unwrap_err(), "no PNG signature");
        for cut in [9, 20, 33, 40, good.len() - 20] {
            assert!(decode(&good[..cut]).is_err(), "cut at {cut}");
        }
        let huge = png((100_000, 1_000, 8, 6, 0), &[], &[], 0, 4);
        assert!(decode(&huge).unwrap_err().contains("at most 64 M pixels"));
        assert!(decode(&png((1, 1, 8, 7, 0), &[], &[vec![0; 4]], 0, 4)).unwrap_err().contains("colour type 7"));
        assert!(decode(&png((1, 1, 8, 3, 0), &[], &[vec![0]], 0, 1)).unwrap_err().contains("without its palette"));
        let mut bad = png((1, 1, 8, 6, 0), &[], &[vec![1, 2, 3, 4]], 0, 4);
        let at = bad.windows(4).position(|w| w == b"IDAT").unwrap() + 4;
        let mut z = flate2::write::ZlibEncoder::new(vec![], flate2::Compression::fast());
        z.write_all(&[9, 1, 2, 3, 4]).unwrap();
        let idat = z.finish().unwrap();
        bad.splice(at..at + idat.len(), idat);
        assert!(decode(&bad).unwrap_err().contains("filtered with 9"));
    }

    #[test]
    fn a_resize_keeps_colours_true_and_edges_clean() {
        let red = Image::filled(64, 64, [200, 10, 10, 255]);
        let small = resize(&red, 7, 5);
        assert_eq!((small.w, small.h), (7, 5));
        assert!(small.px.chunks(4).all(|p| p == [200, 10, 10, 255]), "{:?}", &small.px[..8]);
        assert!(resize(&red, 300, 300).px.chunks(4).all(|p| p == [200, 10, 10, 255]), "grown, the same");
        // Half see-through black: the red side never darkens toward it (a
        // Lanczos edge rings a little, it never fringes).
        let mut half = Image::filled(16, 16, [200, 10, 10, 255]);
        half.px.chunks_mut(4).enumerate().filter(|(i, _)| i % 16 < 8).for_each(|(_, p)| p.copy_from_slice(&[0; 4]));
        let edge = resize(&half, 4, 4);
        let red = |p: &[u8]| (195..=210).contains(&p[0]) && p[1] == 10 && p[2] == 10;
        assert!(edge.px.chunks(4).filter(|p| p[3] > 0).all(red), "{:?}", edge.px);
    }

    #[test]
    fn an_overlay_blends_by_alpha_and_clips_at_the_edge() {
        let mut bg = Image::filled(4, 4, [0, 0, 255, 255]);
        let mut top = Image::filled(3, 3, [255, 0, 0, 255]);
        top.px[4..8].copy_from_slice(&[255, 0, 0, 0]);
        overlay(&mut bg, &top, 2, 2);
        assert_eq!((bg.at(1, 1), bg.at(2, 2), bg.at(3, 3)), ([0, 0, 255, 255], [255, 0, 0, 255], [255, 0, 0, 255]));
        assert_eq!(bg.at(3, 2), [0, 0, 255, 255], "a clear pixel of the top shows what is under it");
    }
}
