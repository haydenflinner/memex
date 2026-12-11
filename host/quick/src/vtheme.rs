//! The Vannevar Memex palette for Quick and the Memex window.
//!
//! The web editor's chrome (`host/web/src/app/styles/theme.css`) wears one
//! hue, Redbud `#9f0f80`, on cool white paper and near-black ink. Quick
//! wears the same family so the launcher, the page window and the embedded
//! Memex read as one product. Light is the default. Dark follows the Mac
//! appearance and uses a plum ground with a lifted Redbud glow. Never beige.
//!
//! The colors go in as a gpui-kit theme set, so every kit component
//! (buttons, inputs, scrollbars, lists) takes them without per-call styling.

use std::rc::Rc;

use gpui_kit::component::{Theme, ThemeMode, ThemeSet};
use gpui_kit::{App, Hsla, Rgba, WindowAppearance};

/// The brand hue: the main button, the selected row, the note chip.
pub const REDBUD: u32 = 0x9f0f80;
/// Redbud on the dark ground: text and glyphs.
pub const GLOW: u32 = 0xe879f9;
/// Redbud on the dark ground: filled surfaces.
pub const GLOW_FILL: u32 = 0xd946ef;
/// Light ground and dark ground. The Memex window paints its background
/// with these before the web app loads, so it never flashes the wrong one.
pub const PAPER: u32 = 0xffffff;
pub const PLUM: u32 = 0x120e17;

const THEMES: &str = r##"{
  "name": "Vannevar Memex",
  "author": "Vannevar",
  "themes": [
    {
      "name": "Vannevar Studio",
      "mode": "light",
      "radius": 8,
      "colors": {
        "background": "#ffffff",
        "foreground": "#18141f",
        "border": "#e6e2ec",
        "window.border": "#d9d4e1",
        "ring": "#9f0f80",
        "caret": "#9f0f80",
        "selection.background": "#9f0f8033",
        "accent.background": "#f6eef6",
        "accent.foreground": "#7d0563",
        "muted.background": "#f3f1f6",
        "muted.foreground": "#5d5768",
        "input.border": "#dcd7e3",
        "list.background": "#ffffff",
        "list.even.background": "#faf9fc",
        "list.hover.background": "#f6f3f8",
        "list.active.background": "#9f0f8014",
        "list.active.border": "#9f0f80",
        "popover.background": "#ffffff",
        "popover.foreground": "#18141f",
        "primary.background": "#9f0f80",
        "primary.hover.background": "#8a0c6f",
        "primary.active.background": "#7d0563",
        "primary.foreground": "#ffffff",
        "secondary.background": "#f8f7fb",
        "secondary.hover.background": "#f1eef5",
        "secondary.active.background": "#e9e5ef",
        "secondary.foreground": "#18141f",
        "link": "#9f0f80",
        "link.hover": "#7d0563",
        "link.active": "#7d0563",
        "sidebar.background": "#f8f7fb",
        "sidebar.foreground": "#18141f",
        "sidebar.border": "#ebe7f0",
        "sidebar.accent.background": "#ffffff",
        "sidebar.accent.foreground": "#9f0f80",
        "sidebar.primary.background": "#9f0f80",
        "sidebar.primary.foreground": "#ffffff",
        "scrollbar.background": "#ffffff00",
        "scrollbar.thumb.background": "#d9d4e1",
        "scrollbar.thumb.hover.background": "#bdb6c8",
        "tab.background": "#ffffff00",
        "tab.active.background": "#ffffff",
        "tab.active.foreground": "#18141f",
        "tab.foreground": "#5d5768",
        "tab_bar.background": "#f8f7fb",
        "title_bar.background": "#f8f7fb",
        "title_bar.border": "#ebe7f0",
        "danger.background": "#c73831",
        "danger.foreground": "#ffffff",
        "success.background": "#007d50",
        "success.foreground": "#ffffff",
        "warning.background": "#a35f00",
        "warning.foreground": "#ffffff",
        "info.background": "#9f0f80",
        "info.foreground": "#ffffff",
        "switch.background": "#d9d4e1",
        "slider.background": "#9f0f80",
        "slider.thumb.background": "#ffffff",
        "progress.bar.background": "#9f0f80",
        "base.blue": "#9f0f80",
        "base.blue.light": "#f6eef6",
        "base.magenta": "#9f0f80",
        "base.magenta.light": "#f6eef6",
        "base.red": "#c73831",
        "base.green": "#007d50"
      }
    },
    {
      "name": "Vannevar Night",
      "mode": "dark",
      "radius": 8,
      "colors": {
        "background": "#120e17",
        "foreground": "#f4f0f7",
        "border": "#2d2438",
        "window.border": "#3a2f47",
        "ring": "#e879f9",
        "caret": "#e879f9",
        "selection.background": "#d946ef40",
        "accent.background": "#2a1f35",
        "accent.foreground": "#f0abfc",
        "muted.background": "#221a2c",
        "muted.foreground": "#b3a8bf",
        "input.border": "#3a2f47",
        "list.background": "#120e17",
        "list.even.background": "#161119",
        "list.hover.background": "#1f1828",
        "list.active.background": "#d946ef24",
        "list.active.border": "#e879f9",
        "popover.background": "#1b1523",
        "popover.foreground": "#f4f0f7",
        "primary.background": "#d946ef",
        "primary.hover.background": "#e879f9",
        "primary.active.background": "#c026d3",
        "primary.foreground": "#120e17",
        "secondary.background": "#1b1523",
        "secondary.hover.background": "#251d2f",
        "secondary.active.background": "#2d2438",
        "secondary.foreground": "#f4f0f7",
        "link": "#e879f9",
        "link.hover": "#f0abfc",
        "link.active": "#f0abfc",
        "sidebar.background": "#1b1523",
        "sidebar.foreground": "#f4f0f7",
        "sidebar.border": "#2d2438",
        "sidebar.accent.background": "#2a1f35",
        "sidebar.accent.foreground": "#e879f9",
        "sidebar.primary.background": "#d946ef",
        "sidebar.primary.foreground": "#120e17",
        "scrollbar.background": "#12101700",
        "scrollbar.thumb.background": "#3a2f47",
        "scrollbar.thumb.hover.background": "#55466a",
        "tab.background": "#12101700",
        "tab.active.background": "#1b1523",
        "tab.active.foreground": "#f4f0f7",
        "tab.foreground": "#b3a8bf",
        "tab_bar.background": "#120e17",
        "title_bar.background": "#1b1523",
        "title_bar.border": "#2d2438",
        "danger.background": "#e5484d",
        "danger.foreground": "#ffffff",
        "success.background": "#3dd68c",
        "success.foreground": "#120e17",
        "warning.background": "#f5a524",
        "warning.foreground": "#120e17",
        "info.background": "#d946ef",
        "info.foreground": "#120e17",
        "switch.background": "#3a2f47",
        "slider.background": "#d946ef",
        "slider.thumb.background": "#f4f0f7",
        "progress.bar.background": "#d946ef",
        "base.blue": "#e879f9",
        "base.blue.light": "#2a1f35",
        "base.magenta": "#e879f9",
        "base.magenta.light": "#2a1f35",
        "base.red": "#ff8a7a",
        "base.green": "#7fd4a8"
      }
    }
  ]
}"##;

