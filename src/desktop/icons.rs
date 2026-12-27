//! Original RowLens artwork and rounded Lucide control icons.
//! See assets/desktop/LICENSE-Lucide for the ISC/MIT terms on control icons.

pub const BRAND: &[u8] = include_bytes!("../../assets/desktop/rowlens.svg");

pub const BEFORE: &[u8] = include_bytes!("../../assets/desktop/before.svg");
pub const AFTER: &[u8] = include_bytes!("../../assets/desktop/after.svg");

// Keep stroke width and rounded caps consistent, with no runtime SVG building.
macro_rules! glyph {
    ($shape:literal) => {
        concat!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="black" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">"#,
            $shape,
            "</svg>"
        )
        .as_bytes()
    };
}

pub const ARROW_RIGHT_LEFT: &[u8] = glyph!(
    r#"<path d="m16 3 4 4-4 4"/><path d="M20 7H4"/><path d="m8 21-4-4 4-4"/><path d="M4 17h16"/>"#
);
pub const ARROW_RIGHT: &[u8] = glyph!(r#"<path d="M5 12h14"/><path d="m12 5 7 7-7 7"/>"#);
pub const ARROW_LEFT: &[u8] = glyph!(r#"<path d="m12 19-7-7 7-7"/><path d="M19 12H5"/>"#);
pub const CHECK: &[u8] = glyph!(r#"<path d="M20 6 9 17l-5-5"/>"#);
pub const MONITOR: &[u8] =
    glyph!(r#"<rect width="20" height="14" x="2" y="3" rx="2"/><path d="M12 17v4M8 21h8"/>"#);
pub const SUN: &[u8] = glyph!(
    r#"<circle cx="12" cy="12" r="4"/><path d="M12 2v2m0 16v2M2 12h2m16 0h2M4.9 4.9l1.4 1.4m11.4 11.4 1.4 1.4m0-14.2-1.4 1.4M6.3 17.7l-1.4 1.4"/>"#
);
pub const MOON: &[u8] = glyph!(r#"<path d="M20.9 13.3A9 9 0 0 1 10.7 3.1a9 9 0 1 0 10.2 10.2Z"/>"#);
pub const CHEVRON_LEFT: &[u8] = glyph!(r#"<path d="m15 18-6-6 6-6"/>"#);
pub const CHEVRON_RIGHT: &[u8] = glyph!(r#"<path d="m9 18 6-6-6-6"/>"#);
pub const CHEVRONS_LEFT: &[u8] = glyph!(r#"<path d="m11 17-5-5 5-5"/><path d="m18 17-5-5 5-5"/>"#);
pub const CHEVRON_DOWN: &[u8] = glyph!(r#"<path d="m6 9 6 6 6-6"/>"#);
pub const PLUS: &[u8] = glyph!(r#"<path d="M5 12h14"/><path d="M12 5v14"/>"#);
pub const MINUS: &[u8] = glyph!(r#"<path d="M5 12h14"/>"#);
pub const PENCIL_LINE: &[u8] = glyph!(
    r#"<path d="M13 21h8"/><path d="m15 5 4 4"/><path d="M21.174 6.812a1 1 0 0 0-3.986-3.987L3.842 16.174a2 2 0 0 0-.5.83l-1.321 4.352a.5.5 0 0 0 .623.622l4.353-1.32a2 2 0 0 0 .83-.497z"/>"#
);
pub const CIRCLE_ALERT: &[u8] = glyph!(
    r#"<circle cx="12" cy="12" r="10"/><line x1="12" x2="12" y1="8" y2="12"/><line x1="12" x2="12.01" y1="16" y2="16"/>"#
);
pub const FOLDER_OPEN: &[u8] = glyph!(
    r#"<path d="m6 14 1.5-2.9A2 2 0 0 1 9.24 10H20a2 2 0 0 1 1.94 2.5l-1.54 6a2 2 0 0 1-1.95 1.5H4a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h3.9a2 2 0 0 1 1.69.9l.81 1.2a2 2 0 0 0 1.67.9H18a2 2 0 0 1 2 2v2"/>"#
);
pub const FILE_SPREADSHEET: &[u8] = glyph!(
    r#"<path d="M6 22a2 2 0 0 1-2-2V4a2 2 0 0 1 2-2h8a2.4 2.4 0 0 1 1.704.706l3.588 3.588A2.4 2.4 0 0 1 20 8v12a2 2 0 0 1-2 2z"/><path d="M14 2v5a1 1 0 0 0 1 1h5"/><path d="M8 13h2"/><path d="M14 13h2"/><path d="M8 17h2"/><path d="M14 17h2"/>"#
);
pub const FILE_SEARCH: &[u8] = glyph!(
    r#"<path d="M6 22a2 2 0 0 1-2-2V4a2 2 0 0 1 2-2h8a2.4 2.4 0 0 1 1.704.706l3.588 3.588A2.4 2.4 0 0 1 20 8v12a2 2 0 0 1-2 2z"/><path d="M14 2v5a1 1 0 0 0 1 1h5"/><circle cx="11.5" cy="14.5" r="2.5"/><path d="M13.3 16.3 15 18"/>"#
);
pub const FILE_CHECK2: &[u8] = glyph!(
    r#"<path d="M10.5 22H6a2 2 0 0 1-2-2V4a2 2 0 0 1 2-2h8a2.4 2.4 0 0 1 1.706.706l3.588 3.588A2.4 2.4 0 0 1 20 8v6"/><path d="M14 2v5a1 1 0 0 0 1 1h5"/><path d="m14 20 2 2 4-4"/>"#
);
pub const SHIELD_CHECK: &[u8] = glyph!(
    r#"<path d="M20 13c0 5-3.5 7.5-7.66 8.95a1 1 0 0 1-.67-.01C7.5 20.5 4 18 4 13V6a1 1 0 0 1 1-1c2 0 4.5-1.2 6.24-2.72a1.17 1.17 0 0 1 1.52 0C14.51 3.81 17 5 19 5a1 1 0 0 1 1 1z"/><path d="m9 12 2 2 4-4"/>"#
);
pub const KEYBOARD: &[u8] = glyph!(
    r#"<path d="M10 8h.01"/><path d="M12 12h.01"/><path d="M14 8h.01"/><path d="M16 12h.01"/><path d="M18 8h.01"/><path d="M6 8h.01"/><path d="M7 16h10"/><path d="M8 12h.01"/><rect width="20" height="16" x="2" y="4" rx="2"/>"#
);
pub const SLIDERS_HORIZONTAL: &[u8] = glyph!(
    r#"<path d="M10 5H3"/><path d="M12 19H3"/><path d="M14 3v4"/><path d="M16 17v4"/><path d="M21 12h-9"/><path d="M21 19h-5"/><path d="M21 5h-7"/><path d="M8 10v4"/><path d="M8 12H3"/>"#
);
pub const HARD_DRIVE: &[u8] = glyph!(
    r#"<path d="M10 16h.01"/><path d="M2.212 11.577a2 2 0 0 0-.212.896V18a2 2 0 0 0 2 2h16a2 2 0 0 0 2-2v-5.527a2 2 0 0 0-.212-.896L18.55 5.11A2 2 0 0 0 16.76 4H7.24a2 2 0 0 0-1.79 1.11z"/><path d="M21.946 12.013H2.054"/><path d="M6 16h.01"/>"#
);
pub const CLOCK3: &[u8] = glyph!(r#"<circle cx="12" cy="12" r="10"/><path d="M12 6v6h4"/>"#);
pub const X: &[u8] = glyph!(r#"<path d="M18 6 6 18"/><path d="m6 6 12 12"/>"#);
pub const KEY_ROUND: &[u8] = glyph!(
    r#"<path d="M2.586 17.414A2 2 0 0 0 2 18.828V21a1 1 0 0 0 1 1h3a1 1 0 0 0 1-1v-1a1 1 0 0 1 1-1h1a1 1 0 0 0 1-1v-1a1 1 0 0 1 1-1h.172a2 2 0 0 0 1.414-.586l.814-.814a6.5 6.5 0 1 0-4-4z"/><circle cx="16.5" cy="7.5" r="1.3" stroke-width="1.6"/>"#
);
pub const ROTATE_CCW: &[u8] =
    glyph!(r#"<path d="M3 12a9 9 0 1 0 9-9 9.75 9.75 0 0 0-6.74 2.74L3 8"/><path d="M3 3v5h5"/>"#);
pub const TABLE2: &[u8] = glyph!(
    r#"<path d="M3 9h18"/><path d="M9 3v18"/><rect x="3" y="3" width="18" height="18" rx="2"/>"#
);
pub const CHECK_CHECK: &[u8] =
    glyph!(r#"<path d="M18 6 7 17l-5-5"/><path d="m22 10-7.5 7.5L13 16"/>"#);
pub const CIRCLE_CHECK: &[u8] =
    glyph!(r#"<circle cx="12" cy="12" r="10"/><path d="m16 9-5.5 5.5L8 12"/>"#);
pub const COPY: &[u8] = glyph!(
    r#"<rect width="14" height="14" x="8" y="8" rx="2" ry="2"/><path d="M4 16c-1.1 0-2-.9-2-2V4c0-1.1.9-2 2-2h10c1.1 0 2 .9 2 2"/>"#
);
pub const DOWNLOAD: &[u8] = glyph!(
    r#"<path d="M12 15V3"/><path d="M21 15v4a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-4"/><path d="m7 10 5 5 5-5"/>"#
);
pub const FILE_CODE2: &[u8] = glyph!(
    r#"<path d="M4 12.15V4a2 2 0 0 1 2-2h8a2.4 2.4 0 0 1 1.706.706l3.588 3.588A2.4 2.4 0 0 1 20 8v12a2 2 0 0 1-2 2h-3.35"/><path d="M14 2v5a1 1 0 0 0 1 1h5"/><path d="m5 16-3 3 3 3"/><path d="m9 22 3-3-3-3"/>"#
);
pub const ARROW_DOWN: &[u8] = glyph!(r#"<path d="M12 5v14"/><path d="m19 12-7 7-7-7"/>"#);
pub const ARROW_UP: &[u8] = glyph!(r#"<path d="m5 12 7-7 7 7"/><path d="M12 19V5"/>"#);
pub const SEARCH: &[u8] = glyph!(r#"<path d="m21 21-4.34-4.34"/><circle cx="11" cy="11" r="8"/>"#);
pub const HASH: &[u8] = glyph!(
    r#"<line x1="4" x2="20" y1="9" y2="9"/><line x1="4" x2="20" y1="15" y2="15"/><line x1="10" x2="8" y1="3" y2="21"/><line x1="16" x2="14" y1="3" y2="21"/>"#
);
pub const LIST_CHECKS: &[u8] = glyph!(
    r#"<path d="M13 5h8"/><path d="M13 12h8"/><path d="M13 19h8"/><path d="m3 17 2 2 4-4"/><path d="m3 7 2 2 4-4"/>"#
);
pub const ROWS3: &[u8] = glyph!(
    r#"<rect width="18" height="18" x="3" y="3" rx="2"/><path d="M21 9H3"/><path d="M21 15H3"/>"#
);

pub const BOOK: &[u8] = glyph!(
    r#"<path d="M12 6c-3-2-6-2-10-1v14c4-1 7-1 10 1 3-2 6-2 10-1V5c-4-1-7-1-10 1Zm0 0v14"/>"#
);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn themeable_svg_art_uses_rounded_strokes_and_no_fills() {
        for art in [BRAND, BEFORE, AFTER, KEY_ROUND, CIRCLE_CHECK] {
            let svg = std::str::from_utf8(art).unwrap();
            assert!(svg.contains(r#"stroke-linejoin="round""#));
            assert!(svg.contains(r#"stroke-linecap="round""#));
            assert!(svg.contains(r#"fill="none""#));
            assert_eq!(svg.matches("fill=").count(), 1);
        }
    }
}
