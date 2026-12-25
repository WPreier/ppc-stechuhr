// Copyright 2026 Ing. Wolfgang Preier
// SPDX-License-Identifier: Apache-2.0

//! Minimal PDF 1.7 writer for reports: text, lines and filled areas on A4 pages.
//!
//! The standard PDF fonts cannot display all supported languages, therefore the glyphs in use of
//! Roboto (`assets/fonts`, Apache-2.0) are embedded together with their Unicode values, so that
//! text can be searched and copied. Coordinates are in points from the top left corner.

use std::collections::HashMap;
use std::fmt::Write as _;
use std::sync::LazyLock;

/// A4 in points.
const SHORT: f32 = 595.28;
const LONG: f32 = 841.89;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Face {
    Regular,
    Bold,
}

static FONTS: LazyLock<[Font; 2]> = LazyLock::new(|| {
    [
        Font::parse(include_bytes!("../assets/fonts/Roboto-Regular.ttf"), "PPCTIM+Roboto-Regular"),
        Font::parse(include_bytes!("../assets/fonts/Roboto-Bold.ttf"), "PPCTIM+Roboto-Bold"),
    ]
});

// Reads beyond the end return 0. The fonts are embedded and checked by the tests.
fn u16_at(d: &[u8], at: usize) -> u16 {
    d.get(at..at + 2).map_or(0, |b| u16::from_be_bytes([b[0], b[1]]))
}
fn i16_at(d: &[u8], at: usize) -> i16 {
    u16_at(d, at).cast_signed()
}
fn u32_at(d: &[u8], at: usize) -> u32 {
    u32::from(u16_at(d, at)) << 16 | u32::from(u16_at(d, at + 2))
}
fn offset_at(d: &[u8], at: usize) -> usize {
    usize::try_from(u32_at(d, at)).unwrap_or(usize::MAX)
}

/// A TrueType font without hinting and with long glyph offsets (`loca` format 1).
struct Font {
    name: &'static str,
    data: &'static [u8],
    tables: HashMap<[u8; 4], (usize, usize)>,
    /// Character → glyph, from the `cmap` subtable for Unicode (format 4).
    glyphs: HashMap<char, u16>,
}

impl Font {
    fn parse(data: &'static [u8], name: &'static str) -> Self {
        let mut tables = HashMap::new();
        for i in 0..usize::from(u16_at(data, 4)) {
            let at = 12 + 16 * i;
            if let Some(tag) = data.get(at..at + 4).and_then(|t| <[u8; 4]>::try_from(t).ok()) {
                tables.insert(tag, (offset_at(data, at + 8), offset_at(data, at + 12)));
            }
        }
        let mut font = Self { name, data, tables, glyphs: HashMap::new() };
        font.glyphs = font.read_cmap();
        font
    }

