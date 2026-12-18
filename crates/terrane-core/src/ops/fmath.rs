//! ops::fmath: deterministic float maths over `libm` (plan 2.1).
//!
//! Owner: E0b.
//!
//! The std methods `sin`, `exp`, `powf`, `mul_add` ... may use the platform's maths library or
//! hardware instructions and so differ between machines. Maths that affects results uses these
//! wrappers instead (clippy forbids the std forms in core, light and packs). `sqrt`, `abs`,
//! `floor`, `ceil`, `round`, `min`, `max` are exact in IEEE 754 and stay on the std types.
//! f32 functions have plain names; f64 functions end in `64`.

#![allow(clippy::excessive_precision)]

macro_rules! unary {
    ($($(#[$m:meta])* $n32:ident, $l32:ident, $n64:ident, $l64:ident;)*) => {$(
        $(#[$m])*
        #[inline]
        pub fn $n32(x: f32) -> f32 {
            libm::$l32(x)
        }
        $(#[$m])*
        #[inline]
        pub fn $n64(x: f64) -> f64 {
            libm::$l64(x)
        }
    )*};
}

unary! {
    /// Sine (radians).
    sin, sinf, sin64, sin;
    /// Cosine (radians).
    cos, cosf, cos64, cos;
    /// Tangent (radians).
    tan, tanf, tan64, tan;
    /// Arc sine.
    asin, asinf, asin64, asin;
    /// Arc cosine.
    acos, acosf, acos64, acos;
    /// Arc tangent.
    atan, atanf, atan64, atan;
    /// Hyperbolic sine.
    sinh, sinhf, sinh64, sinh;
    /// Hyperbolic cosine.
    cosh, coshf, cosh64, cosh;
    /// Hyperbolic tangent.
    tanh, tanhf, tanh64, tanh;
    /// e^x.
    exp, expf, exp64, exp;
    /// 2^x.
    exp2, exp2f, exp2_64, exp2;
    /// e^x - 1.
    exp_m1, expm1f, exp_m1_64, expm1;
    /// Natural logarithm.
    ln, logf, ln64, log;
    /// ln(1 + x).
    ln_1p, log1pf, ln_1p64, log1p;
    /// Base-2 logarithm.
    log2, log2f, log2_64, log2;
    /// Base-10 logarithm.
    log10, log10f, log10_64, log10;
    /// Cube root.
    cbrt, cbrtf, cbrt64, cbrt;
}

/// atan2(y, x).
#[inline]
pub fn atan2(y: f32, x: f32) -> f32 {
    libm::atan2f(y, x)
}
/// atan2(y, x).
#[inline]
pub fn atan2_64(y: f64, x: f64) -> f64 {
    libm::atan2(y, x)
}
/// x^y.
#[inline]
pub fn powf(x: f32, y: f32) -> f32 {
    libm::powf(x, y)
}
/// x^y.
#[inline]
pub fn powf64(x: f64, y: f64) -> f64 {
    libm::pow(x, y)
}
/// sqrt(x^2 + y^2) without overflow.
#[inline]
pub fn hypot(x: f32, y: f32) -> f32 {
    libm::hypotf(x, y)
}
/// sqrt(x^2 + y^2) without overflow.
#[inline]
pub fn hypot64(x: f64, y: f64) -> f64 {
    libm::hypot(x, y)
}
/// Fused multiply-add `x * y + z` with one rounding (software, deterministic).
#[inline]
pub fn fma(x: f32, y: f32, z: f32) -> f32 {
    libm::fmaf(x, y, z)
}
/// Fused multiply-add `x * y + z` with one rounding (software, deterministic).
#[inline]
pub fn fma64(x: f64, y: f64, z: f64) -> f64 {
    libm::fma(x, y, z)
}
/// `(sin x, cos x)`.
#[inline]
pub fn sin_cos(x: f32) -> (f32, f32) {
    libm::sincosf(x)
}
/// `(sin x, cos x)`.
#[inline]
pub fn sin_cos64(x: f64) -> (f64, f64) {
    libm::sincos(x)
}

/// x^n by repeated squaring (exact sequence of multiplies, deterministic).
pub fn powi(x: f32, n: i32) -> f32 {
    let mut base = if n < 0 { 1.0 / x } else { x };
    let mut e = n.unsigned_abs();
    let mut acc = 1.0f32;
    while e > 0 {
        if e & 1 == 1 {
            acc *= base;
        }
        base *= base;
        e >>= 1;
    }
    acc
}

/// x^n by repeated squaring.
pub fn powi64(x: f64, n: i32) -> f64 {
    let mut base = if n < 0 { 1.0 / x } else { x };
    let mut e = n.unsigned_abs();
    let mut acc = 1.0f64;
    while e > 0 {
        if e & 1 == 1 {
            acc *= base;
        }
        base *= base;
        e >>= 1;
    }
    acc
}

/// Linear interpolation `a + (b - a) * t` (no fused multiply-add).
#[inline]
pub fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

/// Clamp to 0..1.
#[inline]
pub fn saturate(x: f32) -> f32 {
    x.clamp(0.0, 1.0)
}

/// Hermite smoothstep between `e0` and `e1`.
#[inline]
pub fn smoothstep(e0: f32, e1: f32, x: f32) -> f32 {
    let t = saturate((x - e0) / (e1 - e0));
    t * t * (3.0 - 2.0 * t)
}

/// Degrees to radians.
#[inline]
pub fn to_radians(deg: f32) -> f32 {
    deg * (std::f32::consts::PI / 180.0)
}

/// Degrees to radians.
#[inline]
pub fn to_radians64(deg: f64) -> f64 {
    deg * (std::f64::consts::PI / 180.0)
}

/// Fractional part `x - floor(x)` in `[0, 1)`.
#[inline]
pub fn fract(x: f32) -> f32 {
    x - x.floor()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::{FRAC_PI_2, PI};

    fn close(a: f32, b: f32, tol: f32) -> bool {
        (a - b).abs() <= tol
    }

    #[test]
    fn analytic_values_f32() {
        assert_eq!(sin(0.0), 0.0);
        assert!(close(sin(FRAC_PI_2), 1.0, 1e-7));
        assert!(close(cos(PI), -1.0, 1e-7));
        assert!(close(tan(PI / 4.0), 1.0, 1e-6));
        assert!(close(asin(1.0), FRAC_PI_2, 1e-7));
        assert!(close(acos(0.0), FRAC_PI_2, 2e-7));
        assert!(close(atan(1.0), PI / 4.0, 1e-7));
        assert!(close(atan2(1.0, -1.0), 3.0 * PI / 4.0, 1e-6));
        assert!(close(atan2(-1.0, -1.0), -3.0 * PI / 4.0, 1e-6));
        assert_eq!(sinh(0.0), 0.0);
        assert_eq!(cosh(0.0), 1.0);
        assert_eq!(tanh(0.0), 0.0);
        assert_eq!(exp(0.0), 1.0);
        assert_eq!(exp2(10.0), 1024.0);
        assert_eq!(exp_m1(0.0), 0.0);
        assert_eq!(ln(1.0), 0.0);
        assert_eq!(ln_1p(0.0), 0.0);
        assert_eq!(log2(1024.0), 10.0);
        assert_eq!(log10(1000.0), 3.0);
        assert_eq!(cbrt(27.0), 3.0);
        assert_eq!(powf(2.0, 10.0), 1024.0);
        assert_eq!(hypot(3.0, 4.0), 5.0);
        assert_eq!(fma(2.0, 3.0, 1.0), 7.0);
        let (s, c) = sin_cos(0.0);
        assert_eq!((s, c), (0.0, 1.0));
    }

    #[test]
    fn analytic_values_f64() {
        use std::f64::consts::PI as P;
        assert!((sin64(P / 2.0) - 1.0).abs() < 1e-15);
        assert!((cos64(P) + 1.0).abs() < 1e-15);
        assert!((tan64(P / 4.0) - 1.0).abs() < 1e-15);
        assert!((asin64(1.0) - P / 2.0).abs() < 1e-15);
        assert!((acos64(1.0)).abs() < 1e-15);
        assert!((atan64(1.0) - P / 4.0).abs() < 1e-15);
        assert!((atan2_64(1.0, 1.0) - P / 4.0).abs() < 1e-15);
        assert_eq!(sinh64(0.0), 0.0);
        assert_eq!(cosh64(0.0), 1.0);
        assert_eq!(tanh64(0.0), 0.0);
        assert_eq!(exp64(0.0), 1.0);
        assert_eq!(exp2_64(3.0), 8.0);
        assert_eq!(exp_m1_64(0.0), 0.0);
        assert_eq!(ln64(1.0), 0.0);
        assert_eq!(ln_1p64(0.0), 0.0);
        assert_eq!(log2_64(8.0), 3.0);
        assert_eq!(log10_64(100.0), 2.0);
        assert_eq!(cbrt64(-8.0), -2.0);
        assert_eq!(powf64(3.0, 2.0), 9.0);
        assert_eq!(hypot64(5.0, 12.0), 13.0);
        assert_eq!(fma64(2.0, 3.0, 1.0), 7.0);
        assert_eq!(sin_cos64(0.0), (0.0, 1.0));
    }

    #[test]
    fn powi_exact() {
        assert_eq!(powi(2.0, 10), 1024.0);
        assert_eq!(powi(2.0, -2), 0.25);
        assert_eq!(powi(5.0, 0), 1.0);
        assert_eq!(powi64(-3.0, 3), -27.0);
        assert_eq!(powi64(2.0, -1), 0.5);
    }

    #[test]
    fn helpers() {
        assert_eq!(lerp(2.0, 4.0, 0.5), 3.0);
        assert_eq!(saturate(-1.0), 0.0);
        assert_eq!(saturate(2.0), 1.0);
        assert_eq!(smoothstep(0.0, 1.0, 0.5), 0.5);
        assert_eq!(smoothstep(0.0, 1.0, -3.0), 0.0);
        assert!(close(to_radians(180.0), PI, 1e-7));
        assert!((to_radians64(90.0) - std::f64::consts::FRAC_PI_2).abs() < 1e-15);
        assert_eq!(fract(-0.25), 0.75);
        assert_eq!(fract(2.5), 0.5);
    }
}
