//! Noise coordinates (fixed point, no f64) and value noise.
//!
//! Owner: E3. Plan 2.2 ("noise splits a position into an i64 cell and an f32 fraction"), critic
//! finding 53 (no f64 in noise, for the WGSL port of GP3).
//!
//! # The coordinate steps (the WGSL port follows these one by one)
//!
//! Every noise path works on integers until the last step, which turns a 24-bit fraction into an
//! f32. No f64 value and no f64 operation appears in `noise/`; the test
//! `noise::value::tests::no_f64_in_noise_sources` checks the sources.
//!
//! 1. **Pixel size.** [`Grid::from_region`] reads the region's pixel size as its IEEE bits
//!    (`px.to_bits()`, a bit copy) and turns them into a Q32.32 integer `px_q` (metres times
//!    2^32) by [`q32_from_double_bits`]: integer shifts of the 53-bit mantissa, round half to even.
//!    The pixel index of the region's corner comes from `Region::world_px()` (integers). This is
//!    host work, done once per request.
//! 2. **Pixel centre.** The world position of pixel `(i, j)` of the world grid is
//!    `x_q = ((2 i + 1) * px_q) >> 1` (i128 product, arithmetic shift, then an i64), the same for
//!    `y`. Result: [`WPos`], metres in Q32.32 (range about +-2.1e9 m, step 2.3e-10 m).
//!    WGSL: `i` is two u32 words (`cell.wgsl`), `px_q` two words; the product is formed from
//!    32 x 32 -> 64 bit limb products (`cell_mul_wide`) and keeps the middle 64 bits.
//! 3. **Frequency.** A feature period `P` metres (f32 parameter) becomes `P_q = q32_from_f32(P)`
//!    (exact, from the f32 bits) and the frequency in Q32.32 cycles per metre is
//!    `f_q = floor(2^64 / P_q)` ([`Freq::from_period_m`]). Host work.
//! 4. **Octave frequency.** Lacunarity is Q16.16 (`Lac`, from the f32 bits, round half to even);
//!    octave `k + 1` has `f_q(k+1) = min(2^64 - 1, (f_q(k) * lac_q) >> 16)` (u128 product).
//!    Host work; the kernel receives one `f_q` per octave as two u32 words.
//! 5. **Lattice position.** `L = x_q * f_q` as an i128 (Q64.64 lattice units); the cell is
//!    `L >> 64` (arithmetic, so it is the floor) and the fraction word is `(L >> 32) & 0xffff_ffff`
//!    ([`lattice2`]). WGSL: a signed 64 x 64 product kept to its words 1..3.
//! 6. **Octave offset.** Each octave adds an offset [`LOff`] (an integer cell and a u32 fraction,
//!    both from the hash): add the fraction words with carry, then the cells (wrapping).
//! 7. **f32 fraction.** `t = (frac >> 8) as f32 * 2^-24`: exact (24 bits), in `[0, 1)`.
//! 8. **Warp.** A displacement `d` in metres (f32) is turned into Q32.32 by
//!    [`q32_from_f32_signed`]: `floor(d)` as an integer and `(d - floor(d))` (exact in f32) times
//!    2^24 as an integer, shifted left by 8. It is added to the [`WPos`] before step 5.
//!
//! The derivative of a noise per metre is its derivative per lattice unit times
//! [`Freq::to_f32`]: `(f_q >> 32) as f32 + (f_q & 0xffff_ffff) as f32 * 2^-32`.
//!
//! The hash of a lattice point is `ops::hash::hash(seed, salt, cx, cy, round)`; 3D noise folds the
//! z cell into `round` ([`NoiseKey::hash3`]).

use crate::error::NodeError;
use crate::ops::hash;
use crate::region::Region;

/// Fractional bits of the fixed-point positions.
pub const FRAC_BITS: u32 = 32;
/// One metre (or one lattice unit) in Q32.32.
pub const ONE_Q: i64 = 1 << 32;
/// 2^-24, the step of an f32 fraction.
pub const INV_2_24: f32 = 1.0 / 16_777_216.0;
/// 2^-32.
pub const INV_2_32: f32 = 1.0 / 4_294_967_296.0;

/// A world position in metres, Q32.32 fixed point (value times 2^32).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct WPos {
    pub x: i64,
    pub y: i64,
}

impl WPos {
    /// A position from Q32.32 words.
    pub const fn new(x: i64, y: i64) -> Self {
        Self { x, y }
    }

    /// A position at whole metres.
    pub const fn from_metres(x: i32, y: i32) -> Self {
        Self {
            x: (x as i64) << FRAC_BITS,
            y: (y as i64) << FRAC_BITS,
        }
    }

    /// The position moved by `(dx, dy)` Q32.32 (wrapping).
    pub const fn offset(self, dx: i64, dy: i64) -> Self {
        Self {
            x: self.x.wrapping_add(dx),
            y: self.y.wrapping_add(dy),
        }
    }

    /// The position moved by `d` metres (step 8 of the module docs). Displacements beyond
    /// +-2^31 m are clamped; a non-finite displacement counts as 0.
    pub fn displaced(self, d: [f32; 2]) -> Self {
        self.offset(q32_from_f32_signed(d[0]), q32_from_f32_signed(d[1]))
    }
}