    fn table(&self, tag: &[u8; 4]) -> &'static [u8] {
        self.tables.get(tag).and_then(|&(at, len)| self.data.get(at..at.checked_add(len)?)).unwrap_or_default()
    }

    fn read_cmap(&self) -> HashMap<char, u16> {
        let cmap = self.table(b"cmap");
        let sub = (0..usize::from(u16_at(cmap, 2)))
            .map(|i| 4 + 8 * i)
            .find(|&r| (u16_at(cmap, r), u16_at(cmap, r + 2)) == (3, 1))
            .and_then(|r| cmap.get(offset_at(cmap, r + 4)..))
            .filter(|s| u16_at(s, 0) == 4)
            .unwrap_or_default();
        let twice = usize::from(u16_at(sub, 6)); // two bytes per segment
        let (ends, starts) = (14, 16 + twice);
        let (deltas, ranges) = (starts + twice, starts + 2 * twice);
        let mut out = HashMap::new();
        for seg in (0..twice).step_by(2) {
            let (start, end) = (u16_at(sub, starts + seg), u16_at(sub, ends + seg));
            let (delta, range) = (u16_at(sub, deltas + seg), usize::from(u16_at(sub, ranges + seg)));
            for code in start..=end {
                let glyph = if range == 0 {
                    code.wrapping_add(delta)
                } else {
                    match u16_at(sub, ranges + seg + range + 2 * usize::from(code - start)) {
                        0 => 0,
                        g => g.wrapping_add(delta),
                    }
                };
                if let Some(c) = char::from_u32(u32::from(code)).filter(|_| glyph != 0) {
                    out.insert(c, glyph);
                }
            }
        }
        out
    }

    fn glyph(&self, c: char) -> u16 {
        self.glyphs.get(&c).copied().unwrap_or(0) // 0 is the box for missing characters
    }

    fn units(&self) -> f32 {
        f32::from(u16_at(self.table(b"head"), 18).max(1))
    }

    /// Advance width and left side bearing in font units.
    fn metrics(&self, glyph: u16) -> (u16, i16) {
        let hmtx = self.table(b"hmtx");
        let full = usize::from(u16_at(self.table(b"hhea"), 34));
        let g = usize::from(glyph);
        if g < full {
            (u16_at(hmtx, 4 * g), i16_at(hmtx, 4 * g + 2))
        } else {
            (u16_at(hmtx, (4 * full).saturating_sub(4)), i16_at(hmtx, 4 * full + 2 * (g - full)))
        }
    }

    /// Width of a glyph in thousandths of the font size.
    fn width(&self, glyph: u16) -> f32 {
        f32::from(self.metrics(glyph).0) * 1000.0 / self.units()
    }

    fn outline(&self, glyph: u16) -> &'static [u8] {
        let (loca, at) = (self.table(b"loca"), 4 * usize::from(glyph));
        self.table(b"glyf").get(offset_at(loca, at)..offset_at(loca, at + 4)).unwrap_or_default()
    }

    /// Positions of the glyph numbers inside a composite glyph (accented letters).
    fn components(outline: &[u8]) -> Vec<usize> {
        let mut out = Vec::new();
        if i16_at(outline, 0) >= 0 {
            return out;
        }
        let mut at = 10;
        while at + 4 <= outline.len() {
            let flags = u16_at(outline, at);
            out.push(at + 2);
            at += 4 + if flags & 0x01 != 0 { 4 } else { 2 };
            at += match flags {
                f if f & 0x08 != 0 => 2,
                f if f & 0x40 != 0 => 4,
                f if f & 0x80 != 0 => 8,
                _ => 0,
            };
            if flags & 0x20 == 0 {
                break;
            }
        }
        out
    }

    /// Font file with only the glyphs from `wanted`, numbered in that order, plus their components.
    fn subset(&self, wanted: &[u16]) -> Vec<u8> {
        let mut glyphs = wanted.to_vec();
        let (mut glyf, mut loca, mut hmtx) = (Vec::new(), Vec::new(), Vec::new());
        let mut i = 0;
        while i < glyphs.len() {
            let mut outline = self.outline(glyphs[i]).to_vec();
            for at in Self::components(&outline) {
                let part = u16_at(&outline, at);
                let index = glyphs.iter().position(|g| *g == part).unwrap_or_else(|| {
                    glyphs.push(part);
                    glyphs.len() - 1
                });
                outline[at..at + 2].copy_from_slice(&u16::try_from(index).unwrap_or(0).to_be_bytes());
            }
            loca.extend(u32::try_from(glyf.len()).unwrap_or(0).to_be_bytes());
            glyf.append(&mut outline);
            glyf.resize(glyf.len().next_multiple_of(4), 0);
            let (advance, bearing) = self.metrics(glyphs[i]);
            hmtx.extend(advance.to_be_bytes());
            hmtx.extend(bearing.to_be_bytes());
            i += 1;
        }
        loca.extend(u32::try_from(glyf.len()).unwrap_or(0).to_be_bytes());
        let count = u16::try_from(glyphs.len()).unwrap_or(u16::MAX).to_be_bytes();
        let patched = |tag, at: usize, bytes: &[u8]| {
            let mut t = self.table(tag).to_vec();
            if let Some(slot) = t.get_mut(at..at + bytes.len()) {
                slot.copy_from_slice(bytes);
            }
            t
        };
        // Sorted by tag, as the format requires.
        let tables: [(&[u8; 4], Vec<u8>); 6] = [
            (b"glyf", glyf),
            (b"head", patched(b"head", 8, &[0; 4])),
            (b"hhea", patched(b"hhea", 34, &count)),
            (b"hmtx", hmtx),
            (b"loca", loca),
            (b"maxp", patched(b"maxp", 4, &count)),
        ];
        let sum = |d: &[u8]| {
            d.chunks(4).fold(0u32, |n, c| {
                let mut word = [0; 4];
                word[..c.len()].copy_from_slice(c);
                n.wrapping_add(u32::from_be_bytes(word))
            })
        };
        // Header for six tables: search range 64, entry selector 2, range shift 32.
        let mut out = vec![0, 1, 0, 0, 0, 6, 0, 64, 0, 2, 0, 32];
        let mut at = out.len() + 16 * tables.len();
        let mut head_at = 0;
        for (tag, t) in &tables {
            if *tag == b"head" {
                head_at = at;
            }
            out.extend(*tag);
            for n in [sum(t), u32::try_from(at).unwrap_or(0), u32::try_from(t.len()).unwrap_or(0)] {
                out.extend(n.to_be_bytes());
            }
            at += t.len().next_multiple_of(4);
        }
        for (_, t) in &tables {
            out.extend(t);
            out.resize(out.len().next_multiple_of(4), 0);
        }
        let adjustment = 0xB1B0_AFBA_u32.wrapping_sub(sum(&out)).to_be_bytes();
        if let Some(slot) = out.get_mut(head_at + 8..head_at + 12) {
            slot.copy_from_slice(&adjustment);
        }
        out
    }
}

