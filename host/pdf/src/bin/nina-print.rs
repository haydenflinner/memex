//! `nina-print` — run a Nina print projection natively.
//!
//! The pipeline lives in Mimas source. This binary is only its host: it
//! supplies the standard library plus the small bit-exact primitives print
//! production cannot honestly reimplement as layout logic (QR error
//! correction and PDF inspection). Typst remains the print composer.

use lina::library;
use lina::native;
use lina::vm::{api::Api, conversion::Raisable, Ctx, Vm};

fn install<'gc>(api: &mut Api<'_, 'gc>) {
    library::std(api);
    let mut m = api.module("printcraft");
    m.add(qr_svg);
    m.add(pdf_pages);
    m.add(ink_centroid_x);
    m.add(png_clear_box);
    m.add(png_ink_mass);
}

/// `print::qr_svg(data, border)`. A QR code as a compact black-path SVG,
/// with `border` quiet modules on every side. Error correction is medium,
/// matching the frozen Python edition's `qrcode` call.
#[native]
#[effects()]
#[must_use]
fn qr_svg<'gc>(_ctx: Ctx<'gc>, data: &str, border: i64) -> Raisable<String> {
    if !(0..=16).contains(&border) {
        return Raisable::Raised(format!("print::qr_svg: border {border} is outside 0..16"));
    }
    let code = match qrcode::QrCode::new(data.as_bytes()) {
        Ok(code) => code,
        Err(e) => return Raisable::Raised(format!("print::qr_svg: {e}")),
    };
    let n = code.width() as i64;
    let q = border;
    let total = n + q * 2;
    let colors = code.to_colors();
    let mut paths = String::new();
    for row in 0..n {
        let mut col = 0;
        while col < n {
            if colors[(row * n + col) as usize] != qrcode::Color::Dark {
                col += 1;
                continue;
            }
            let start = col;
            while col < n && colors[(row * n + col) as usize] == qrcode::Color::Dark {
                col += 1;
            }
            paths.push_str(&format!(
                "M{} {}h{}v1h-{}z",
                start + q,
                row + q,
                col - start,
                col - start
            ));
        }
    }
    Raisable::Ok(format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{total}mm\" height=\"{total}mm\" viewBox=\"0 0 {total} {total}\"><path d=\"{paths}\" fill=\"#111\"/></svg>\n"
    ))
}

/// `print::ink_centroid_x(path)`. Ink-mass centroid as a fraction of image width.
#[native]
#[effects(io)]
#[must_use]
fn ink_centroid_x<'gc>(_ctx: Ctx<'gc>, path: &str) -> Raisable<f64> {
    let img = match image::open(path) {
        Ok(img) => img.to_luma8(),
        Err(e) => return Raisable::Raised(format!("print::ink_centroid_x: {path}: {e}")),
    };
    let width = img.width() as usize;
    let height = img.height() as usize;
    let threshold = 180u8;
    let mut rows = Vec::new();
    for y in 0..height {
        let mut count = 0u64;
        let mut mass = 0u64;
        for x in 0..width {
            let value = img.get_pixel(x as u32, y as u32)[0];
            if value < threshold {
                count += 1;
                mass += u64::from(threshold - value);
            }
        }
        if count > 4 {
            rows.push((y, count, mass));
        }
    }
    let mut bands: Vec<(usize, usize, u64)> = Vec::new();
    for (y, count, _) in rows {
        match bands.last_mut() {
            Some((_, end, band_count)) if y <= *end + 4 => {
                *end = y;
                *band_count += count;
            }
            _ => bands.push((y, y, count)),
        }
    }
    let mut mass = 0.0;
    let mut xmass = 0.0;
    for (start, end, count) in bands {
        if count <= 10 {
            continue;
        }
        for y in start..=end {
            for x in 0..width {
                let value = img.get_pixel(x as u32, y as u32)[0];
                if value < threshold {
                    let weight = f64::from(threshold - value);
                    mass += weight;
                    xmass += x as f64 * weight;
                }
            }
        }
    }
    if mass == 0.0 || width == 0 {
        return Raisable::Raised(format!("print::ink_centroid_x: {path}: no measurable ink"));
    }
    Raisable::Ok(xmass / mass / width as f64)
}