/// A 3D world position in metres, Q32.32 (z: height or time, as the node defines it).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct WPos3 {
    pub x: i64,
    pub y: i64,
    pub z: i64,
}

impl WPos3 {
    /// A 3D position from a 2D one and a Q32.32 `z`.
    pub const fn from_2d(p: WPos, z: i64) -> Self {
        Self { x: p.x, y: p.y, z }
    }
}

/// A Q32.32 value from the bits of a positive, finite f64 (step 1): exact integer shifts of the
/// mantissa, round half to even. `None` for zero, negative, non-finite values, values below
/// 2^-33 (they round to 0) and values of 2^31 or more.
pub fn q32_from_double_bits(bits: u64) -> Option<u64> {
    let sign = bits >> 63;
    let exp = ((bits >> 52) & 0x7ff) as i32;
    let man = bits & ((1u64 << 52) - 1);
    if sign != 0 || exp == 0x7ff || (exp == 0 && man == 0) {
        return None;
    }
    let (m, e) = if exp == 0 {
        (man, -1074)
    } else {
        (man | (1u64 << 52), exp - 1075)
    };
    // value = m * 2^e; Q32.32 = m * 2^(e + 32).
    let q = shift_round(m as u128, e + 32)?;
    (q > 0 && q < (1u128 << 63)).then_some(q as u64)
}

/// A Q32.32 value from a positive finite f32 (exact, round half to even). `None` as
/// [`q32_from_double_bits`].
pub fn q32_from_f32(v: f32) -> Option<u64> {
    let bits = v.to_bits();
    let sign = bits >> 31;
    let exp = ((bits >> 23) & 0xff) as i32;
    let man = (bits & 0x7f_ffff) as u128;
    if sign != 0 || exp == 0xff || (exp == 0 && man == 0) {
        return None;
    }
    let (m, e) = if exp == 0 {
        (man, -149)
    } else {
        (man | (1 << 23), exp - 150)
    };
    let q = shift_round(m, e + 32)?;
    (q > 0 && q < (1u128 << 63)).then_some(q as u64)
}

/// `m * 2^s` rounded half to even, or `None` above 2^127.
fn shift_round(m: u128, s: i32) -> Option<u128> {
    if s >= 0 {
        if s >= 100 || m.leading_zeros() < s as u32 + 1 {
            return None;
        }
        Some(m << s)
    } else {
        let r = (-s) as u32;
        if r >= 127 {
            return Some(0);
        }
        let q = m >> r;
        let rem = m & ((1u128 << r) - 1);
        let half = 1u128 << (r - 1);
        Some(if rem > half || (rem == half && q & 1 == 1) {
            q + 1
        } else {
            q
        })
    }
}

/// A signed displacement in metres as Q32.32 (step 8): `floor(d)` as an integer plus the f32
/// fraction `d - floor(d)` (exact) to 24 bits, shifted left by 8. Clamped to +-2^31 m;
/// non-finite gives 0.
pub fn q32_from_f32_signed(d: f32) -> i64 {
    if !d.is_finite() {
        return 0;
    }
    let d = d.clamp(-2_147_483_648.0, 2_147_483_520.0);
    let fl = d.floor();
    let int = fl as i64;
    let frac = d - fl; // exact: d and fl share the exponent range, the result has <= 24 bits
    let frac24 = ((frac * 16_777_216.0) as u32).min(0xff_ffff) as i64;
    (int << FRAC_BITS) + (frac24 << 8)
}

/// The world pixel grid of a region in fixed point (step 1 and 2).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Grid {
    /// World pixel index of the region's pixel (0, 0).
    pub ix0: i64,
    pub iy0: i64,
    pub w: u32,
    pub h: u32,
    /// Pixel size in metres, Q32.32.
    pub px_q: u64,
}

impl Grid {
    /// The fixed-point grid of `r`. Errors if the pixel size is not a positive finite number that
    /// Q32.32 can hold or the region lies beyond +-2^31 m.
    pub fn from_region(r: &Region) -> Result<Self, NodeError> {
        let px_q = q32_from_double_bits(r.px.to_bits()).ok_or_else(|| {
            NodeError::Contract("noise: pixel size out of the Q32.32 range".into())
        })?;
        let [ix0, iy0] = r.world_px();
        Self::new(ix0, iy0, r.w, r.h, px_q)
    }

    /// A grid from integers. Errors if a corner lies beyond +-2^31 m or `px_q` is 0.
    pub fn new(ix0: i64, iy0: i64, w: u32, h: u32, px_q: u64) -> Result<Self, NodeError> {
        if px_q == 0 {
            return Err(NodeError::Contract("noise: pixel size 0".into()));
        }
        let lim = 1i128 << 62;
        for (a, n) in [(ix0, w), (iy0, h)] {
            let lo = a as i128 * px_q as i128;
            let hi = (a as i128 + n as i128) * px_q as i128;
            if lo.abs() >= lim || hi.abs() >= lim {
                return Err(NodeError::Contract(
                    "noise: region beyond the fixed-point world (+-2^30 m)".into(),
                ));
            }
        }
        Ok(Self {
            ix0,
            iy0,
            w,
            h,
            px_q,
        })
    }

    /// Centre of world pixel index `i` on this grid's pixel size (step 2).
    pub fn center_of(&self, i: i64) -> i64 {
        (((2 * i as i128 + 1) * self.px_q as i128) >> 1) as i64
    }