/// Width of a text in points.
#[must_use]
pub fn width(text: &str, face: Face, size: f32) -> f32 {
    let font = &FONTS[face as usize];
    text.chars().map(|c| font.width(font.glyph(c))).sum::<f32>() * size / 1000.0
}

/// Breaks a text into lines of at most `max` points; words that are too long are split.
/// All white space, including line breaks, counts as one space.
#[must_use]
pub fn wrap(text: &str, face: Face, size: f32, max: f32) -> Vec<String> {
    let mut lines = Vec::new();
    let mut line = String::new();
    let mut used = 0.0;
    let space = width(" ", face, size);
    for word in text.split_whitespace() {
        let len = width(word, face, size);
        if !line.is_empty() && used + space + len > max {
            lines.push(std::mem::take(&mut line));
            used = 0.0;
        }
        if !line.is_empty() {
            line.push(' ');
            used += space;
        }
        for c in word.chars() {
            let w = width(c.encode_utf8(&mut [0; 4]), face, size);
            if len > max && !line.is_empty() && used + w > max {
                lines.push(std::mem::take(&mut line));
                used = 0.0;
            }
            line.push(c);
            used += w;
        }
    }
    if !line.is_empty() || lines.is_empty() {
        lines.push(line);
    }
    lines
}

/// Characters used of one font; the number in the document is the position in the list.
struct Used {
    numbers: HashMap<char, u16>,
    chars: Vec<char>,
}

/// A document under construction. Drawing always applies to the page chosen last.
pub struct Doc {
    pub width: f32,
    pub height: f32,
    pages: Vec<String>,
    page: usize,
    used: [Used; 2],
}

type Rgb = (u8, u8, u8);

fn rgb((r, g, b): Rgb) -> String {
    let c = |v: u8| f32::from(v) / 255.0;
    format!("{:.3} {:.3} {:.3}", c(r), c(g), c(b))
}

