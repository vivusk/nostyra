//! The "other modes" of the RDP.

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Cycle {
    One,
    Two,
    Copy,
    Fill,
}

/// Inputs of one step of the blender: (p * a + m * b).
#[derive(Clone, Copy)]
pub struct Blend {
    pub p: u8,
    pub a: u8,
    pub m: u8,
    pub b: u8,
}

#[derive(Clone, Copy)]
pub struct Modes {
    /// The command as it came, for save states.
    pub raw: u64,
    pub cycle: Cycle,
    pub perspective: bool,
    /// Textures come in several sizes, and the pixel says which one it needs.
    pub lod: bool,
    pub detail: bool,
    pub sharpen: bool,
    pub bilinear: bool,
    /// Exactly between four texels, all of them count.
    pub average: bool,
    /// For both textures: goes through the conversion from YUV in place of the filter.
    pub convert: [bool; 2],
    /// The second conversion works on the first texture.
    pub convert_one: bool,
    /// The combiner says how far a pixel is from the colour that is left out.
    pub key: bool,
    pub colour_dither: u8,
    pub alpha_dither: u8,
    pub blend: [Blend; 2],
    pub force_blend: bool,
    pub alpha_from_coverage: bool,
    pub coverage_times_alpha: bool,
    pub depth_mode: u8,
    pub coverage_mode: u8,
    pub colour_on_coverage: bool,
    pub read_image: bool,
    /// The colours that are in the picture are needed, with the setting above or without.
    pub shows_image: bool,
    pub write_depth: bool,
    pub compare_depth: bool,
    pub antialias: bool,
    pub primitive_depth: bool,
    pub alpha_noise: bool,
    pub compare_alpha: bool,
}

impl Modes {
    pub fn new(raw: u64) -> Self {
        let bit = |n: u32| raw >> n & 1 != 0;
        let two = |n: u32| (raw >> n & 3) as u8;
        let blend = |n: u32| Blend {
            p: two(30 - n),
            a: two(26 - n),
            m: two(22 - n),
            b: two(18 - n),
        };
        let cycle = match two(52) {
            0 => Cycle::One,
            1 => Cycle::Two,
            2 => Cycle::Copy,
            _ => Cycle::Fill,
        };
        let steps = [blend(0), blend(2)];
        let last = steps[usize::from(cycle == Cycle::Two)];
        let mixes_image = |step: Blend| step.p == 1 || step.m == 1;
        Self {
            raw,
            cycle,
            perspective: bit(51),
            detail: bit(50),
            sharpen: bit(49),
            lod: bit(48),
            bilinear: bit(45),
            average: bit(44),
            convert: [!bit(43), !bit(42)],
            convert_one: bit(41),
            key: bit(40),
            colour_dither: two(38),
            alpha_dither: two(36),
            blend: steps,
            force_blend: bit(14),
            alpha_from_coverage: bit(13),
            coverage_times_alpha: bit(12),
            depth_mode: two(10),
            coverage_mode: two(8),
            colour_on_coverage: bit(7),
            read_image: bit(6),
            // Without the setting above, coverage counts as full. Only what is always mixed is
            // mixed, and a colour stays away only from pixels that alpha has left without any
            // coverage. With antialiasing those are not drawn at all.
            shows_image: last.p == 1
                || (bit(14) || bit(7) && bit(12) && !bit(3)) && last.m == 1
                || cycle == Cycle::Two && mixes_image(steps[0]),
            write_depth: bit(5),
            compare_depth: bit(4),
            antialias: bit(3),
            primitive_depth: bit(2),
            alpha_noise: bit(1),
            compare_alpha: bit(0),
        }
    }

    /// Pixels are filled or copied, without the steps in between.
    pub fn is_flat(&self) -> bool {
        matches!(self.cycle, Cycle::Fill | Cycle::Copy)
    }
}