    /// Centre of the region's pixel `(x, y)`.
    pub fn center(&self, x: u32, y: u32) -> WPos {
        WPos {
            x: self.center_of(self.ix0 + x as i64),
            y: self.center_of(self.iy0 + y as i64),
        }
    }

    /// The min corner of the region (inclusive).
    pub fn min_corner(&self) -> WPos {
        WPos {
            x: (self.ix0 as i128 * self.px_q as i128) as i64,
            y: (self.iy0 as i128 * self.px_q as i128) as i64,
        }
    }

    /// The max corner of the region (exclusive).
    pub fn max_corner(&self) -> WPos {
        WPos {
            x: ((self.ix0 as i128 + self.w as i128) * self.px_q as i128) as i64,
            y: ((self.iy0 as i128 + self.h as i128) * self.px_q as i128) as i64,
        }
    }
}

/// A frequency in cycles per metre, Q32.32.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Freq(pub u64);

impl Freq {
    /// The frequency of a period of `period` metres (step 3): `floor(2^64 / P_q)`.
    /// Errors for periods that are not positive and finite or below 2^-16 m.
    pub fn from_period_m(period: f32) -> Result<Self, NodeError> {
        let p = q32_from_f32(period)
            .filter(|&p| p >= 1 << 16)
            .ok_or_else(|| NodeError::bad_param("period", "must be a finite number >= 2^-16 m"))?;
        Ok(Self(
            ((1u128 << 64) / p as u128).min(u64::MAX as u128) as u64
        ))
    }

    /// The frequency times a Q16.16 lacunarity (step 4), saturating.
    pub fn scaled(self, lac: Lac) -> Self {
        Self(((self.0 as u128 * lac.0 as u128) >> 16).min(u64::MAX as u128) as u64)
    }

    /// The frequency as an f32 (for derivatives per metre).
    pub fn to_f32(self) -> f32 {
        (self.0 >> 32) as f32 + (self.0 & 0xffff_ffff) as f32 * INV_2_32
    }
}

/// A lacunarity (octave frequency factor), Q16.16.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Lac(pub u32);

impl Lac {
    /// Two, the usual lacunarity.
    pub const TWO: Lac = Lac(2 << 16);

    /// A lacunarity from an f32 in `[1, 16]`, rounded half to even to 16 fractional bits.
    pub fn from_f32(l: f32) -> Result<Self, NodeError> {
        if !(1.0..=16.0).contains(&l) {
            return Err(NodeError::bad_param("lacunarity", "must lie in 1..16"));
        }
        let q =
            q32_from_f32(l).ok_or_else(|| NodeError::bad_param("lacunarity", "not a number"))?;
        // Q32.32 -> Q16.16, half to even.
        let s = shift_round(q as u128, -16).unwrap_or(0);
        Ok(Self(s as u32))
    }

    /// The lacunarity as an f32.
    pub fn to_f32(self) -> f32 {
        self.0 as f32 / 65_536.0
    }
}

/// A lattice offset: an integer cell and a u32 fraction per axis.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct LOff<const N: usize> {
    pub cell: [i64; N],
    pub frac: [u32; N],
}

impl<const N: usize> Default for LOff<N> {
    fn default() -> Self {
        Self {
            cell: [0; N],
            frac: [0; N],
        }
    }
}

impl<const N: usize> LOff<N> {
    /// The offset of octave `octave` for `key` (step 6): cells in `+-2^15` and a fraction, all
    /// from the hash, so octaves do not share lattice points.
    pub fn for_octave(key: NoiseKey, octave: u32) -> Self {
        let mut cell = [0i64; N];
        let mut frac = [0u32; N];
        for a in 0..N {
            let h = hash::hash(
                key.seed,
                key.salt ^ 0x0C7A_0FF5,
                octave as i64,
                a as i64,
                key.round,
            );
            cell[a] = ((h >> 16) as i64) - 0x8000;
            frac[a] = hash::fmix(h ^ 0x5bd1_e995);
        }
        Self { cell, frac }
    }
}

/// A position on a noise lattice: an i64 cell and a u32 fraction (Q0.32) per axis.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct LPos<const N: usize> {
    pub cell: [i64; N],
    pub frac: [u32; N],
}

impl<const N: usize> Default for LPos<N> {
    fn default() -> Self {
        Self {
            cell: [0; N],
            frac: [0; N],
        }
    }
}

/// A 2D lattice position.
pub type LPos2 = LPos<2>;
/// A 3D lattice position.
pub type LPos3 = LPos<3>;

impl<const N: usize> LPos<N> {
    /// A lattice position from cells and f32 fractions in `[0, 1)` (for tests and tools; the
    /// fraction is rounded down to 24 bits).
    pub fn from_parts(cell: [i64; N], t: [f32; N]) -> Self {
        let frac = t.map(|ta| ((ta.clamp(0.0, 1.0) * 16_777_216.0) as u32).min(0xff_ffff) << 8);
        Self { cell, frac }
    }

    /// The f32 fractions (step 7), exact, in `[0, 1)`.
    pub fn t(&self) -> [f32; N] {
        self.frac.map(|f| (f >> 8) as f32 * INV_2_24)
    }