impl Doc {
    #[must_use]
    pub fn new(landscape: bool) -> Self {
        let (width, height) = if landscape { (LONG, SHORT) } else { (SHORT, LONG) };
        let used = || Used { numbers: HashMap::new(), chars: Vec::new() };
        Self { width, height, pages: vec![String::new()], page: 0, used: [used(), used()] }
    }

    #[must_use]
    pub fn pages(&self) -> usize {
        self.pages.len()
    }

    pub fn add_page(&mut self) {
        self.pages.push(String::new());
        self.page = self.pages.len() - 1;
    }

    /// Continues on an existing page, counted from 0.
    pub fn select(&mut self, page: usize) {
        self.page = page.min(self.pages.len() - 1);
    }

    /// Writes one line of text; `y` is the baseline.
    pub fn text(&mut self, x: f32, y: f32, face: Face, size: f32, color: Rgb, text: &str) {
        let used = &mut self.used[face as usize];
        let mut codes = String::new();
        for c in text.chars().map(|c| if c.is_control() { ' ' } else { c }) {
            let number = *used.numbers.entry(c).or_insert_with(|| {
                used.chars.push(c);
                u16::try_from(used.chars.len()).unwrap_or(0)
            });
            let _ = write!(codes, "{number:04X}");
        }
        let y = self.height - y;
        let _ = writeln!(
            self.pages[self.page],
            "BT /F{} {size:.2} Tf {} rg {x:.2} {y:.2} Td <{codes}> Tj ET",
            face as usize,
            rgb(color)
        );
    }

    /// Fills a rectangle with its top left corner at `x`, `y`.
    pub fn rect(&mut self, x: f32, y: f32, w: f32, h: f32, color: Rgb) {
        let y = self.height - y - h;
        let _ = writeln!(self.pages[self.page], "{} rg {x:.2} {y:.2} {w:.2} {h:.2} re f", rgb(color));
    }

    /// Returns the finished file. `language` is a BCP 47 tag.
    #[must_use]
    pub fn finish(self, title: &str, language: &str) -> Vec<u8> {
        const FONT_OBJECTS: usize = 5;
        const FIRST_FONT: usize = 4;
        let first_page = FIRST_FONT + FONT_OBJECTS * self.used.len();
        let kids: Vec<String> = (0..self.pages.len()).map(|i| format!("{} 0 R", first_page + 2 * i)).collect();
        let mut f = File { out: b"%PDF-1.7\n%\xE2\xE3\xCF\xD3\n".to_vec(), offsets: Vec::new() };
        f.object(&format!(
            "<< /Type /Catalog /Pages 2 0 R /Lang ({language}) /ViewerPreferences << /DisplayDocTitle true >> >>"
        ));
        f.object(&format!("<< /Type /Pages /Count {} /Kids [{}] >>", kids.len(), kids.join(" ")));
        f.object(&format!("<< /Title <FEFF{}> /Producer (PPC-Time {}) >>", utf16(title), crate::version::VERSION));
        for (font, used) in FONTS.iter().zip(&self.used) {
            let id = f.offsets.len() + 1;
            let glyphs: Vec<u16> = std::iter::once(0).chain(used.chars.iter().map(|c| font.glyph(*c))).collect();
            let widths: Vec<String> = glyphs.iter().map(|g| format!("{:.0}", font.width(*g))).collect();
            let (head, hhea) = (font.table(b"head"), font.table(b"hhea"));
            let em = |v: i16| f32::from(v) * 1000.0 / font.units();
            let name = font.name;
            f.object(&format!(
                "<< /Type /Font /Subtype /Type0 /BaseFont /{name} /Encoding /Identity-H /DescendantFonts [{} 0 R] /ToUnicode {} 0 R >>",
                id + 1,
                id + 4
            ));
            f.object(&format!(
                "<< /Type /Font /Subtype /CIDFontType2 /BaseFont /{name} /CIDSystemInfo << /Registry (Adobe) /Ordering (Identity) /Supplement 0 >> /FontDescriptor {} 0 R /CIDToGIDMap /Identity /W [0 [{}]] >>",
                id + 2,
                widths.join(" ")
            ));
            let [x0, y0, x1, y1] = [36, 38, 40, 42].map(|at| em(i16_at(head, at)));
            let (ascent, descent) = (em(i16_at(hhea, 4)), em(i16_at(hhea, 6)));
            f.object(&format!(
                "<< /Type /FontDescriptor /FontName /{name} /Flags 4 /FontBBox [{x0:.0} {y0:.0} {x1:.0} {y1:.0}] /ItalicAngle 0 /Ascent {ascent:.0} /Descent {descent:.0} /CapHeight 711 /StemV 80 /FontFile2 {} 0 R >>",
                id + 3
            ));
            let file = font.subset(&glyphs);
            f.stream(&format!("/Length1 {}", file.len()), &file);
            f.stream("", to_unicode(&used.chars).as_bytes());
        }
        for content in &self.pages {
            let id = f.offsets.len() + 1;
            f.object(&format!(
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {:.2} {:.2}] /Resources << /Font << /F0 {FIRST_FONT} 0 R /F1 {} 0 R >> >> /Contents {} 0 R >>",
                self.width,
                self.height,
                FIRST_FONT + FONT_OBJECTS,
                id + 1
            ));
            f.stream("", content.as_bytes());
        }
        f.finish()
    }
}

