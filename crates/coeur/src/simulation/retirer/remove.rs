// SPDX-FileCopyrightText: 2026 ArtCraft Team and the PhotoCraft contributors
// SPDX-License-Identifier: MIT
// Repris de PhotoCraft (github.com/storytold/photocraft, e3a4bb5, crates/algo/src/remove.rs) ; sans `close_loops` ni `dilate` ; pixels interdits (`blocked`), réglages et annulation passés en paramètres.

//! The Remove Tool: fill a hole from its surroundings.
//!
//! * [`remove_with`]: the hole is completed by [`super::nonlocal::complete_with`] (patch-based,
//!   with texture features so the fill keeps the grain of its surroundings, thin wires included).
//! * [`hole_radius`]: how thick a hole is, which sets how many scales the completion uses.
//!
//! Buffers are interleaved `w × h × ch` normalised floats with `w × h` masks; deterministic.
//! `blocked` marks the pixels that are never copied from (they stay as they are).

use super::interrupt::{Cancelled, Interrupt};
use super::nonlocal::{Input, Params, complete_with};
use super::poisson::membrane_fill_with;

/// The largest chessboard distance from a hole cell to the nearest cell outside the hole (cells
/// beyond the grid don't count as outside: a hole at the canvas edge is not thinner for it).
/// `u32::MAX` when no cell lies outside the hole, 0 for a mask of the wrong size.
pub(super) fn hole_radius(w: usize, h: usize, hole: &[bool]) -> u32 {
    if hole.len() != w.saturating_mul(h) {
        return 0;
    }
    let mut d: Vec<u32> = hole.iter().map(|m| if *m { u32::MAX } else { 0 }).collect();
    let relax = |d: &mut Vec<u32>, i: usize, j: usize| {
        let v = d[j].saturating_add(1);
        if v < d[i] {
            d[i] = v;
        }
    };
    for y in 0..h {
        for x in 0..w {
            let i = y * w + x;
            if x > 0 {
                relax(&mut d, i, i - 1);
            }
            if y > 0 {
                relax(&mut d, i, i - w);
                if x > 0 {
                    relax(&mut d, i, i - w - 1);
                }
                if x + 1 < w {
                    relax(&mut d, i, i - w + 1);
                }
            }
        }
    }
    for y in (0..h).rev() {
        for x in (0..w).rev() {
            let i = y * w + x;
            if x + 1 < w {
                relax(&mut d, i, i + 1);
            }
            if y + 1 < h {
                relax(&mut d, i, i + w);
                if x + 1 < w {
                    relax(&mut d, i, i + w + 1);
                }
                if x > 0 {
                    relax(&mut d, i, i + w - 1);
                }
            }
        }
    }
    d.iter()
        .zip(hole)
        .filter(|(_, m)| **m)
        .map(|(v, _)| *v)
        .max()
        .unwrap_or(0)
}

/// Holes covering less than this share of their bounding box (a long stroke, scattered marks) are
/// completed tile by tile, so the work follows the hole rather than its bounding box.
const SPARSE: f64 = 0.25;
/// Smallest tile side, in pixels.
const MIN_TILE: usize = 256;