    /// The position plus an offset (step 6): fraction words with carry, cells wrapping.
    pub fn offset(self, o: &LOff<N>) -> Self {
        let mut r = self;
        for a in 0..N {
            let (f, carry) = self.frac[a].overflowing_add(o.frac[a]);
            r.frac[a] = f;
            r.cell[a] = self.cell[a]
                .wrapping_add(o.cell[a])
                .wrapping_add(carry as i64);
        }
        r
    }
}

/// One axis of step 5: `(cell, fraction word)` of `x_q * f_q`.
pub fn lattice_axis(x_q: i64, f: Freq) -> (i64, u32) {
    let l = x_q as i128 * f.0 as i128;
    ((l >> 64) as i64, ((l >> 32) & 0xffff_ffff) as u32)
}

/// The 2D lattice position of `w` at frequency `f` (step 5).
pub fn lattice2(w: WPos, f: Freq) -> LPos2 {
    let (cx, fx) = lattice_axis(w.x, f);
    let (cy, fy) = lattice_axis(w.y, f);
    LPos {
        cell: [cx, cy],
        frac: [fx, fy],
    }
}

/// The 3D lattice position of `w` at frequency `f` (step 5).
pub fn lattice3(w: WPos3, f: Freq) -> LPos3 {
    let (cx, fx) = lattice_axis(w.x, f);
    let (cy, fy) = lattice_axis(w.y, f);
    let (cz, fz) = lattice_axis(w.z, f);
    LPos {
        cell: [cx, cy, cz],
        frac: [fx, fy, fz],
    }
}

/// The key of a noise: world seed (combined with the node seed), salt (one per use in a node)
/// and round (the octave in fBm).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct NoiseKey {
    pub seed: u64,
    pub salt: u32,
    pub round: u32,
}

impl NoiseKey {
    /// A key.
    pub const fn new(seed: u64, salt: u32) -> Self {
        Self {
            seed,
            salt,
            round: 0,
        }
    }

    /// The key of octave `k`.
    pub const fn octave(self, k: u32) -> Self {
        Self {
            round: self.round.wrapping_add(k.wrapping_mul(0x9E37_79B9)),
            ..self
        }
    }

    /// The key with another salt (for a second, independent noise).
    pub const fn with_salt(self, salt: u32) -> Self {
        Self { salt, ..self }
    }

    /// Hash of 2D lattice point `(cx, cy)`.
    #[inline]
    pub fn hash2(&self, cx: i64, cy: i64) -> u32 {
        hash::hash(self.seed, self.salt, cx, cy, self.round)
    }

    /// Hash of 3D lattice point: the z cell is folded into the round word,
    /// `round' = fmix(mix(mix(round, z_lo), z_hi))`.
    #[inline]
    pub fn hash3(&self, cx: i64, cy: i64, cz: i64) -> u32 {
        let [lo, hi] = hash::cell_words(cz);
        let r = hash::fmix(hash::mix(hash::mix(self.round, lo), hi));
        hash::hash(self.seed, self.salt, cx, cy, r)
    }
}

/// The word transform of a MurmurHash3 round (`k * c1`, rotate 15, `* c2`): the part of
/// [`hash::mix`] that depends on the word alone, so it can be done once per word.
#[inline]
const fn kword(k: u32) -> u32 {
    k.wrapping_mul(0xcc9e_2d51)
        .rotate_left(15)
        .wrapping_mul(0x1b87_3593)
}

/// [`hash::mix`] of state `h` with a word already transformed by [`kword`]:
/// `mix(h, k) == mix_k(h, kword(k))`.
#[inline]
const fn mix_k(h: u32, kk: u32) -> u32 {
    (h ^ kk)
        .rotate_left(13)
        .wrapping_mul(5)
        .wrapping_add(0xe654_6b64)
}

/// The words of a lattice row `cy`, transformed once ([`KeyHash::row`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct RowWords([u32; 2]);

/// [`NoiseKey::hash2`] split into its parts, for speed only; the integers are the same, bit for
/// bit (test `key_hash_equals_hash2`).
///
/// The hash mixes the words `seed_lo, seed_hi, salt, x_lo, x_hi, y_lo, y_hi, round` in this order
/// (`ops::hash`). The state after the first three words is the same for every lattice point of
/// a key, the state after the x words is the same for a lattice column, and the transformed
/// y words and round word are the same for a lattice row. This struct keeps the first and the
/// last of them; [`KeyHash::col`] and [`KeyHash::row`] give the other two. The WGSL port does
/// not need this: it is the same function, computed in fewer steps.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct KeyHash {
    /// State after `seed_lo, seed_hi, salt`.
    pre: u32,
    /// The transformed round word.
    kr: u32,
}

impl KeyHash {
    /// The precomputed state of `key`.
    #[inline]
    pub const fn new(key: NoiseKey) -> Self {
        let [s0, s1] = hash::u64_words(key.seed);
        let pre = hash::mix(hash::mix(hash::mix(hash::HASH_INIT, s0), s1), key.salt);
        Self {
            pre,
            kr: kword(key.round),
        }
    }

    /// The state after the words of lattice column `cx`.
    #[inline]
    pub const fn col(&self, cx: i64) -> u32 {
        let [x0, x1] = hash::cell_words(cx);
        mix_k(mix_k(self.pre, kword(x0)), kword(x1))
    }