fn utf16(s: &str) -> String {
    s.encode_utf16().map(|u| format!("{u:04X}")).collect()
}

/// Table glyph number → Unicode for searching and copying.
fn to_unicode(chars: &[char]) -> String {
    let mut out = String::from(
        "/CIDInit /ProcSet findresource begin\n12 dict begin\nbegincmap\n\
         /CIDSystemInfo << /Registry (Adobe) /Ordering (UCS) /Supplement 0 >> def\n\
         /CMapName /Adobe-Identity-UCS def\n/CMapType 2 def\n\
         1 begincodespacerange\n<0000> <FFFF>\nendcodespacerange\n",
    );
    // At most 100 entries are allowed per block.
    for (block, part) in chars.chunks(100).enumerate() {
        let _ = writeln!(out, "{} beginbfchar", part.len());
        for (i, c) in part.iter().enumerate() {
            let _ = writeln!(out, "<{:04X}> <{}>", 100 * block + i + 1, utf16(c.encode_utf8(&mut [0; 4])));
        }
        out.push_str("endbfchar\n");
    }
    out.push_str("endcmap\nCMapName currentdict /CMap defineresource pop\nend\nend\n");
    out
}

/// File structure: numbered objects and the table of their positions.
struct File {
    out: Vec<u8>,
    offsets: Vec<usize>,
}

impl File {
    fn begin(&mut self) {
        self.offsets.push(self.out.len());
        self.out.extend(format!("{} 0 obj\n", self.offsets.len()).bytes());
    }

    fn object(&mut self, body: &str) {
        self.begin();
        self.out.extend(body.bytes());
        self.out.extend(b"\nendobj\n");
    }

    fn stream(&mut self, entries: &str, data: &[u8]) {
        self.begin();
        self.out.extend(format!("<< /Length {} {entries} >>\nstream\n", data.len()).bytes());
        self.out.extend(data);
        self.out.extend(b"\nendstream\nendobj\n");
    }

