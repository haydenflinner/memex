//! Queue-based scanline flood fill and Magic Wand contiguous selection.

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SelectionMode {
    #[default]
    Replace,
    Add,
    Subtract,
    Intersect,
}

#[inline]
fn color_matches(buf: &[u8], off: usize, seed: [u8; 4], tol: u8) -> bool {
    buf[off].abs_diff(seed[0]) <= tol
        && buf[off + 1].abs_diff(seed[1]) <= tol
        && buf[off + 2].abs_diff(seed[2]) <= tol
        && buf[off + 3].abs_diff(seed[3]) <= tol
}

/// Queue-based scanline contiguous flood region finder over a flat RGBA8 buffer (`w × h`).
/// Returns a `w * h` mask (`255` inside contiguous tolerance region, `0` outside),
/// respecting an optional `clip_mask` (`0` blocks traversal).
pub fn scanline_contiguous_mask(
    rgba: &[u8],
    w: u32,
    h: u32,
    seed_x: i32,
    seed_y: i32,
    tolerance: f32,
    clip_mask: Option<&[u8]>,
) -> Vec<u8> {
    let wi = w as usize;
    let hi = h as usize;
    let mut mask = vec![0u8; wi * hi];
    if seed_x < 0 || seed_y < 0 || seed_x >= w as i32 || seed_y >= h as i32 {
        return mask;
    }
    let sx = seed_x as usize;
    let sy = seed_y as usize;
    let start_idx = sy * wi + sx;
    if let Some(clip) = clip_mask {
        if clip[start_idx] == 0 {
            return mask;
        }
    }

    let tol = tolerance.round().clamp(0.0, 255.0) as u8;
    let s_off = start_idx * 4;
    let seed = [rgba[s_off], rgba[s_off + 1], rgba[s_off + 2], rgba[s_off + 3]];

    let mut visited = vec![false; wi * hi];
    let mut stack = vec![(sx, sy)];

    while let Some((cx, cy)) = stack.pop() {
        let row_off = cy * wi;
        let mut lx = cx;
        while lx > 0 {
            let p_idx = row_off + (lx - 1);
            if visited[p_idx]
                || clip_mask.is_some_and(|c| c[p_idx] == 0)
                || !color_matches(rgba, p_idx * 4, seed, tol)
            {
                break;
            }
            lx -= 1;
        }

        let mut x = lx;
        let mut span_above = false;
        let mut span_below = false;
        while x < wi {
            let idx = row_off + x;
            if visited[idx]
                || clip_mask.is_some_and(|c| c[idx] == 0)
                || !color_matches(rgba, idx * 4, seed, tol)
            {
                break;
            }
            visited[idx] = true;
            mask[idx] = 255;

            if cy > 0 {
                let up_idx = idx - wi;
                let up_ok = !visited[up_idx]
                    && clip_mask.map_or(true, |c| c[up_idx] != 0)
                    && color_matches(rgba, up_idx * 4, seed, tol);
                if !span_above && up_ok {
                    stack.push((x, cy - 1));
                    span_above = true;
                } else if span_above && !up_ok {
                    span_above = false;
                }
            }

            if cy + 1 < hi {
                let dn_idx = idx + wi;
                let dn_ok = !visited[dn_idx]
                    && clip_mask.map_or(true, |c| c[dn_idx] != 0)
                    && color_matches(rgba, dn_idx * 4, seed, tol);
                if !span_below && dn_ok {
                    stack.push((x, cy + 1));
                    span_below = true;
                } else if span_below && !dn_ok {
                    span_below = false;
                }
            }
            x += 1;
        }
    }

    mask
}

/// Combine a freshly computed selection mask with an optional previous selection mask.
pub fn combine_selection_masks(
    wand: &[u8],
    prev: Option<&[u8]>,
    mode: SelectionMode,
) -> (Vec<u8>, usize) {
    let n = wand.len();
    let mut out = vec![0u8; n];
    let mut count = 0usize;
    for i in 0..n {
        let hit = wand[i] > 0;
        let p = prev.map_or(0, |pm| pm[i]);
        let v = match mode {
            SelectionMode::Replace => if hit { 255 } else { 0 },
            SelectionMode::Add => if hit { 255 } else { p },
            SelectionMode::Subtract => if hit { 0 } else { p },
            SelectionMode::Intersect => if hit && p > 0 { p } else { 0 },
        };
        out[i] = v;
        if v > 0 {
            count += 1;
        }
    }
    (out, count)
}
