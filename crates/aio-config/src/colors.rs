//! The app's colours from one hue (aio's `app-theme.ts`): the kit's theme
//! tokens ([`tokens`]) and what is drawn outside the page, the splash and
//! the first-run download window ([`identity`]). Pure.

/// The app's hue from its id (aio's `appHue`: FNV-1a over the slug it
/// makes); an app's own is `Config::hue` (`[ui] hue` first).
pub use crate::icon::hue;

#[doc(hidden)]
pub type Hsl = (f64, f64, f64);

/// The sRGB channels of an HSL colour (h in degrees, s and l in 0..1), before gamma.
#[doc(hidden)]
pub fn rgb((h, s, l): Hsl) -> [f64; 3] {
    let a = s * l.min(1.0 - l);
    [0.0, 8.0, 4.0].map(|n| {
        let k = (n + h / 30.0) % 12.0;
        l - a * (k - 3.0).min(9.0 - k).clamp(-1.0, 1.0)
    })
}

/// Relative luminance (WCAG's gamma step, as aio has it).
#[doc(hidden)]
pub fn luminance(c: Hsl) -> f64 {
    let [r, g, b] = rgb(c).map(|v| if v <= 0.03928 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) });
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

/// `#rrggbb`, for colours that need an alpha suffix.
#[doc(hidden)]
pub fn hex(c: Hsl) -> String {
    rgb(c).iter().map(|v| format!("{:02x}", (255.0 * v).round() as u8)).fold("#".into(), |s, x| s + &x)
}

#[doc(hidden)]
pub fn contrast(a: f64, b: f64) -> f64 {
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

/// The accent fill and the ink on it: the vivid colour with dark ink when it
/// carries one, else a darker fill with white (yellows stay yellow).
/// (`hue` an integer: its text no float formatting, which a page then
/// leaves out: ~10 KB of wasm.)
#[doc(hidden)]
pub fn accent_fill(hue: u16) -> (String, &'static str, Hsl) {
    let h = f64::from(hue);
    let ink = luminance((h, 0.45, 0.11));
    if let Some(l) = (50..=64).rev().find(|&l| contrast(luminance((h, 0.82, f64::from(l) / 100.0)), ink) >= 4.6) {
        return (format!("hsl({hue} 82% {l}%)"), "dark", (h, 0.82, f64::from(l) / 100.0));
    }
    let l = (20..=52).rev().find(|&l| contrast(luminance((h, 0.72, f64::from(l) / 100.0)), 1.0) >= 4.6).unwrap_or(20);
    (format!("hsl({hue} 72% {l}%)"), "#fff", (h, 0.72, f64::from(l) / 100.0))
}

/// The app's colours outside its page (the splash, the download window),
/// as the theme has them for `hue`: `[light, dark]`, each `[background,
/// text, bar, track]` as `#rrggbb` (the page's `--aio-bg`, `--aio-text`,
/// `--aio-accent` and `--aio-border`).
pub fn identity(hue: u16) -> [[String; 4]; 2] {
    let h = f64::from(hue);
    let (_, _, bar) = accent_fill(hue);
    [
        [hex((h, 0.4, 0.99)), hex((h, 0.14, 0.12)), hex(bar), hex((h, 0.12, 0.88))],
        [hex((h, 0.14, 0.09)), hex((h, 0.1, 0.94)), hex(bar), hex((h, 0.1, 0.26))],
    ]
}

/// The accent as text, readable (4.6:1) on every background in `bgs`.
fn accent_ink(hue: u16, bgs: &[f64], dark: bool) -> String {
    let mut range: Box<dyn Iterator<Item = u32>> = if dark { Box::new(48..93) } else { Box::new((8..=52).rev()) };
    let h = f64::from(hue);
    match range.find(|&l| bgs.iter().all(|&bg| contrast(luminance((h, 0.68, f64::from(l) / 100.0)), bg) >= 4.6)) {
        Some(l) => format!("hsl({hue} 68% {l}%)"),
        None if dark => format!("hsl({hue} 68% 92%)"),
        None => format!("hsl({hue} 68% 8%)"),
    }
}

/// Luminance of `color-mix(in oklab, a p, b)` (`--aio-tint`).
#[doc(hidden)]
pub fn oklab_mix_luminance(a: Hsl, b: Hsl, p: f64) -> f64 {
    let lms = |c: Hsl| {
        let [r, g, b] = rgb(c).map(|v| if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) });
        [
            (0.412_221_470_8 * r + 0.536_332_536_3 * g + 0.051_445_992_9 * b).cbrt(),
            (0.211_903_498_2 * r + 0.680_699_545_1 * g + 0.107_396_956_6 * b).cbrt(),
            (0.088_302_461_9 * r + 0.281_718_837_6 * g + 0.629_978_700_5 * b).cbrt(),
        ]
    };
    let (x, y) = (lms(a), lms(b));
    let [l, m, s] = [0, 1, 2].map(|i| (x[i] * p + y[i] * (1.0 - p)).powi(3));
    let c = |v: f64| v.clamp(0.0, 1.0);
    0.2126 * c(4.076_741_662_1 * l - 3.307_711_591_3 * m + 0.230_969_929_2 * s)
        + 0.7152 * c(-1.268_438_004_6 * l + 2.609_757_401_1 * m - 0.341_319_396_5 * s)
        + 0.0722 * c(-0.004_196_086_3 * l - 0.703_418_614_7 * m + 1.707_614_701 * s)
}

/// A percentage to one decimal, as JS prints it (`14`, `8.5`): in
/// integers, so a page carries no float formatting.
fn pct(x: f64) -> String {
    let tenths = (x * 1000.0).round() as u64;
    match tenths % 10 {
        0 => format!("{}%", tenths / 10),
        d => format!("{}.{d}%", tenths / 10),
    }
}

