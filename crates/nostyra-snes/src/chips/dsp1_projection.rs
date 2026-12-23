//! DSP-1 perspective: a camera above a ground plane, for Mode 7.

use crate::chips::dsp1_math::{mul, normalize, normalize_long, saturate, shift_down, Tables};
use crate::state_codec::state_fields;

/// Steepest camera tilt for each magnitude of the camera's height: beyond it the horizon
/// distance would overflow.
const MAX_TILT: [i16; 16] = [
    0x38B4, 0x38B7, 0x38BA, 0x38BE, 0x38C0, 0x38C4, 0x38C7, 0x38CA, 0x38CE, 0x38D0, 0x38D4, 0x38D7,
    0x38DA, 0x38DD, 0x38E0, 0x38E4,
];

/// The camera, as set by the "parameter" command.
#[derive(Default)]
pub struct Projection {
    /// Next line of the raster command.
    pub line: i16,
    sin_heading: i16,
    cos_heading: i16,
    /// Of the tilt as given, and as limited.
    sin_zenith: i16,
    cos_zenith: i16,
    sin_tilt: i16,
    cos_tilt: i16,
    /// Direction the screen faces.
    normal: [i16; 3],
    /// The eye.
    eye: [i16; 3],
    /// Ground point at the screen's centre.
    center: [i16; 2],
    /// Distance from eye to screen: plain, and normalized.
    distance: i16,
    distance_mantissa: i16,
    distance_exponent: i16,
    height_mantissa: i16,
    height_exponent: i16,
    /// 1/cos(tilt) before and after the correction for steep tilts.
    secant: i16,
    secant_exponent: i16,
    raster_secant: i16,
    raster_secant_exponent: i16,
    vertical_offset: i16,
}

state_fields!(Projection: line, sin_heading, cos_heading, sin_zenith, cos_zenith, sin_tilt, cos_tilt,
    normal, eye, center, distance, distance_mantissa, distance_exponent, height_mantissa,
    height_exponent, secant, secant_exponent, raster_secant, raster_secant_exponent,
    vertical_offset);

impl Projection {
    /// Inputs: focus point X, Y, Z, distances focus-eye and eye-screen, heading, tilt.
    /// Returns the ground offset of the top line, the line of the horizon and the centre.
    pub fn set_up(&mut self, tables: &Tables, p: [i16; 8]) -> [i16; 4] {
        let [fx, fy, fz, to_eye, to_screen, heading, tilt, _] = p;
        (self.sin_heading, self.cos_heading) = (tables.sin(heading), tables.cos(heading));
        (self.sin_zenith, self.cos_zenith) = (tables.sin(tilt), tables.cos(tilt));
        self.normal = [
            mul(self.sin_zenith, self.sin_heading.wrapping_neg()),
            mul(self.sin_zenith, self.cos_heading),
            mul(self.cos_zenith, 0x7FFF),
        ];
        let screen = [
            fx.wrapping_add(mul(to_eye, self.normal[0])),
            fy.wrapping_add(mul(to_eye, self.normal[1])),
            fz.wrapping_add(mul(to_eye, self.normal[2])),
        ];
        self.eye = std::array::from_fn(|i| screen[i].wrapping_sub(mul(to_screen, self.normal[i])));
        self.distance = to_screen;
        (self.distance_mantissa, self.distance_exponent) = normalize(to_screen, 0);
        (self.height_mantissa, self.height_exponent) = normalize(screen[2], 0);

        let limit = MAX_TILT[usize::from(self.height_exponent.unsigned_abs() & 15)];
        let (limit, limited) = if tilt < 0 {
            (-limit, tilt.max(-limit + 1))
        } else {
            (limit, tilt.min(limit))
        };
        self.sin_tilt = tables.sin(limited);
        self.cos_tilt = tables.cos(limited);
        (self.secant, self.secant_exponent) = tables.inverse(self.cos_tilt, 0);
        let (c, e) = normalize(mul(self.height_mantissa, self.secant), self.height_exponent);
        let reach = mul(saturate(c, e + self.secant_exponent), self.sin_tilt);
        self.center = [
            screen[0].wrapping_add(mul(reach, self.sin_heading)),
            screen[1].wrapping_sub(mul(reach, self.cos_heading)),
        ];

        let mut top = 0i16;
        if tilt != limited || tilt == limit {
            top = self.correct_steep_tilt(tilt.max(-32767), limit);
        }
        self.vertical_offset = mul(to_screen, self.cos_tilt);
        let (cosecant, e) = tables.inverse(self.sin_tilt, 0);
        let (c, e) = normalize(self.vertical_offset, e);
        let (mut c, mut e) = normalize(mul(c, cosecant), e);
        if c == -32768 {
            c >>= 1;
            e += 1;
        }
        let horizon = saturate(c.wrapping_neg(), e);
        (self.raster_secant, self.raster_secant_exponent) = tables.inverse(self.cos_tilt, 0);
        [top, horizon, self.center[0], self.center[1]]
    }

