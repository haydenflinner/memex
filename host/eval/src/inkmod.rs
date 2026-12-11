//! `ink::`, the page's rendered ink as something a game can touch.
//!
//! A `sprite` card is a capture frame: `game::sprite("hill", x, y)` draws
//! the bake of whatever renders inside it, ink included, one bitmap pixel
//! per game px. `ink::color("hill", x, y)` reads that same bake at a point
//! in the sprite's own px (y down from its top-left corner, the way
//! `game::sprite` places it). A game's rules then say what each colour
//! means — `if ink::color(page.hill, x, y) == "green" { … }` — so the
//! floor is the ink the user drew, not a second shape beside it.
//!
//! The VM never rasterizes. The host bakes the frame for drawing anyway;
//! when a program reads a name here, the frame's report asks for it
//! (`want_ink_bakes`), and the host copies the bake's RGBA in through
//! [`set_raster`]. When the ink changes, the host's bake cache drops the
//! bitmap, the next draw re-bakes it, and the host feeds the new pixels.
//! Until the first feed lands every read answers "no ink"; `ink::ready`
//! tells a game when it can trust the answer.
// r[impl game.ink.read]

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};

use lina::native;
use lina::vm::{api::Api, Ctx, Px, PxRight, PxDown};

use crate::game::SpriteRef;

/// One fed bake: `w`×`h` RGBA, rows top-down (canvas order).
struct Raster {
    w: usize,
    h: usize,
    rgba: Vec<u8>,
}

/// The per-VM ink state: the fed rasters by lowercase name, and the names
/// the program has read (the host keeps those fed).
#[derive(Default)]
pub struct InkIo {
    rasters: RefCell<BTreeMap<String, Raster>>,
    wanted: RefCell<BTreeSet<String>>,
}

fn io<'gc>(ctx: Ctx<'gc>) -> &'gc InkIo {
    ctx.fixture::<InkIo>()
}

/// The key a name is fed and read under. `game::sprite`'s host lookup is
/// case-blind, so this is too.
fn key(name: &str) -> String {
    name.to_lowercase()
}

/// Feed `name`'s bake: `w`×`h` RGBA bytes, rows top-down. A short buffer
/// is refused (the reads would index past it).
pub fn set_raster(vm: &lina::Vm, name: &str, w: usize, h: usize, rgba: Vec<u8>) -> Result<(), String> {
    if rgba.len() < w * h * 4 {
        return Err(format!("ink raster `{name}`: {} bytes for {w}×{h}, want {}", rgba.len(), w * h * 4));
    }
    vm.fixture::<InkIo>().rasters.borrow_mut().insert(key(name), Raster { w, h, rgba });
    Ok(())
}

/// The names the program has read with `ink::`, sorted. The host feeds
/// each of them, and feeds again when its bake changes.
pub fn wanted(vm: &lina::Vm) -> Vec<String> {
    vm.fixture::<InkIo>().wanted.borrow().iter().cloned().collect()
}

/// The RGBA at sprite-local `(x, y)`, y down from the top-left corner.
/// `None` outside the raster or before a feed.
fn pixel(ctx: Ctx, name: &str, x: f64, y: f64) -> Option<[u8; 4]> {
    let k = key(name);
    io(ctx).wanted.borrow_mut().insert(k.clone());
    let rasters = io(ctx).rasters.borrow();
    let r = rasters.get(&k)?;
    if !(x >= 0.0 && y >= 0.0) {
        return None;
    }
    let (col, row) = (x.floor() as usize, y.floor() as usize);
    if col >= r.w || row >= r.h {
        return None;
    }
    let i = (row * r.w + col) * 4;
    Some([r.rgba[i], r.rgba[i + 1], r.rgba[i + 2], r.rgba[i + 3]])
}

/// Below this alpha a pixel is paper: a stroke's soft edge is not ink.
const INK_ALPHA: u8 = 128;

/// A pixel's colour family, the word a rule names it by: `red`, `orange`,
/// `yellow`, `green`, `cyan`, `blue`, `purple`, `pink`, `brown`, `black`,
/// `gray`, `white`, or `""` for paper. Hue buckets on HSV; a grey pixel
/// (saturation under 0.25) names its lightness instead.
pub fn color_name([r, g, b, a]: [u8; 4]) -> &'static str {
    if a < INK_ALPHA {
        return "";
    }
    let (r, g, b) = (r as f64 / 255.0, g as f64 / 255.0, b as f64 / 255.0);
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let v = max;
    let s = if max > 0.0 { (max - min) / max } else { 0.0 };
    if v < 0.2 {
        return "black";
    }
    if s < 0.25 {
        return if v < 0.3 {
            "black"
        } else if v > 0.85 {
            "white"
        } else {
            "gray"
        };
    }
    let d = max - min;
    let h = if max == r {
        60.0 * ((g - b) / d).rem_euclid(6.0)
    } else if max == g {
        60.0 * ((b - r) / d + 2.0)
    } else {
        60.0 * ((r - g) / d + 4.0)
    };
    match h {
        h if !(15.0..345.0).contains(&h) => "red",
        h if h < 45.0 => {
            if v < 0.6 {
                "brown"
            } else {
                "orange"
            }
        }
        h if h < 70.0 => "yellow",
        h if h < 170.0 => "green",
        h if h < 195.0 => "cyan",
        h if h < 260.0 => "blue",
        h if h < 300.0 => "purple",
        _ => "pink",
    }
}