    /// The transformed words of lattice row `cy`.
    #[inline]
    pub const fn row(cy: i64) -> RowWords {
        let [y0, y1] = hash::cell_words(cy);
        RowWords([kword(y0), kword(y1)])
    }

    /// The hash of the lattice point of column state `col` and row words `row`.
    #[inline]
    pub const fn at(&self, col: u32, row: RowWords) -> u32 {
        hash::fmix(mix_k(mix_k(mix_k(col, row.0[0]), row.0[1]), self.kr) ^ 32)
    }

    /// The hash of lattice point `(cx, cy)`, equal to [`NoiseKey::hash2`].
    #[inline]
    pub const fn hash2(&self, cx: i64, cy: i64) -> u32 {
        self.at(self.col(cx), Self::row(cy))
    }

    /// The hashes of the four corners `(cx, cy), (cx + 1, cy), (cx, cy + 1), (cx + 1, cy + 1)`.
    #[inline]
    pub fn quad(&self, cx: i64, cy: i64) -> [u32; 4] {
        let c0 = self.col(cx);
        let c1 = self.col(cx.wrapping_add(1));
        let r0 = Self::row(cy);
        let r1 = Self::row(cy.wrapping_add(1));
        [
            self.at(c0, r0),
            self.at(c1, r0),
            self.at(c0, r1),
            self.at(c1, r1),
        ]
    }
}

/// A one-entry cache of the four corners of the last lattice cell, for evaluating many nearby
/// positions (rows of pixels): neighbouring positions mostly fall into the same cell, and a step
/// of one cell to the east reuses two of the four corners. A corner is kept as `T`, made from its
/// hash by the `conv` function of [`QuadCache::get`] (the hash itself, a corner value, a
/// gradient direction), which must be the same function at every call. Only the speed changes;
/// the corners are those of [`KeyHash::quad`].
#[derive(Clone, Copy, Debug, Default)]
pub struct QuadCache<T = u32> {
    valid: bool,
    cx: i64,
    cy: i64,
    /// Row words of `cy` and `cy + 1`.
    rows: [RowWords; 2],
    v: [T; 4],
}

impl<T: Copy> QuadCache<T> {
    /// The corners of cell `(cx, cy)`, in the order of [`KeyHash::quad`], each as `conv(hash)`.
    #[inline(always)]
    pub fn get(&mut self, kh: &KeyHash, cx: i64, cy: i64, conv: impl Fn(u32) -> T) -> [T; 4] {
        if self.valid && cx == self.cx && cy == self.cy {
            return self.v;
        }
        self.refill(kh, cx, cy, conv)
    }

    /// The miss path of [`QuadCache::get`], out of line so that the hit path stays small.
    #[inline(never)]
    fn refill(&mut self, kh: &KeyHash, cx: i64, cy: i64, conv: impl Fn(u32) -> T) -> [T; 4] {
        if !(self.valid && cy == self.cy) {
            self.rows = [KeyHash::row(cy), KeyHash::row(cy.wrapping_add(1))];
        }
        let c1 = kh.col(cx.wrapping_add(1));
        let [r0, r1] = self.rows;
        if self.valid && cy == self.cy && cx == self.cx.wrapping_add(1) {
            self.v = [
                self.v[1],
                conv(kh.at(c1, r0)),
                self.v[3],
                conv(kh.at(c1, r1)),
            ];
        } else {
            let c0 = kh.col(cx);
            self.v = [
                conv(kh.at(c0, r0)),
                conv(kh.at(c1, r0)),
                conv(kh.at(c0, r1)),
                conv(kh.at(c1, r1)),
            ];
        }
        self.valid = true;
        self.cx = cx;
        self.cy = cy;
        self.v
    }
}

/// A 2D noise sample: value and derivative (per lattice unit unless stated).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Sample2 {
    pub v: f32,
    pub d: [f32; 2],
}

/// A 3D noise sample: value and derivative.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Sample3 {
    pub v: f32,
    pub d: [f32; 3],
}

/// Quintic fade `6t^5 - 15t^4 + 10t^3` and its derivative `30 t^2 (t - 1)^2`.
#[inline]
pub fn quintic(t: f32) -> (f32, f32) {
    let u = t * t * t * (t * (t * 6.0 - 15.0) + 10.0);
    let tm = t - 1.0;
    (u, 30.0 * t * t * tm * tm)
}

/// Value noise in 2D: hashed corner values in `[-1, 1)`, quintic interpolation.
/// Value in `[-1, 1]`; derivative per lattice unit.
pub fn value2(key: NoiseKey, p: &LPos2) -> Sample2 {
    value2_h(&KeyHash::new(key), p)
}

/// [`value2`] with a precomputed key state.
#[inline]
pub fn value2_h(kh: &KeyHash, p: &LPos2) -> Sample2 {
    value2_corners(kh.quad(p.cell[0], p.cell[1]), p.t())
}

/// [`value2`] from the four corner hashes (order of [`KeyHash::quad`]) and the fractions `t`.
#[inline]
pub fn value2_corners(h: [u32; 4], t: [f32; 2]) -> Sample2 {
    value2_values(h.map(hash::to_signed), t)
}

