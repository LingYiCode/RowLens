//! Palette pairs stay local to the window, including deferred table rows
//! and canvas-based text inputs. No process-global mutable theme state.
use gpui::{Rgba, WindowAppearance, rgb, rgba};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum Appearance {
    #[default]
    System,
    Light,
    Dark,
}

impl Appearance {
    pub(super) fn window_override(self) -> Option<WindowAppearance> {
        match self {
            Self::System => None,
            Self::Light => Some(WindowAppearance::Light),
            Self::Dark => Some(WindowAppearance::Dark),
        }
    }

    pub(super) fn resolve(self, system: WindowAppearance) -> Theme {
        match self.window_override().unwrap_or(system) {
            WindowAppearance::Light | WindowAppearance::VibrantLight => Theme::Light,
            WindowAppearance::Dark | WindowAppearance::VibrantDark => Theme::Dark,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Theme {
    Light,
    Dark,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Tone(u32, u32);

impl Theme {
    pub(super) fn paint(self, tone: Tone) -> Rgba {
        rgb(match self {
            Self::Light => tone.0,
            Self::Dark => tone.1,
        })
    }

    pub(super) fn scrim(self) -> Rgba {
        rgba(match self {
            Self::Light => 0x102c265c,
            Self::Dark => 0x040907ad,
        })
    }
}

// Core pairs match the offline report in web/report.css.
pub(super) const INK: Tone = Tone(0x172f2b, 0xeef5f2);
pub(super) const TEXT: Tone = Tone(0x374d48, 0xcfdedb);
pub(super) const MUTED: Tone = Tone(0x596f67, 0xa6b8b2);
pub(super) const PAPER: Tone = Tone(0xffffff, 0x18211f);
pub(super) const CANVAS: Tone = Tone(0xf5f7f6, 0x111817);
pub(super) const LINE: Tone = Tone(0xdce4e0, 0x34433f);
pub(super) const FAINT: Tone = Tone(0xebefed, 0x2a3733);
pub(super) const CONTROL: Tone = Tone(0x758a82, 0x82988f);
pub(super) const GREEN: Tone = Tone(0x106c5b, 0x70d8b7);
pub(super) const MINT: Tone = Tone(0xe4f4ed, 0x193d33);
pub(super) const PURPLE: Tone = Tone(0x5361a7, 0xb7c3ff);
pub(super) const LILAC: Tone = Tone(0xeff1ff, 0x2b3353);
pub(super) const RED: Tone = Tone(0xb33e3b, 0xffa7a3);
pub(super) const ROSE: Tone = Tone(0xffeeed, 0x492b2d);
pub(super) const AMBER: Tone = Tone(0x965008, 0xf4c078);
pub(super) const SAND: Tone = Tone(0xfff3df, 0x44341e);
pub(super) const SELECTED: Tone = Tone(0xebf6f1, 0x203b34);
pub(super) const HOVER: Tone = Tone(0xeaf1ee, 0x283832);
pub(super) const ON_GREEN: Tone = Tone(0xffffff, 0x10372d);

pub(super) const HEADER: Tone = Tone(0xedf2ef, 0x22302c);
pub(super) const BUTTON_EDGE: Tone = Tone(0xbacbc5, 0x536760);
pub(super) const PRESS: Tone = Tone(0xe1ebe7, 0x35483f);
pub(super) const GREEN_EDGE: Tone = Tone(0x0f6655, 0x70d8b7);
pub(super) const GREEN_FOCUS: Tone = Tone(0x0a4d41, 0x9debd2);
pub(super) const GREEN_HOVER: Tone = Tone(0x0c5d4f, 0x87e4c7);
pub(super) const GREEN_PRESS: Tone = Tone(0x10463b, 0x58c3a1);
pub(super) const DISABLED: Tone = Tone(0xdfe7e3, 0x2b3935);
pub(super) const ON_DISABLED: Tone = Tone(0x526a62, 0xa6b8b2);
pub(super) const ACTIVE_TAB: Tone = Tone(0x172f2b, 0x70d8b7);
pub(super) const ACTIVE_BADGE: Tone = Tone(0x36514b, 0x9ae8ce);
pub(super) const TIP: Tone = Tone(0x213b35, 0xd9ede5);
pub(super) const ON_TIP: Tone = Tone(0xffffff, 0x122e25);
pub(super) const TIP_LINK: Tone = Tone(0x98edcb, 0x095844);
pub(super) const WARNING_HOVER: Tone = Tone(0xffebcb, 0x523e24);
pub(super) const TEXT_SELECTION: Tone = Tone(0xc3e9dc, 0x275e4f);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_system_mode_tracks_the_current_window() {
        for mode in [WindowAppearance::Light, WindowAppearance::VibrantLight] {
            assert_eq!(Appearance::System.resolve(mode), Theme::Light);
            assert_eq!(Appearance::Dark.resolve(mode), Theme::Dark);
        }
        for mode in [WindowAppearance::Dark, WindowAppearance::VibrantDark] {
            assert_eq!(Appearance::System.resolve(mode), Theme::Dark);
            assert_eq!(Appearance::Light.resolve(mode), Theme::Light);
        }
    }

    fn luminance(color: Rgba) -> f32 {
        let linear = |x: f32| {
            if x <= 0.04045 {
                x / 12.92
            } else {
                ((x + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * linear(color.r) + 0.7152 * linear(color.g) + 0.0722 * linear(color.b)
    }

    #[test]
    fn text_and_controls_stay_legible_on_both_palettes() {
        for ui in [Theme::Light, Theme::Dark] {
            let check = |fg, bg, min| {
                let a = luminance(ui.paint(fg));
                let b = luminance(ui.paint(bg));
                let ratio = (a.max(b) + 0.05) / (a.min(b) + 0.05);
                assert!(ratio >= min, "{ui:?} {fg:?} on {bg:?}: {ratio}");
            };
            for bg in [PAPER, CANVAS, HEADER, SELECTED, HOVER, MINT] {
                for fg in [INK, TEXT, MUTED, GREEN, PURPLE] {
                    check(fg, bg, 4.5);
                }
                check(CONTROL, bg, 3.);
            }
            for bg in [
                GREEN,
                GREEN_PRESS,
                GREEN_HOVER,
                GREEN_FOCUS,
                ACTIVE_TAB,
                ACTIVE_BADGE,
            ] {
                check(ON_GREEN, bg, 4.5);
            }
            for (fg, bg) in [
                (PURPLE, LILAC),
                (RED, ROSE),
                (AMBER, SAND),
                (AMBER, WARNING_HOVER),
                (ON_TIP, TIP),
                (TIP_LINK, TIP),
                (INK, TEXT_SELECTION),
                (ON_DISABLED, DISABLED),
            ] {
                check(fg, bg, 4.5);
            }
        }
    }
}
