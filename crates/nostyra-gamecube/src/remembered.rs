//! The list of pipelines that a game has used, as bytes to keep between two runs.

use std::sync::Arc;

use crate::scene::{Raster, ShaderKey};
use crate::workshop::Place;

/// Changes whenever a number in the list gets another meaning.
const VERSION: u32 = 0x4E47_5303;
const WORDS: usize = 101;

fn words((key, raster): &Place) -> Vec<u32> {
    let mut words = vec![
        u32::from(key.coordinates),
        u32::from(key.channels),
        u32::from(key.vertex_colours),
        key.dual.into(),
        u32::from(key.stages),
        u32::from(key.indirect_stages),
        key.indirect_orders,
        key.alpha_test,
        key.fog,
        key.depth_texture,
        key.wide,
        key.fixed_alpha.into(),
        raster.blend,
        raster.depth,
        raster.cull,
        raster.alpha.into(),
        raster.logic.into(),
    ];
    for list in [
        &key.texgens[..],
        &key.post,
        &key.lighting,
        &key.orders,
        &key.colour_env,
        &key.alpha_env,
        &key.constants,
        &key.indirect,
    ] {
        words.extend(list);
    }
    words
}

fn place(words: &[u32]) -> Option<Place> {
    let mut words = words.iter().copied();
    let mut next = || words.next();
    let small = |word: u32, most: u8| u8::try_from(word).ok().filter(|&n| n <= most);
    let mut key = ShaderKey {
        coordinates: small(next()?, 8)?,
        channels: small(next()?, 2)?,
        vertex_colours: small(next()?, 3)?,
        dual: next()? != 0,
        stages: small(next()?, 16)?,
        indirect_stages: small(next()?, 4)?,
        indirect_orders: next()?,
        alpha_test: next()?,
        fog: next()?,
        depth_texture: next()?,
        wide: next()?,
        fixed_alpha: next()? != 0,
        ..ShaderKey::default()
    };
    let raster = Raster {
        blend: next()?,
        depth: next()?,
        cull: next()?,
        alpha: next()? != 0,
        logic: next()? != 0,
    };
    for list in [
        &mut key.texgens[..],
        &mut key.post,
        &mut key.lighting,
        &mut key.orders,
        &mut key.colour_env,
        &mut key.alpha_env,
        &mut key.constants,
        &mut key.indirect,
    ] {
        for word in list {
            *word = next()?;
        }
    }
    Some((Arc::new(key), raster))
}

pub fn write<'a>(places: impl Iterator<Item = &'a Place>) -> Vec<u8> {
    let mut list: Vec<_> = places.map(words).collect();
    // The same list gives the same file.
    list.sort_unstable();
    std::iter::once(VERSION)
        .chain(list.into_iter().flatten())
        .flat_map(u32::to_le_bytes)
        .collect()
}

/// What of a list is whole and known; anything else gives an empty one.
pub fn read(bytes: &[u8]) -> Vec<Place> {
    let words: Vec<u32> = bytes
        .as_chunks::<4>()
        .0
        .iter()
        .map(|b| u32::from_le_bytes(*b))
        .collect();
    match words.split_first() {
        Some((&VERSION, list)) => {
            let (list, _) = list.as_chunks::<WORDS>();
            list.iter().filter_map(|words| place(words)).collect()
        }
        _ => Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_list_comes_back() {
        let places: Vec<Place> = (0..3u32)
            .map(|n| {
                let key = ShaderKey {
                    coordinates: n as u8,
                    stages: 16,
                    dual: n == 1,
                    indirect: std::array::from_fn(|i| i as u32 * n),
                    ..ShaderKey::default()
                };
                let raster = Raster {
                    blend: 0x40 + n,
                    alpha: n == 2,
                    ..Raster::default()
                };
                (Arc::new(key), raster)
            })
            .collect();
        assert_eq!(words(&places[0]).len(), WORDS);
        let bytes = write(places.iter());
        assert!(read(&bytes) == places);
        // A cut end loses one entry, another version all.
        assert_eq!(read(&bytes[..bytes.len() - 1]).len(), 2);
        assert!(read(&bytes[1..]).is_empty());
    }

    #[test]
    fn impossible_numbers_are_left_out() {
        let key = ShaderKey {
            coordinates: 9,
            ..ShaderKey::default()
        };
        let bytes = write(std::iter::once(&(Arc::new(key), Raster::default())));
        assert!(read(&bytes).is_empty());
    }
}