/// [`value2`] from the four corner values `to_signed(hash)` (order of [`KeyHash::quad`]) and the
/// fractions `t`.
#[inline]
pub fn value2_values(c: [f32; 4], t: [f32; 2]) -> Sample2 {
    let [tx, ty] = t;
    let [a, b, c, d] = c;
    let (ux, dux) = quintic(tx);
    let (uy, duy) = quintic(ty);
    let k1 = b - a;
    let k2 = c - a;
    let k3 = a - b - c + d;
    Sample2 {
        v: a + k1 * ux + k2 * uy + k3 * ux * uy,
        d: [dux * (k1 + k3 * uy), duy * (k2 + k3 * ux)],
    }
}

/// Value noise in 3D (trilinear with quintic fade). Value in `[-1, 1]`; derivative per lattice unit.
pub fn value3(key: NoiseKey, p: &LPos3) -> Sample3 {
    let [cx, cy, cz] = p.cell;
    let [tx, ty, tz] = p.t();
    let h = |i: i64, j: i64, k: i64| {
        hash::to_signed(key.hash3(cx.wrapping_add(i), cy.wrapping_add(j), cz.wrapping_add(k)))
    };
    let (a, b, c, d) = (h(0, 0, 0), h(1, 0, 0), h(0, 1, 0), h(1, 1, 0));
    let (e, f, g, hh) = (h(0, 0, 1), h(1, 0, 1), h(0, 1, 1), h(1, 1, 1));
    let (u, du) = quintic(tx);
    let (v, dv) = quintic(ty);
    let (w, dw) = quintic(tz);
    let k1 = b - a;
    let k2 = c - a;
    let k3 = e - a;
    let k4 = a - b - c + d;
    let k5 = a - c - e + g;
    let k6 = a - b - e + f;
    let k7 = -a + b + c - d + e - f - g + hh;
    Sample3 {
        v: a + k1 * u + k2 * v + k3 * w + k4 * u * v + k5 * v * w + k6 * w * u + k7 * u * v * w,
        d: [
            du * (k1 + k4 * v + k6 * w + k7 * v * w),
            dv * (k2 + k5 * w + k4 * u + k7 * w * u),
            dw * (k3 + k6 * u + k5 * v + k7 * u * v),
        ],
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use glam::DVec2;

    /// Central-difference check of a 2D lattice noise at many points.
    pub(crate) fn check_derivs2(f: impl Fn(&LPos2) -> Sample2, tol: f32) {
        let h = 1.0 / 1024.0;
        for i in 0..400u32 {
            let r = hash::hash(7, 1, i as i64, 0, 0);
            let r2 = hash::hash(7, 2, i as i64, 0, 0);
            let cell = [(r >> 20) as i64 - 2048, (r2 >> 20) as i64 - 2048];
            let t = [
                0.01 + 0.98 * hash::to_unit(hash::fmix(r)),
                0.01 + 0.98 * hash::to_unit(hash::fmix(r2)),
            ];
            let s = f(&LPos::from_parts(cell, t));
            for a in 0..2 {
                let mut tp = t;
                let mut tm = t;
                tp[a] += h;
                tm[a] -= h;
                let vp = f(&LPos::from_parts(cell, tp)).v;
                let vm = f(&LPos::from_parts(cell, tm)).v;
                let tp_q = LPos::from_parts(cell, tp).t()[a];
                let tm_q = LPos::from_parts(cell, tm).t()[a];
                let fd = (vp - vm) / (tp_q - tm_q);
                assert!(
                    (fd - s.d[a]).abs() <= tol * (1.0 + s.d[a].abs()),
                    "axis {a} at {cell:?} {t:?}: analytic {} fd {fd}",
                    s.d[a]
                );
            }
        }
    }

    pub(crate) fn check_derivs3(f: impl Fn(&LPos3) -> Sample3, tol: f32) {
        let h = 1.0 / 1024.0;
        for i in 0..300u32 {
            let r = [
                hash::hash(9, 1, i as i64, 0, 0),
                hash::hash(9, 2, i as i64, 0, 0),
                hash::hash(9, 3, i as i64, 0, 0),
            ];
            let cell = r.map(|x| (x >> 20) as i64 - 2048);
            let t = r.map(|x| 0.01 + 0.98 * hash::to_unit(hash::fmix(x)));
            let s = f(&LPos::from_parts(cell, t));
            for a in 0..3 {
                let mut tp = t;
                let mut tm = t;
                tp[a] += h;
                tm[a] -= h;
                let pp = LPos::from_parts(cell, tp);
                let pm = LPos::from_parts(cell, tm);
                let fd = (f(&pp).v - f(&pm).v) / (pp.t()[a] - pm.t()[a]);
                assert!(
                    (fd - s.d[a]).abs() <= tol * (1.0 + s.d[a].abs()),
                    "axis {a}: analytic {} fd {fd}",
                    s.d[a]
                );
            }
        }
    }

    /// Continuity across lattice cell borders: the value just below 1.0 in cell c equals the
    /// value at 0.0 in cell c + 1 (within the derivative times 2^-24).
    pub(crate) fn check_continuity2(f: impl Fn(&LPos2) -> Sample2) {
        for i in 0..200i64 {
            let c = [i * 37 - 3000, 11 - i * 5];
            let y = hash::to_unit(hash::hash(1, 1, i, 0, 0));
            let a = f(&LPos::from_parts(c, [1.0 - INV_2_24, y])).v;
            let b = f(&LPos::from_parts([c[0] + 1, c[1]], [0.0, y])).v;
            assert!((a - b).abs() < 1e-4, "x seam {a} {b}");
            let a = f(&LPos::from_parts(c, [y, 1.0 - INV_2_24])).v;
            let b = f(&LPos::from_parts([c[0], c[1] + 1], [y, 0.0])).v;
            assert!((a - b).abs() < 1e-4, "y seam {a} {b}");
        }
    }

    #[test]
    fn no_f64_in_noise_sources() {
        // The DoD check: no f64 type, no f64 world coordinate and no float-64 arithmetic in any
        // noise source. The only read of a 64-bit float is `r.px.to_bits()` (a bit copy).
        let sources = [
            ("value.rs", include_str!("value.rs")),
            ("gradient.rs", include_str!("gradient.rs")),
            ("simplex.rs", include_str!("simplex.rs")),
            ("cellular.rs", include_str!("cellular.rs")),
            ("fbm.rs", include_str!("fbm.rs")),
            ("warp.rs", include_str!("warp.rs")),
            // the kinds of HR12 (M2.5)
            ("damped.rs", include_str!("damped.rs")),
            ("exponential.rs", include_str!("exponential.rs")),
        ];
        let banned = [
            concat!("f", "64"),
            concat!("DV", "ec"),
            concat!(".or", "igin"),
            concat!("pixel_", "center"),
            concat!("fmath::", "sin"),
            concat!("fmath::", "cos"),
        ];
        for (name, src) in sources {
            // Test code may build regions from f64 values; the check covers non-test code
            // without its comments.
            let body: String = src
                .split("#[cfg(test)]")
                .next()
                .unwrap_or(src)
                .lines()
                .map(|l| l.split("//").next().unwrap_or(""))
                .collect::<Vec<_>>()
                .join("\n");
            for b in banned {
                assert!(!body.contains(b), "{name} contains `{b}`");
            }
            for (i, line) in body.lines().enumerate() {
                if line.contains(concat!(".p", "x")) && !line.contains("px_q") {
                    assert!(
                        line.contains(concat!("r.px.to_", "bits()")),
                        "{name}:{} reads a 64-bit float: {line}",
                        i + 1
                    );
                }
            }
        }
    }

    #[test]
    fn q32_from_double_bits_exact_and_rounded() {
        assert_eq!(q32_from_double_bits(1.0f64.to_bits()), Some(1 << 32));
        assert_eq!(q32_from_double_bits(0.0625f64.to_bits()), Some(1 << 28));
        assert_eq!(
            q32_from_double_bits(16.384f64.to_bits()),
            Some(70_368_744_178)
        ); // round(16.384 * 2^32)
        assert_eq!(q32_from_double_bits(0.0f64.to_bits()), None);
        assert_eq!(q32_from_double_bits((-1.0f64).to_bits()), None);
        assert_eq!(q32_from_double_bits(f64::NAN.to_bits()), None);
        assert_eq!(q32_from_double_bits(1e-12f64.to_bits()), None);
        assert_eq!(q32_from_double_bits(3e9f64.to_bits()), None);
        // Half-to-even: 2^-33 * 3 = 1.5 ulp -> 2 ulp; 2^-33 * 1 = 0.5 ulp -> 0 -> None
        assert_eq!(
            q32_from_double_bits((3.0f64 / 8_589_934_592.0).to_bits()),
            Some(2)
        );
        assert_eq!(
            q32_from_double_bits((5.0f64 / 8_589_934_592.0).to_bits()),
            Some(2)
        );
    }

    #[test]
    fn q32_from_f32_matches_f64_path() {
        for v in [0.5f32, 1.0, 3.75, 1000.0, 0.1, 16.384, 1e-5] {
            assert_eq!(
                q32_from_f32(v),
                q32_from_double_bits((v as f64).to_bits()),
                "{v}"
            );
        }
        assert_eq!(q32_from_f32(-1.0), None);
        assert_eq!(q32_from_f32(f32::INFINITY), None);
    }

    #[test]
    fn signed_displacement() {
        assert_eq!(q32_from_f32_signed(1.5), 3 << 31);
        assert_eq!(q32_from_f32_signed(-1.5), -(3 << 31));
        assert_eq!(q32_from_f32_signed(-0.25), -(1 << 30));
        assert_eq!(q32_from_f32_signed(f32::NAN), 0);
        assert_eq!(q32_from_f32_signed(1e12), 2_147_483_520i64 << 32);
        let p = WPos::from_metres(10, -3).displaced([0.5, -0.5]);
        assert_eq!(p, WPos::new((21i64) << 31, (-7i64) << 31));
    }

    #[test]
    fn grid_centres_are_exact() {
        // 256K grid over 16,384 m: px = 1/16 m.
        let r = Region::on_grid(0.0625, 262_143, 262_143, 1, 1);
        let g = Grid::from_region(&r).expect("grid");
        assert_eq!(g.px_q, 1 << 28);
        let c = g.center(0, 0);
        // (262143 + 0.5) / 16 m
        assert_eq!(c.x, (2 * 262_143 + 1) << 27);
        assert_eq!(c, WPos::new(c.x, c.x));
        // A tile of a bigger region has the same centres.
        let whole = Grid::from_region(&Region::on_grid(0.5, -10, 4, 40, 40)).expect("grid");
        let tile = Grid::from_region(&Region::on_grid(0.5, 3, 17, 8, 8)).expect("grid");
        assert_eq!(whole.center(13, 13), tile.center(0, 0));
        assert_eq!(whole.min_corner().x, -10 * (1i64 << 31));
        assert_eq!(whole.max_corner().y, 44 * (1i64 << 31));
        assert!(Grid::new(0, 0, 1, 1, 0).is_err());
        assert!(Grid::new(i64::MAX / 2, 0, 1, 1, 1 << 32).is_err());
        let bad = Region {
            origin: DVec2::ZERO,
            px: -1.0,
            w: 1,
            h: 1,
        };
        assert!(Grid::from_region(&bad).is_err());
    }

    #[test]
    fn freq_and_lacunarity() {
        let f = Freq::from_period_m(1.0).expect("freq");
        assert_eq!(f.0, 1 << 32);
        let f = Freq::from_period_m(2.0).expect("freq");
        assert_eq!(f.0, 1 << 31);
        assert_eq!(f.to_f32(), 0.5);
        let f = Freq::from_period_m(1024.0).expect("freq");
        assert_eq!(f.0, 1 << 22);
        assert_eq!(f.scaled(Lac::TWO).0, 1 << 23);
        assert!(Freq::from_period_m(0.0).is_err());
        assert!(Freq::from_period_m(f32::NAN).is_err());
        assert!(Freq::from_period_m(1e-6).is_err());
        assert_eq!(Lac::from_f32(2.0).expect("lac"), Lac::TWO);
        assert_eq!(Lac::from_f32(1.5).expect("lac").0, 3 << 15);
        assert!((Lac::from_f32(1.97).expect("lac").to_f32() - 1.97).abs() < 1e-4);
        assert!(Lac::from_f32(0.5).is_err());
        assert!(Lac::from_f32(f32::NAN).is_err());
    }

    #[test]
    fn lattice_floor_and_fraction() {
        let f = Freq::from_period_m(4.0).expect("freq"); // 0.25 cycles per metre
        let p = lattice2(WPos::from_metres(5, -5), f);
        assert_eq!(p.cell, [1, -2]);
        assert_eq!(p.t(), [0.25, 0.75]);
        let o = LOff {
            cell: [1, 0],
            frac: [0xC000_0000, 0],
        };
        let q = p.offset(&o);
        assert_eq!(q.cell, [3, -2]); // 1 + 1 + carry
        assert_eq!(q.t(), [0.0, 0.75]);
        let p3 = lattice3(
            WPos3 {
                x: 0,
                y: -1,
                z: ONE_Q,
            },
            f,
        );
        assert_eq!(p3.cell, [0, -1, 0]);
        assert_eq!(p3.t()[2], 0.25);
        assert_eq!(lattice_axis(-1, Freq(1 << 32)), (-1, u32::MAX));
    }

    #[test]
    fn keys_and_offsets_differ() {
        let k = NoiseKey::new(5, 1);
        assert_ne!(k.hash2(0, 0), k.octave(1).hash2(0, 0));
        assert_ne!(k.hash2(0, 0), k.with_salt(2).hash2(0, 0));
        assert_ne!(k.hash3(0, 0, 0), k.hash3(0, 0, 1));
        assert_ne!(k.hash3(0, 0, 0), k.hash3(0, 0, 1 << 32));
        let a = LOff::<2>::for_octave(k, 0);
        let b = LOff::<2>::for_octave(k, 1);
        assert_ne!(a, b);
        assert!(a.cell.iter().all(|c| c.abs() <= 0x8000));
        assert_eq!(a, LOff::<2>::for_octave(k, 0));
    }

    #[test]
    fn from_parts_and_quintic() {
        let p = LPos::from_parts([0, 0], [0.5, 0.999_999_99]);
        assert_eq!(p.t()[0], 0.5);
        assert!(p.t()[1] < 1.0);
        assert_eq!(quintic(0.0), (0.0, 0.0));
        assert_eq!(quintic(1.0), (1.0, 0.0));
        assert_eq!(quintic(0.5).0, 0.5);
        assert_eq!(
            WPos3::from_2d(WPos::new(1, 2), 3),
            WPos3 { x: 1, y: 2, z: 3 }
        );
    }

    #[test]
    fn value2_range_derivs_and_continuity() {
        let k = NoiseKey::new(42, 3);
        check_derivs2(|p| value2(k, p), 2e-3);
        check_continuity2(|p| value2(k, p));
        let at = value2(k, &LPos::from_parts([7, 9], [0.0, 0.0]));
        assert_eq!(at.v, hash::to_signed(k.hash2(7, 9)));
        assert_eq!(at.d, [0.0, 0.0]);
        for i in 0..1000 {
            let p = LPos::from_parts([i, -i], [0.3, 0.7]);
            let v = value2(k, &p).v;
            assert!((-1.0..=1.0).contains(&v));
        }
    }

    #[test]
    fn value3_derivs_and_corner() {
        let k = NoiseKey::new(1, 9);
        check_derivs3(|p| value3(k, p), 2e-3);
        let at = value3(k, &LPos::from_parts([1, 2, 3], [0.0; 3]));
        assert_eq!(at.v, hash::to_signed(k.hash3(1, 2, 3)));
    }
}
