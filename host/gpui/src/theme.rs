//! Crisp dark themes matching the zero-reader-chrome Full-App Mode design.

/// Switchable native shell themes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum ThemeKind {
    /// Primary deep charcoal surface (`#121214` canvas, `#1c1c20` cards).
    #[default]
    Charcoal,
    /// Cool midnight slate surface (`#0e1116` canvas, `#171b22` cards).
    Midnight,
    /// Warm low-glare graphite surface (`#151413` canvas, `#201e1c` cards).
    Graphite,
}

impl ThemeKind {
    pub const ALL: [ThemeKind; 3] = [Self::Charcoal, Self::Midnight, Self::Graphite];

    pub fn label(self) -> &'static str {
        match self {
            Self::Charcoal => "Charcoal",
            Self::Midnight => "Midnight",
            Self::Graphite => "Graphite",
        }
    }

    pub fn next(self) -> Self {
        match self {
            Self::Charcoal => Self::Midnight,
            Self::Midnight => Self::Graphite,
            Self::Graphite => Self::Charcoal,
        }
    }

    pub fn palette(self) -> Palette {
        match self {
            Self::Charcoal => Palette {
                bg: 0x121214,
                surface: 0x1c1c20,
                surface_raised: 0x242429,
                border: 0x2e2e36,
                fg: 0xf4f4f6,
                fg_muted: 0x9b9ba6,
                accent: 0x3b82f6,
                ok_bg: 0x163826,
                ok_fg: 0x4ade80,
                warn_fg: 0xf59e0b,
                danger: 0xef4444,
            },
            Self::Midnight => Palette {
                bg: 0x0e1116,
                surface: 0x161b22,
                surface_raised: 0x1f2630,
                border: 0x2d3644,
                fg: 0xf0f4f8,
                fg_muted: 0x8f9bad,
                accent: 0x60a5fa,
                ok_bg: 0x133528,
                ok_fg: 0x34d399,
                warn_fg: 0xfbbf24,
                danger: 0xf87171,
            },
            Self::Graphite => Palette {
                bg: 0x151413,
                surface: 0x201e1c,
                surface_raised: 0x292624,
                border: 0x36322e,
                fg: 0xf5f2ee,
                fg_muted: 0xa39d96,
                accent: 0xe09145,
                ok_bg: 0x1c3525,
                ok_fg: 0x6ee7b7,
                warn_fg: 0xf59e0b,
                danger: 0xf87171,
            },
        }
    }
}

/// Packed `0xRRGGBB` color palette for zero-allocation frame rendering.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Palette {
    pub bg: u32,
    pub surface: u32,
    pub surface_raised: u32,
    pub border: u32,
    pub fg: u32,
    pub fg_muted: u32,
    pub accent: u32,
    pub ok_bg: u32,
    pub ok_fg: u32,
    pub warn_fg: u32,
    pub danger: u32,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn theme_cycles_all_variants() {
        let mut t = ThemeKind::default();
        let seen = [t, t.next(), t.next().next()];
        assert_eq!(seen, ThemeKind::ALL);
        t = t.next().next().next();
        assert_eq!(t, ThemeKind::Charcoal);
    }

    #[test]
    fn palette_foreground_differs_from_background() {
        for kind in ThemeKind::ALL {
            let p = kind.palette();
            assert_ne!(p.bg, p.fg);
            assert_ne!(p.surface, p.border);
        }
    }
}