    /// Beyond the limit the picture is moved instead of tilted: a polynomial in the excess
    /// angle gives the shift and corrects the cosine.
    fn correct_steep_tilt(&mut self, tilt: i16, limit: i16) -> i16 {
        let mut excess = tilt.wrapping_sub(limit);
        if excess >= 0 {
            excess -= 1;
        }
        let x = !(excess << 2);
        // One unit of x is pi/4. tan(x) = x + x^3/3 moves the picture...
        const TAN_1: i16 = 0x6488;
        const TAN_3: i16 = 0x14AC;
        let c = mul(mul(x, TAN_3), x).wrapping_add(TAN_1);
        let top = mul(mul(c, x), self.distance).wrapping_neg();
        // ...and 1/cos(x) = 1 + x^2/2 + 5x^4/24 scales it.
        const SEC_2: i16 = 0x277A;
        const SEC_4: i16 = 0x0A26;
        let square = mul(x, x);
        let c = mul(square, SEC_4).wrapping_add(SEC_2);
        self.cos_tilt = self
            .cos_tilt
            .wrapping_add(mul(mul(square, c), self.cos_tilt));
        top
    }

    pub fn next_line(&mut self) {
        self.line = self.line.wrapping_add(1);
    }

    /// Mode 7 matrix of the current line.
    pub fn raster(&self, tables: &Tables) -> [i16; 4] {
        let slope = mul(self.line, self.sin_tilt).wrapping_add(self.vertical_offset);
        let (c, e) = tables.inverse(slope, 7);
        let e = e + self.height_exponent;
        let depth = mul(c, self.height_mantissa);
        let (c, across) = normalize(depth, e);
        let c = saturate(c, across);
        let (a, cc) = (mul(c, self.cos_heading), mul(c, self.sin_heading));
        let (c, along) = normalize(
            mul(depth, self.raster_secant),
            e + self.raster_secant_exponent,
        );
        let c = saturate(c, along);
        [
            a,
            mul(c, self.sin_heading.wrapping_neg()),
            cc,
            mul(c, self.cos_heading),
        ]
    }

    /// Screen position to ground position.
    pub fn target(&self, tables: &Tables, h: i16, v: i16) -> [i16; 2] {
        let slope = mul(v, self.sin_tilt).wrapping_add(self.vertical_offset);
        let (c, e) = tables.inverse(slope, 8);
        let e = e + self.height_exponent;
        let depth = mul(c, self.height_mantissa);
        let (c, across) = normalize(depth, e);
        let c = mul(saturate(c, across), h.wrapping_shl(8));
        let x = self.center[0].wrapping_add(mul(c, self.cos_heading));
        let y = self.center[1].wrapping_sub(mul(c, self.sin_heading));
        let (c, along) = normalize(mul(depth, self.secant), e + self.secant_exponent);
        let c = mul(saturate(c, along), v.wrapping_shl(8));
        [
            x.wrapping_add(mul(c, self.sin_heading.wrapping_neg())),
            y.wrapping_add(mul(c, self.cos_heading)),
        ]
    }

    /// Point in space to screen position and size.
    pub fn project(&self, tables: &Tables, point: [i16; 3]) -> [i16; 3] {
        let offsets: [(i16, i16); 3] = std::array::from_fn(|i| {
            let delta = i32::from(point[i]) - i32::from(self.eye[i]);
            let (mantissa, shift) = normalize_long(delta);
            (mantissa >> 1, shift - 1)
        });
        let common = offsets.iter().map(|&(_, e)| e).min().unwrap_or(0);
        let [x, y, z] = offsets.map(|(mantissa, e)| shift_down(mantissa, e - common));

        // Distance along the view direction.
        let along = [x, y, z]
            .iter()
            .zip(&self.normal)
            .fold(0i32, |total, (&a, &b)| total - i32::from(mul(a, b)));
        let scale = 16 - common;
        let along = i32::from(along as i16);
        let mut along = if scale >= 0 {
            along.wrapping_shl(scale as u32)
        } else {
            along >> -scale
        };
        if along == -1 {
            along = 0;
        }
        let depth = i32::from(self.distance).wrapping_add(along >> 1);
        let (mantissa, shift) = normalize_long(depth);
        let (inverse, _) = tables.inverse(mantissa, 0);
        let ratio = mul(inverse, self.distance_mantissa);
        let exponent = self.distance_exponent - (15 - shift);

        let h = mul(x, mul(self.cos_heading, 0x7FFF))
            .wrapping_add(mul(y, mul(self.sin_heading, 0x7FFF)));
        let (c, e) = normalize(mul(h, ratio), 0);
        let h = saturate(c, exponent + scale + e);

        let v = mul(x, mul(self.cos_zenith, self.sin_heading.wrapping_neg()))
            .wrapping_add(mul(y, mul(self.cos_zenith, self.cos_heading)))
            .wrapping_add(mul(z, mul(self.sin_zenith.wrapping_neg(), 0x7FFF)));
        let (c, e) = normalize(mul(v, ratio), 0);
        let v = saturate(c, exponent + scale + e);

        let (c, e) = normalize(ratio, 0);
        let size = saturate(c, e + exponent - 6);
        [h, v, size]
    }
}