/// The theme's tokens for `hue` (aio's `appThemeTokensCss`), light and dark,
/// opening `@layer aio` so any app rule wins: `aio::kit::theme::tokens_css`
/// closes it after its hue-free tail. `soft` keeps the neutrals near grey
/// (aio's `"neutral": "soft"`); the accent keeps the hue. Pure, so
/// `aio::theme!()` makes it as the app builds: a page runs none of it.
pub fn tokens(hue: u16, soft: bool) -> String {
    let h = f64::from(hue);
    let ns = |s: f64| if soft { s.min(0.04) } else { s };
    let (accent, on_accent, fill) = accent_fill(hue);
    let on_accent = if on_accent == "dark" { format!("hsl({hue} 45% 11%)") } else { on_accent.into() };
    let (surf_light, surf_dark) = ((0.0, 0.0, 1.0), (h, ns(0.12), 0.13));
    let ink_light = accent_ink(
        hue,
        &[
            luminance((h, ns(0.4), 0.99)),
            luminance(surf_light),
            luminance((h, ns(0.3), 0.97)),
            oklab_mix_luminance(fill, surf_light, 0.1),
        ],
        false,
    );
    let ink_dark = accent_ink(
        hue,
        &[
            luminance((h, ns(0.14), 0.09)),
            luminance(surf_dark),
            luminance((h, ns(0.1), 0.17)),
            oklab_mix_luminance(fill, surf_dark, 0.1),
        ],
        true,
    );
    let n = |l: u32, s: f64| format!("hsl({hue} {} {l}%)", pct(ns(s)));
    let shadow = hex((h, ns(0.14), 0.12));
    format!(
        r#"@layer aio {{
:root{{
  --aio-hue:{hue};
  --aio-accent:{accent};
  --aio-on-accent:{on_accent};
  --aio-accent-ink:{ink_light};
  --aio-bg:{bg};
  --aio-surface:#fff;
  --aio-surface-2:{s2};
  --aio-text:{text};
  --aio-muted:{muted};
  --aio-border:{border};
  --aio-danger:hsl(2 72% 45%);
  --aio-on-danger:#fff;
  --aio-ok:hsl(152 62% 32%);
  --aio-warn:hsl(38 82% 38%);
  --aio-r-1:6px; --aio-r-2:10px; --aio-r-3:14px; --aio-r-4:20px;
  --aio-page:72rem;
  --aio-s-1:.25rem; --aio-s-2:.5rem; --aio-s-3:.75rem;
  --aio-s-4:1rem; --aio-s-5:1.5rem; --aio-s-6:2.5rem;
  --aio-font:ui-sans-serif,system-ui,-apple-system,"Segoe UI",Inter,Roboto,
    "Helvetica Neue",Arial,sans-serif;
  --aio-mono:ui-monospace,SFMono-Regular,"SF Mono",Menlo,Consolas,
    "Liberation Mono",monospace;
  --aio-shadow-1:0 1px 2px {shadow}14;
  --aio-shadow-2:0 6px 24px -8px {shadow}2e,0 1px 2px {shadow}14;
  --aio-ring:0 0 0 3px color-mix(in oklab, var(--aio-accent) 35%, transparent);
  --aio-tint:color-mix(in oklab, var(--aio-accent) 10%, var(--aio-surface));
}}
@media (prefers-color-scheme: dark){{:root{{
  --aio-accent-ink:{ink_dark};
  --aio-bg:{bg_d};
  --aio-surface:{surf_d};
  --aio-surface-2:{s2_d};
  --aio-text:{text_d};
  --aio-muted:{muted_d};
  --aio-border:{border_d};
  --aio-danger:hsl(2 78% 66%);
  --aio-ok:hsl(152 52% 58%);
  --aio-warn:hsl(38 84% 62%);
  --aio-shadow-1:0 1px 2px #0006;
  --aio-shadow-2:0 8px 28px -10px #0009,0 1px 2px #0006;
}}}}
"#,
        bg = n(99, 0.4),
        s2 = n(97, 0.3),
        text = n(12, 0.14),
        muted = n(42, 0.08),
        border = n(88, 0.12),
        bg_d = n(9, 0.14),
        surf_d = n(13, 0.12),
        s2_d = n(17, 0.1),
        text_d = n(94, 0.1),
        muted_d = n(64, 0.08),
        border_d = n(26, 0.1),
    )
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_identity_is_the_theme_s_own_colours_and_readable() {
        let [light, dark] = super::identity(210);
        assert_eq!(light[0], super::hex((210.0, 0.4, 0.99)));
        let lum = |c: &str| {
            let v = |i: usize| f64::from(u8::from_str_radix(&c[i..i + 2], 16).unwrap()) / 255.0;
            let g = |x: f64| if x <= 0.03928 { x / 12.92 } else { ((x + 0.055) / 1.055).powf(2.4) };
            0.2126 * g(v(1)) + 0.7152 * g(v(3)) + 0.0722 * g(v(5))
        };
        for [bg, text, ..] in [&light, &dark] {
            assert!(super::contrast(lum(bg), lum(text)) >= 7.0, "{bg} {text}");
        }
        assert!(light.iter().chain(&dark).all(|c| c.len() == 7 && c.starts_with('#')));
    }

    #[test]
    fn a_percentage_prints_as_js_does_without_float_formatting() {
        use super::pct;
        assert_eq!([pct(0.14), pct(0.085), pct(0.04), pct(0.0), pct(1.0)], ["14%", "8.5%", "4%", "0%", "100%"]);
    }
}