/// `ink::color(name, x, y)`, the colour family of the ink at `(x, y)` in
/// sprite `name`'s own px (y down from its top-left corner, where
/// `game::sprite(name, sx, sy)` puts it at `(sx, sy)`): `"green"`,
/// `"red"`, … or `""` where there is no ink, outside the frame, or before
/// the first bake arrives. The word list is `color_name`'s. Write the
/// rule that says what a colour means in your game:
/// `fn solid(c: str) -> bool { c == "green" || c == "red" }`.
#[native]
#[effects(doc)]
fn color<'gc>(ctx: Ctx<'gc>, name: SpriteRef, x: PxRight, y: PxDown) -> String {
    pixel(ctx, &name.0, x.0, y.0).map_or("", color_name).to_string()
}

/// `ink::at(name, x, y)`, the exact ink colour at `(x, y)` as `"#rrggbb"`,
/// or `""` for paper (alpha under one half), outside, or before the first
/// bake. The same point convention as `ink::color`.
#[native]
#[effects(doc)]
fn at<'gc>(ctx: Ctx<'gc>, name: SpriteRef, x: PxRight, y: PxDown) -> String {
    match pixel(ctx, &name.0, x.0, y.0) {
        Some(p) if p[3] >= INK_ALPHA => format!("#{:02x}{:02x}{:02x}", p[0], p[1], p[2]),
        _ => String::new(),
    }
}

/// `ink::ready(name)`, has the host fed `name`'s bake yet? Reads answer
/// "no ink" until it has, so a game holds its bodies still until then.
#[native]
#[effects(doc)]
fn ready<'gc>(ctx: Ctx<'gc>, name: SpriteRef) -> bool {
    let k = key(&name.0);
    io(ctx).wanted.borrow_mut().insert(k.clone());
    io(ctx).rasters.borrow().contains_key(&k)
}

/// `ink::width(name)`, the fed bake's width in px (0 before a feed). The
/// same size `game::sprite(name, x, y)` draws it at.
#[native]
#[effects(doc)]
fn width<'gc>(ctx: Ctx<'gc>, name: SpriteRef) -> Px {
    let k = key(&name.0);
    io(ctx).wanted.borrow_mut().insert(k.clone());
    Px(io(ctx).rasters.borrow().get(&k).map_or(0.0, |r| r.w as f64))
}

/// `ink::height(name)`, the fed bake's height in px (0 before a feed).
#[native]
#[effects(doc)]
fn height<'gc>(ctx: Ctx<'gc>, name: SpriteRef) -> Px {
    let k = key(&name.0);
    io(ctx).wanted.borrow_mut().insert(k.clone());
    Px(io(ctx).rasters.borrow().get(&k).map_or(0.0, |r| r.h as f64))
}

/// Install `ink`. Part of every runtime's library; only a game session's
/// host feeds it, so elsewhere every read answers "no ink".
pub fn install<'gc>(api: &mut Api<'_, 'gc>) {
    let mut m = api.module("ink");
    m.add(color);
    m.add(at);
    m.add(ready);
    m.add(width);
    m.add(height);
}

#[cfg(test)]
mod tests {
    use super::color_name;

    #[test]
    fn names_the_colour_families() {
        assert_eq!(color_name([0, 0, 0, 0]), "");
        assert_eq!(color_name([255, 0, 0, 100]), "");
        assert_eq!(color_name([230, 40, 40, 255]), "red");
        assert_eq!(color_name([40, 170, 60, 255]), "green");
        assert_eq!(color_name([40, 80, 220, 255]), "blue");
        assert_eq!(color_name([250, 210, 40, 255]), "yellow");
        assert_eq!(color_name([20, 20, 20, 255]), "black");
        assert_eq!(color_name([128, 128, 128, 255]), "gray");
        assert_eq!(color_name([250, 250, 250, 255]), "white");
        assert_eq!(color_name([240, 140, 30, 255]), "orange");
        assert_eq!(color_name([120, 70, 30, 255]), "brown");
    }
}