/// `print::png_clear_box(path, x, y, w, h)`. Clear a pixel rectangle to
/// transparent in a PNG, returning the number of pixels cleared. Print uses
/// this for production reserves whose geometry is known in page space.
#[native]
#[effects(io)]
#[must_use]
fn png_clear_box<'gc>(_ctx: Ctx<'gc>, path: &str, x: i64, y: i64, w: i64, h: i64) -> Raisable<i64> {
    if x < 0 || y < 0 || w < 0 || h < 0 {
        return Raisable::Raised(format!("print::png_clear_box: negative geometry {x},{y} {w}x{h}"));
    }
    let mut img = match image::open(path) {
        Ok(img) => img.to_rgba8(),
        Err(e) => return Raisable::Raised(format!("print::png_clear_box: {path}: {e}")),
    };
    let x1 = (x as u32).min(img.width());
    let y1 = (y as u32).min(img.height());
    let x2 = ((x + w) as u32).min(img.width());
    let y2 = ((y + h) as u32).min(img.height());
    let mut cleared = 0i64;
    for yy in y1..y2 {
        for xx in x1..x2 {
            img.put_pixel(xx, yy, image::Rgba([0, 0, 0, 0]));
            cleared += 1;
        }
    }
    if let Err(e) = img.save(path) {
        return Raisable::Raised(format!("print::png_clear_box: save {path}: {e}"));
    }
    Raisable::Ok(cleared)
}

/// `print::png_ink_mass(path, x, y, w, h)`. Mean alpha-weighted darkness in
/// a pixel rectangle, 0 for transparent/white and 1 for opaque black.
#[native]
#[effects(io)]
#[must_use]
fn png_ink_mass<'gc>(_ctx: Ctx<'gc>, path: &str, x: i64, y: i64, w: i64, h: i64) -> Raisable<f64> {
    if x < 0 || y < 0 || w <= 0 || h <= 0 {
        return Raisable::Raised(format!("print::png_ink_mass: bad geometry {x},{y} {w}x{h}"));
    }
    let img = match image::open(path) {
        Ok(img) => img.to_rgba8(),
        Err(e) => return Raisable::Raised(format!("print::png_ink_mass: {path}: {e}")),
    };
    let x1 = (x as u32).min(img.width());
    let y1 = (y as u32).min(img.height());
    let x2 = ((x + w) as u32).min(img.width());
    let y2 = ((y + h) as u32).min(img.height());
    if x1 >= x2 || y1 >= y2 {
        return Raisable::Raised(format!("print::png_ink_mass: empty region in {path}"));
    }
    let mut mass = 0.0f64;
    for yy in y1..y2 {
        for xx in x1..x2 {
            let p = img.get_pixel(xx, yy).0;
            let alpha = f64::from(p[3]) / 255.0;
            let luma = (0.2126 * f64::from(p[0]) + 0.7152 * f64::from(p[1]) + 0.0722 * f64::from(p[2])) / 255.0;
            mass += alpha * (1.0 - luma);
        }
    }
    Raisable::Ok(mass / f64::from((x2 - x1) * (y2 - y1)))
}

/// `print::pdf_pages(path)`. Page count of a PDF, parsed by lopdf.
#[native]
#[effects(io)]
#[must_use]
fn pdf_pages<'gc>(_ctx: Ctx<'gc>, path: &str) -> Raisable<i64> {
    match lopdf::Document::load(path) {
        Ok(doc) => Raisable::Ok(doc.get_pages().len() as i64),
        Err(e) => Raisable::Raised(format!("print::pdf_pages: {path}: {e}")),
    }
}

fn usage() -> ! {
    eprintln!("usage: nina-print <script.mim> [-- script-args…]");
    std::process::exit(2)
}

fn main() {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() {
        usage();
    }
    let path = args.remove(0);
    if path == "--help" || path == "-h" {
        usage();
    }
    if args.first().is_some_and(|a| a == "--") {
        args.remove(0);
    }
    let source = match std::fs::read_to_string(&path) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("nina-print: read {path}: {e}");
            std::process::exit(2);
        }
    };
    let mut vm = match Vm::compile_files(&[(path.as_str(), source.as_str())], install) {
        Ok(vm) => vm,
        Err(e) => {
            eprintln!("nina-print: compile {path}: {e}");
            std::process::exit(1);
        }
    };
    let mut script_args = Vec::with_capacity(args.len() + 1);
    script_args.push(path.clone());
    script_args.extend(args);
    vm.fixture::<library::ScriptArgs>().set(script_args);
    if let Err(e) = vm.run() {
        eprintln!("nina-print: {e}");
        std::process::exit(1);
    }
    let checks = vm.run_tests();
    let failed = checks.iter().filter(|c| c.error.is_some()).count();
    if failed != 0 {
        for check in checks.iter().filter(|c| c.error.is_some()) {
            eprintln!("check {}: {}", check.name, check.error.as_deref().unwrap_or("failed"));
        }
        std::process::exit(1);
    }
}