    fn finish(mut self) -> Vec<u8> {
        let start = self.out.len();
        let size = self.offsets.len() + 1;
        let mut end = format!("xref\n0 {size}\n0000000000 65535 f \n");
        for at in &self.offsets {
            let _ = writeln!(end, "{at:010} 00000 n ");
        }
        let _ = write!(end, "trailer\n<< /Size {size} /Root 1 0 R /Info 3 0 R >>\nstartxref\n{start}\n%%EOF\n");
        self.out.extend(end.bytes());
        self.out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every character of every interface language can be displayed in both fonts.
    #[test]
    fn fonts_cover_all_languages() {
        for file in std::fs::read_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/../../i18n/messages")).unwrap() {
            let text = std::fs::read_to_string(file.unwrap().path()).unwrap();
            for c in text.chars().filter(|c| !c.is_control()) {
                for font in FONTS.iter() {
                    assert_ne!(font.glyph(c), 0, "{c:?} in {}", font.name);
                }
            }
        }
        assert_eq!(FONTS[0].glyph('\u{4e2d}'), 0);
    }

    #[test]
    fn subset_keeps_outlines_and_components() {
        let font = &FONTS[0];
        let wanted = [0, font.glyph('A'), font.glyph('Ä'), font.glyph('ő')];
        let data: &'static [u8] = Box::leak(font.subset(&wanted).into_boxed_slice());
        let sub = Font::parse(data, "x");
        let count = u16_at(sub.table(b"maxp"), 4);
        assert!(count > 4, "components are added: {count}");
        assert!(sub.outline(1).starts_with(font.outline(wanted[1])), "only padding is added");
        for (i, g) in wanted.iter().enumerate() {
            assert_eq!(sub.metrics(u16::try_from(i).unwrap()), font.metrics(*g));
        }
        for g in 0..count {
            for at in Font::components(sub.outline(g)) {
                assert!(u16_at(sub.outline(g), at) < count);
            }
        }
        let sum = data.chunks(4).fold(0u32, |n, c| n.wrapping_add(u32::from_be_bytes(c.try_into().unwrap())));
        assert_eq!(sum, 0xB1B0_AFBA, "checksum of the font file");
    }

    #[test]
    fn wrapping() {
        let max = width("eins zwei", Face::Regular, 9.0) + 0.1;
        assert_eq!(wrap("eins\n zwei drei", Face::Regular, 9.0, max), ["eins zwei", "drei"]);
        assert_eq!(wrap("", Face::Regular, 9.0, max), [""]);
        let long = wrap(&"w".repeat(100), Face::Bold, 9.0, max);
        assert!(long.len() > 5 && long.iter().all(|l| width(l, Face::Bold, 9.0) <= max));
        assert_eq!(long.concat(), "w".repeat(100));
        assert_eq!(wrap("x", Face::Regular, 9.0, 0.0), ["x"], "always makes progress");
    }

    #[test]
    fn file_structure() {
        let mut d = Doc::new(false);
        d.text(50.0, 50.0, Face::Bold, 12.0, (0, 0, 0), "Zürich (ő) \u{7}\u{1f600}");
        d.add_page();
        d.rect(1.0, 2.0, 3.0, 4.0, (255, 0, 0));
        d.select(0);
        let pdf = d.finish("Prüfung", "de");
        let find = |needle: &[u8]| pdf.windows(needle.len()).position(|w| w == needle);
        assert!(pdf.starts_with(b"%PDF-1.7\n") && pdf.ends_with(b"%%EOF\n"));
        assert!(find(b"/Count 2").is_some());
        assert!(find(b"<D83DDE00>").is_some(), "characters beyond the BMP as a surrogate pair");
        // Every entry of the cross-reference table points to its object.
        let table = find(b"xref\n0 ").unwrap();
        let text = String::from_utf8(pdf[table..].to_vec()).unwrap();
        for (i, line) in text.lines().skip(3).take_while(|l| l.ends_with(" n ")).enumerate() {
            let at: usize = line[..10].parse().unwrap();
            assert!(pdf[at..].starts_with(format!("{} 0 obj\n", i + 1).as_bytes()), "{line}");
        }
        assert!(text.contains(&format!("startxref\n{table}\n")));
    }
}
