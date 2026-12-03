//! Wavelengths for glass with dispersion (`Material::dispersion`): a path that refracts
//! through such glass follows one wavelength, bends by that wavelength's index of refraction
//! and is weighted by its RGB response. Mirrored in march.wgsl (`spectral_rgb`,
//! `dispersion_ior`).

/// Shortest sampled wavelength (nm).
pub const LAMBDA_MIN: f64 = 380.0;
/// Width of the sampled range (nm).
pub const LAMBDA_RANGE: f64 = 340.0;

/// Fraunhofer lines in µm: d (the glass's nominal index), F (blue) and C (red).
const LAMBDA_D: f64 = 0.5876;
const LAMBDA_F: f64 = 0.4861;
const LAMBDA_C: f64 = 0.6563;

/// Per-channel factors that make the mean of `spectral_rgb` over the sampled range white
/// (test `spectral_rgb_averages_to_white`).
pub const SPECTRAL_NORM: [f64; 3] = [1.929846, 2.946889, 3.110814];

/// Wavelength (nm) for a random number in [0, 1).
pub fn wavelength(u: f64) -> f64 {
    LAMBDA_MIN + u * LAMBDA_RANGE
}

/// Cauchy coefficient B (µm²) for a dispersion given as n_F − n_C (0 = off).
pub fn cauchy_b(dispersion: f64) -> f64 {
    dispersion.max(0.0) / (1.0 / (LAMBDA_F * LAMBDA_F) - 1.0 / (LAMBDA_C * LAMBDA_C))
}

/// Index of refraction at `lambda` (nm) for the nominal index `ior` (at the d line) and the
/// Cauchy coefficient `b`.
pub fn ior_at(ior: f64, b: f64, lambda: f64) -> f64 {
    let l = lambda * 1e-3;
    (ior + b * (1.0 / (l * l) - 1.0 / (LAMBDA_D * LAMBDA_D))).max(1.0)
}

fn lobe(x: f64, mean: f64, s1: f64, s2: f64) -> f64 {
    let t = (x - mean) / if x < mean { s1 } else { s2 };
    (-0.5 * t * t).exp()
}

/// Linear sRGB response of `lambda` (nm): the CIE 1931 matching functions (multi-lobe fit of
/// Wyman, Sloan and Shirley 2013) in sRGB, negative parts clipped, scaled so that the mean
/// over the sampled range is white.
pub fn spectral_rgb(lambda: f64) -> [f64; 3] {
    let l = lambda;
    let x = 1.056 * lobe(l, 599.8, 37.9, 31.0) + 0.362 * lobe(l, 442.0, 16.0, 26.7) - 0.065 * lobe(l, 501.1, 20.4, 26.2);
    let y = 0.821 * lobe(l, 568.8, 46.9, 40.5) + 0.286 * lobe(l, 530.9, 16.3, 31.1);
    let z = 1.217 * lobe(l, 437.0, 11.8, 36.0) + 0.681 * lobe(l, 459.0, 26.0, 13.8);
    let r = 3.2406 * x - 1.5372 * y - 0.4986 * z;
    let g = -0.9689 * x + 1.8758 * y + 0.0415 * z;
    let b = 0.0557 * x - 0.2040 * y + 1.0570 * z;
    [r.max(0.0) * SPECTRAL_NORM[0], g.max(0.0) * SPECTRAL_NORM[1], b.max(0.0) * SPECTRAL_NORM[2]]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spectral_rgb_averages_to_white() {
        let n = 100_000;
        let mut sum = [0.0; 3];
        for i in 0..n {
            let c = spectral_rgb(wavelength((i as f64 + 0.5) / n as f64));
            for k in 0..3 {
                sum[k] += c[k] / n as f64;
            }
        }
        for v in sum {
            assert!((v - 1.0).abs() < 1e-5, "{sum:?}");
        }
    }

    #[test]
    fn blue_bends_more_than_red() {
        let b = cauchy_b(0.02);
        assert!((ior_at(1.5, b, 587.6) - 1.5).abs() < 1e-12);
        assert!((ior_at(1.5, b, 486.1) - ior_at(1.5, b, 656.3) - 0.02).abs() < 1e-9);
        assert!(ior_at(1.5, b, 400.0) > ior_at(1.5, b, 700.0));
    }

    #[test]
    fn wavelengths_look_like_their_color() {
        let blue = spectral_rgb(450.0);
        let green = spectral_rgb(530.0);
        let red = spectral_rgb(640.0);
        assert!(blue[2] > blue[0] && blue[2] > blue[1]);
        assert!(green[1] > green[0] && green[1] > green[2]);
        assert!(red[0] > red[1] && red[0] > red[2]);
    }
}
