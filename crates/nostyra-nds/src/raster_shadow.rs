//! The order of shadows and their masks.
//!
//! A shadow is made of two polygons: a mask, which marks the pixels it falls on, and the shadow
//! itself, which darkens them. If the console sorts the polygons, a shadow can come before its
//! mask. The marks it finds then are those that the mask has left two lines further up, since
//! the console draws line by line and forgets marks only when the next mask comes. Here polygons
//! are drawn one after the other, so the shadow waits for its mask.

use std::ops::Range;

use crate::gx_polygon::Polygon;
use crate::video::SCREEN;

/// The kind of polygon in bits 4 and 5 of the attributes.
const SHADOW: u32 = 3;

pub fn is_shadow(polygon: &Polygon) -> bool {
    polygon.attributes >> 4 & 3 == SHADOW
}

fn is_mask(polygon: &Polygon) -> bool {
    is_shadow(polygon) && polygon.attributes >> 24 & 63 == 0
}

fn lines(polygon: &Polygon) -> Range<usize> {
    let line = |at: i16| usize::try_from(at).unwrap_or(0).min(SCREEN);
    let top = line(polygon.top);
    top..line(polygon.bottom).max(top + 1).min(SCREEN).max(top)
}

/// Puts shadows that no mask has come for behind the first ones that share a line with them.
pub fn put_behind_masks(order: &mut Vec<(u32, u16)>, polygons: &[Polygon]) {
    let mut has_marks = [false; SCREEN];
    let mut waiting = Vec::new();
    let mut sorted = Vec::with_capacity(order.len());
    let mut was_mask = false;
    for &entry in order.iter() {
        let polygon = &polygons[usize::from(entry.1)];
        // Masks that follow each other belong together.
        if was_mask && !is_mask(polygon) {
            release(&mut waiting, &mut sorted, polygons, &has_marks);
        }
        was_mask = is_mask(polygon);
        if was_mask {
            has_marks[lines(polygon)].fill(true);
        } else if is_shadow(polygon) && !has_marks[lines(polygon)].contains(&true) {
            waiting.push(entry);
            continue;
        }
        sorted.push(entry);
    }
    release(&mut waiting, &mut sorted, polygons, &has_marks);
    // Without a mask they are not seen.
    sorted.append(&mut waiting);
    *order = sorted;
}

fn release(
    waiting: &mut Vec<(u32, u16)>,
    sorted: &mut Vec<(u32, u16)>,
    polygons: &[Polygon],
    has_marks: &[bool; SCREEN],
) {
    waiting.retain(|&entry| {
        let waits = !has_marks[lines(&polygons[usize::from(entry.1)])].contains(&true);
        if !waits {
            sorted.push(entry);
        }
        waits
    });
}