/// Fill `hole` in `img` from the pixels around it, never from the `blocked` ones. Returns the full
/// buffer (unchanged outside the hole); a buffer or mask of the wrong size comes back unchanged.
/// When no patch around the hole is clean, it is diffused from its edges instead; when no pixel at
/// all is known, it stays as it was.
///
/// A sparse hole is filled in tiles eight times its thickness (at least [`MIN_TILE`] pixels), row
/// by row, each with a margin of six times its thickness (at least 48 pixels): each tile sees the
/// ones before it as filled, so the fill runs on across tile edges.
pub(super) fn remove_with(
    input: Input<'_>,
    params: &Params,
    ctl: Interrupt,
) -> Result<Vec<f32>, Cancelled> {
    let Input {
        w,
        h,
        ch,
        img,
        hole,
        blocked,
    } = input;
    let n = w.saturating_mul(h);
    if ch == 0 || hole.len() != n || blocked.len() != n || img.len() != n.saturating_mul(ch) {
        return Ok(img.to_vec());
    }
    let (mut bx0, mut by0, mut bx1, mut by1, mut count) = (w, h, 0, 0, 0usize);
    for (i, _) in hole.iter().enumerate().filter(|(_, m)| **m) {
        let (x, y) = (i % w, i / w);
        (bx0, by0, bx1, by1, count) = (
            bx0.min(x),
            by0.min(y),
            bx1.max(x + 1),
            by1.max(y + 1),
            count + 1,
        );
    }
    if count == 0 {
        return Ok(img.to_vec());
    }
    let thickness = hole_radius(w, h, hole).min(1 << 20) as usize;
    let tile = (8 * thickness).max(MIN_TILE);
    let area = (bx1 - bx0) * (by1 - by0);
    if count as f64 >= SPARSE * area as f64 || (bx1 - bx0).max(by1 - by0) <= 2 * tile {
        return Ok(fill(input, params, ctl)?.unwrap_or_else(|| img.to_vec()));
    }
    let margin = (6 * thickness).max(48);
    let mut out = img.to_vec();
    let mut left = hole.to_vec();
    let origins: Vec<(usize, usize)> = (by0..by1)
        .step_by(tile)
        .flat_map(|y| (bx0..bx1).step_by(tile).map(move |x| (x, y)))
        .collect();
    for (k, &(tx0, ty0)) in origins.iter().enumerate() {
        ctl.check()?;
        let (tx1, ty1) = ((tx0 + tile).min(bx1), (ty0 + tile).min(by1));
        if !(ty0..ty1).any(|y| left[y * w + tx0..y * w + tx1].iter().any(|m| *m)) {
            continue;
        }
        let (x0, y0, x1, y1) = (
            tx0.saturating_sub(margin),
            ty0.saturating_sub(margin),
            (tx1 + margin).min(w),
            (ty1 + margin).min(h),
        );
        let ww = x1 - x0;
        let sub_img: Vec<f32> = (y0..y1)
            .flat_map(|y| out[(y * w + x0) * ch..(y * w + x1) * ch].iter().copied())
            .collect();
        let crop = |mask: &[bool]| -> Vec<bool> {
            (y0..y1)
                .flat_map(|y| mask[y * w + x0..y * w + x1].iter().copied())
                .collect()
        };
        let sub_hole = crop(&left);
        let sub_blocked = crop(blocked);
        let tile_params = Params {
            seed: params.seed.wrapping_add(k as u64),
            ..params.clone()
        };
        // A tile with nothing known at all is left for the pass over the whole grid, below.
        let Some(filled) = fill(
            Input {
                w: ww,
                h: y1 - y0,
                ch,
                img: &sub_img,
                hole: &sub_hole,
                blocked: &sub_blocked,
            },
            &tile_params,
            ctl,
        )?
        else {
            continue;
        };
        for y in ty0..ty1 {
            for x in tx0..tx1 {
                let i = y * w + x;
                if left[i] {
                    let j = (y - y0) * ww + (x - x0);
                    out[i * ch..(i + 1) * ch].copy_from_slice(&filled[j * ch..(j + 1) * ch]);
                    left[i] = false;
                }
            }
        }
    }
    if left.contains(&true)
        && let Some(rest) = fill(
            Input {
                w,
                h,
                ch,
                img: &out,
                hole: &left,
                blocked,
            },
            params,
            ctl,
        )?
    {
        out = rest;
    }
    Ok(out)
}