/// Install the Vannevar light and dark themes and pick the one that matches
/// the Mac appearance now.
pub fn install(cx: &mut App) {
    let set: ThemeSet = match serde_json::from_str(THEMES) {
        Ok(set) => set,
        Err(e) => {
            // A typo in the table above must not cost the user their panel.
            eprintln!("nina-quick: Vannevar theme did not parse ({e}); keeping the kit default");
            return;
        }
    };
    let mut light = None;
    let mut dark = None;
    for config in set.themes {
        if config.mode.is_dark() { dark = Some(config) } else { light = Some(config) }
    }
    if let (Some(light), Some(dark)) = (light, dark) {
        let theme = Theme::global_mut(cx);
        theme.light_theme = Rc::new(light);
        theme.dark_theme = Rc::new(dark);
    }
    follow(cx.window_appearance(), cx);
}

/// Re-pick light or dark after the Mac appearance changes.
pub fn follow(appearance: WindowAppearance, cx: &mut App) {
    Theme::change(mode_for(appearance), None, cx);
}

pub fn mode_for(appearance: WindowAppearance) -> ThemeMode {
    match appearance {
        WindowAppearance::Dark | WindowAppearance::VibrantDark => ThemeMode::Dark,
        WindowAppearance::Light | WindowAppearance::VibrantLight => ThemeMode::Light,
    }
}

/// The brand accent for text and glyphs on the current ground.
pub fn accent(dark: bool) -> Hsla {
    hex(if dark { GLOW } else { REDBUD })
}

/// The brand accent for filled surfaces on the current ground.
pub fn accent_fill(dark: bool) -> Hsla {
    hex(if dark { GLOW_FILL } else { REDBUD })
}

/// The ink on an accent fill.
pub fn on_accent(dark: bool) -> Hsla {
    hex(if dark { PLUM } else { PAPER })
}

/// The ground the Memex window shows before its first web frame, as
/// 0..1 sRGB for AppKit.
pub fn window_ground(dark: bool) -> (f64, f64, f64) {
    let c = if dark { PLUM } else { PAPER };
    (
        ((c >> 16) & 0xff) as f64 / 255.0,
        ((c >> 8) & 0xff) as f64 / 255.0,
        (c & 0xff) as f64 / 255.0,
    )
}

pub fn hex(rgb: u32) -> Hsla {
    Rgba {
        r: ((rgb >> 16) & 0xff) as f32 / 255.0,
        g: ((rgb >> 8) & 0xff) as f32 / 255.0,
        b: (rgb & 0xff) as f32 / 255.0,
        a: 1.0,
    }
    .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn theme_set_parses_both_modes() {
        let set: ThemeSet = serde_json::from_str(THEMES).expect("theme json");
        assert_eq!(set.themes.len(), 2);
        assert!(set.themes.iter().any(|t| t.mode.is_dark()));
        assert!(set.themes.iter().any(|t| !t.mode.is_dark()));
    }

    #[test]
    fn redbud_is_the_light_accent_and_never_beige() {
        assert!(THEMES.contains("\"primary.background\": \"#9f0f80\""));
        assert!(THEMES.contains("\"background\": \"#ffffff\""));
        assert!(THEMES.contains("\"background\": \"#120e17\""));
        // The old Quick ground and the web's retired beige stay out.
        for beige in ["#f6f4ef", "#fffcf0", "#26211c"] {
            assert!(!THEMES.to_ascii_lowercase().contains(beige), "{beige}");
        }
        assert_eq!(window_ground(false), (1.0, 1.0, 1.0));
        let (r, _, b) = window_ground(true);
        assert!(r < 0.1 && b < 0.1);
    }
}
