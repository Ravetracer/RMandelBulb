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

/// Number of wavelength bins of the thin film (`thin_film`).
pub const FILM_BINS: usize = 16;

/// Mean of `spectral_rgb` over each of `FILM_BINS` equal parts of the sampled range (test
/// `film_bins_match_the_spectrum`); their mean is white.
pub const FILM_RGB: [[f64; 3]; FILM_BINS] = [
    [0.00132, 0.00072, 0.08931],
    [0.13194, 0.00000, 1.07415],
    [0.39985, 0.00000, 4.84476],
    [0.20198, 0.00000, 5.68134],
    [0.00000, 0.38406, 3.32583],
    [0.00000, 1.63509, 0.93094],
    [0.00000, 3.49515, 0.05368],
    [0.00000, 4.40828, 0.00000],
    [0.93483, 3.67978, 0.00000],
    [3.32405, 2.02300, 0.00000],
    [4.69061, 0.36325, 0.00000],
    [3.81788, 0.00000, 0.00000],
    [1.84869, 0.00000, 0.00000],
    [0.54410, 0.00000, 0.00000],
    [0.09561, 0.00547, 0.00000],
    [0.00913, 0.00520, 0.00000],
];

/// Color of the light a thin film (soap bubble, oil slick) reflects, relative to its mean
/// reflectance: a layer of `thickness` nm and index `ior` with the same medium on both sides,
/// seen at `cos_i` (cosine of the angle to the normal). Interference of the two reflected
/// waves (Airy), summed over `FILM_BINS` wavelengths; white on average, dark for films far
/// thinner than the wavelength (the black spot of a bubble).
pub fn thin_film(cos_i: f64, thickness: f64, ior: f64) -> [f64; 3] {
    let n = ior.max(1.0001);
    let r = (n - 1.0) / (n + 1.0);
    let r2 = r * r;
    let sin_t2 = (1.0 - cos_i * cos_i).max(0.0) / (n * n);
    let cos_t = (1.0 - sin_t2).max(0.0).sqrt();
    // Phase difference per 1/λ (λ in nm).
    let k = 4.0 * std::f64::consts::PI * n * thickness.max(0.0) * cos_t;
    let scale = (1.0 + r2) / (2.0 * r2);
    let mut c = [0.0; 3];
    for (i, w) in FILM_RGB.iter().enumerate() {
        let lambda = LAMBDA_MIN + LAMBDA_RANGE * (i as f64 + 0.5) / FILM_BINS as f64;
        let cp = (k / lambda).cos();
        let refl = 2.0 * r2 * (1.0 - cp) / (1.0 + r2 * r2 - 2.0 * r2 * cp) * scale;
        for j in 0..3 {
            c[j] += w[j] * refl / FILM_BINS as f64;
        }
    }
    c
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn film_bins_match_the_spectrum() {
        let m = 2000;
        for (i, w) in FILM_RGB.iter().enumerate() {
            let mut sum = [0.0; 3];
            for j in 0..m {
                let c = spectral_rgb(wavelength((i as f64 + (j as f64 + 0.5) / m as f64) / FILM_BINS as f64));
                for k in 0..3 {
                    sum[k] += c[k] / m as f64;
                }
            }
            for k in 0..3 {
                assert!((sum[k] - w[k]).abs() < 2e-4, "bin {i}: {sum:?} vs {w:?}");
            }
        }
    }

    #[test]
    fn thin_films_show_colors() {
        // Far thinner than the wavelength: dark. Around 300 nm: colored, not gray.
        let black = thin_film(1.0, 5.0, 1.33);
        assert!(black.iter().all(|v| *v < 0.05), "{black:?}");
        let c = thin_film(1.0, 300.0, 1.33);
        let (lo, hi) = (c[0].min(c[1]).min(c[2]), c[0].max(c[1]).max(c[2]));
        assert!(hi - lo > 0.5, "{c:?}");
        // Thick films average out toward white; the color changes with the angle.
        let w = (0..200).map(|i| thin_film(1.0, 20_000.0 + i as f64 * 7.0, 1.33)).fold([0.0; 3], |a, c| [a[0] + c[0] / 200.0, a[1] + c[1] / 200.0, a[2] + c[2] / 200.0]);
        assert!(w.iter().all(|v| (v - 1.0).abs() < 0.15), "{w:?}");
        assert!(thin_film(0.3, 300.0, 1.33) != c);
    }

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