/// Complete one hole, or diffuse it when there is no fully-known patch to copy from; `None` when no
/// pixel is known.
fn fill(input: Input<'_>, params: &Params, ctl: Interrupt) -> Result<Option<Vec<f32>>, Cancelled> {
    if let Some(out) = complete_with(input, params, ctl)? {
        return Ok(Some(out));
    }
    let Input {
        w,
        h,
        ch,
        img,
        hole,
        blocked,
    } = input;
    let unknown: Vec<bool> = hole.iter().zip(blocked).map(|(h, b)| *h || *b).collect();
    if !unknown.contains(&false) {
        return Ok(None);
    }
    let smooth = membrane_fill_with(w, h, ch, img, &unknown, ctl)?;
    let mut out = img.to_vec();
    for (i, _) in hole.iter().enumerate().filter(|(_, m)| **m) {
        out[i * ch..(i + 1) * ch].copy_from_slice(&smooth[i * ch..(i + 1) * ch]);
    }
    Ok(Some(out))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn grid(w: usize, h: usize, f: impl Fn(usize, usize) -> bool) -> Vec<bool> {
        (0..w * h).map(|i| f(i % w, i / w)).collect()
    }

    #[test]
    fn radius_measures_the_thickest_part() {
        let (w, h) = (30, 30);
        let line = grid(w, h, |x, y| y == 10 && (5..25).contains(&x));
        assert_eq!(hole_radius(w, h, &line), 1);
        let block = grid(w, h, |x, y| (5..16).contains(&x) && (5..16).contains(&y));
        assert_eq!(hole_radius(w, h, &block), 6);
        assert_eq!(hole_radius(w, h, &vec![true; w * h]), u32::MAX);
        assert_eq!(hole_radius(w, h, &[true]), 0, "a mask of the wrong size");
    }

    fn run(
        w: usize,
        h: usize,
        ch: usize,
        img: &[f32],
        hole: &[bool],
        seed: u64,
    ) -> Result<Vec<f32>, Cancelled> {
        let blocked = vec![false; hole.len()];
        remove_with(
            Input {
                w,
                h,
                ch,
                img,
                hole,
                blocked: &blocked,
            },
            &Params {
                seed,
                ..Params::default()
            },
            Interrupt::NONE,
        )
    }

    /// A hole in a horizontal gradient is filled close to the gradient, both thin and wide.
    #[test]
    fn removes_thin_and_wide_holes_from_a_gradient() {
        let (w, h, ch) = (64, 48, 2);
        let truth: Vec<f32> = (0..w * h)
            .flat_map(|i| [(i % w) as f32 / w as f32, 1.0])
            .collect();
        for hole in [
            grid(w, h, |x, y| y == 24 && (10..54).contains(&x)),
            grid(w, h, |x, y| (24..40).contains(&x) && (16..32).contains(&y)),
        ] {
            let mut img = truth.clone();
            for (i, m) in hole.iter().enumerate() {
                if *m {
                    img[i * ch] = 1.0;
                }
            }
            let out = run(w, h, ch, &img, &hole, 7).unwrap();
            for (i, m) in hole.iter().enumerate() {
                if *m {
                    assert!(
                        (out[i * ch] - truth[i * ch]).abs() < 0.12,
                        "pixel {i}: {} vs {}",
                        out[i * ch],
                        truth[i * ch]
                    );
                } else {
                    assert_eq!(
                        out[i * ch..(i + 1) * ch],
                        img[i * ch..(i + 1) * ch],
                        "outside the hole is untouched"
                    );
                }
            }
        }
    }

    /// A long, thin diagonal hole goes tile by tile; every cell is filled, the rest is untouched.
    #[test]
    fn a_long_thin_hole_is_filled_in_tiles() {
        // Just past the two tiles (512 px) up to which `remove_with` fills a hole in one go; the assertion below copies that limit.
        let (w, h, ch) = (760, 600, 1);
        let img: Vec<f32> = (0..w * h)
            .map(|i| 0.3 + 0.4 * (((i % w) / 7 + (i / w) / 5) % 2) as f32)
            .collect();
        let hole = grid(w, h, |x, y| {
            (x as f32 - y as f32 * 1.2 - 20.0).abs() < 3.0 && (30..570).contains(&y)
        });
        let mut holed = img.clone();
        hole.iter()
            .enumerate()
            .filter(|(_, m)| **m)
            .for_each(|(i, _)| holed[i] = 1.0);
        let rows = hole
            .iter()
            .enumerate()
            .filter(|(_, m)| **m)
            .map(|(i, _)| i / w);
        assert!(
            rows.clone().max().unwrap() - rows.min().unwrap() > 2 * MIN_TILE,
            "the hole is filled in one go"
        );
        let out = run(w, h, ch, &holed, &hole, 3).unwrap();
        for (i, m) in hole.iter().enumerate() {
            if *m {
                assert!(
                    (0.29..=0.71).contains(&out[i]),
                    "cell {i} not filled from the stripes: {}",
                    out[i]
                );
            } else {
                assert_eq!(out[i], holed[i]);
            }
        }
    }

    #[test]
    fn hostile_sizes_return_the_input() {
        let img = vec![0.5f32; 12];
        assert_eq!(run(2, 2, 3, &img, &[true], 1).unwrap(), img);
        assert_eq!(run(2, 2, 0, &img, &[true; 4], 1).unwrap(), img);
        assert_eq!(run(3, 2, 2, &img, &[false; 6], 1).unwrap(), img);
    }
}
