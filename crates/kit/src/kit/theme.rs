//! The default theme's tokens (aio's `app-theme.ts`): every `--aio-*` colour is
//! made from one hue, hashed from the app's id so a rename never recolours.
//! The two inks are solved for contrast against that hue (the fill against
//! its label, text against every background it lands on), so a theme is
//! readable whatever the hue. Pure; byte-for-byte aio's output.

pub use aio_core::colors::hue;

/// The theme's tokens for `hue` (aio's `appThemeTokensCss`), light and dark, in
/// `@layer aio` so any app rule wins. `soft` keeps the neutrals near grey
/// (aio's `"neutral": "soft"`); the accent keeps the hue.
pub fn tokens_css(hue: u16, soft: bool) -> String {
    closed(&aio_config::colors::tokens(hue, soft))
}

/// [`aio_config::colors::tokens`]' `head` with the hue-free tail, its layer closed.
fn closed(head: &str) -> String {
    format!("{head}{DANGER_INK}\n}}\n")
}

/// The hue-free tail of the tokens: the danger ink solved from its fill, and
/// the high-contrast token values; in the browser without its comments and
/// needless spaces, as the kit's part ([`super::theme_css`]).
#[cfg(not(target_arch = "wasm32"))]
const DANGER_INK: &str = DANGER_INK_CSS;
#[cfg(target_arch = "wasm32")]
const DANGER_INK: &str = aio_core::shrunk!(css, DANGER_INK_CSS);
const DANGER_INK_CSS: &str = r#"/* The ink ON a danger fill, solved from the fill itself: white where the
   fill is darker than the WCAG white/black crossover (relative luminance
   1791 in ten-thousandths), black where it is lighter — the better of the two, never under
   4.58:1. A fixed dark ink for the lightened dark-mode fill broke every app
   that sets its own --aio-danger (white on #d32f2f became 3.65:1); an engine
   without relative colour keeps white, as before. */
@supports (color: color(from red srgb-linear calc(r * 0.5) g b)){:root{
  --aio-on-danger:color(from var(--aio-danger) srgb-linear calc(clamp(0, (1791 - (2126 * r + 7152 * g + 722 * b)) * 10, 1)) calc(clamp(0, (1791 - (2126 * r + 7152 * g + 722 * b)) * 10, 1)) calc(clamp(0, (1791 - (2126 * r + 7152 * g + 722 * b)) * 10, 1)));
}}

/* "prefers-contrast: more", the TOKEN half: inert custom properties, so it
   belongs with the tokens every mode keeps — the kit and any app reading
   var(--aio-border) get the high-contrast values in "tokens" mode too. The
   rules that paint (focus ring, border width) stay in the visual half. */
@media (prefers-contrast:more){:root{
  --aio-border:var(--aio-text);
  --aio-muted:var(--aio-text);
  --aio-shadow-1:none;
  --aio-shadow-2:none;
}}"#;

/// A constant sheet as the page takes it: shrunk in the browser.
macro_rules! small {
    ($css:expr) => {{
        #[cfg(target_arch = "wasm32")]
        let css = aio_core::shrunk!(css, $css);
        #[cfg(not(target_arch = "wasm32"))]
        let css = $css;
        css
    }};
}

/// The look: plain elements styled (type, `button`, `input`, `table`,
/// `kbd`, `dialog`…, each in `@layer aio` and `:where(..)`, so any rule of
/// the app's wins), the `.container` page shell and the classes `.card`,
/// `.stack`, `.row`, `.grid`, `.muted`, `.badge`. An app opts in by passing
/// it after [`super::theme_css`]; a port that brings its own CSS leaves it
/// out. In the browser without comments or needless spaces.
pub const LOOK: &str = small!(concat!(
    include_str!("../../assets/look.css"),
    include_str!("../../assets/layout.css"),
    include_str!("../../assets/environments.css")
));

/// [`LOOK`] without its layout (`[ui] layout = false`): no page shell, no
/// layout classes.
#[doc(hidden)]
pub const LOOK_BARE: &str =
    small!(concat!(include_str!("../../assets/look.css"), include_str!("../../assets/environments.css")));

/// The aio CSS a page takes before its own, from `[ui]` (aio's `ui.theme`,
/// `ui.hue`, `ui.layout`; `aio::theme!()` makes the app's as it builds):
/// the tokens, from `ui.hue` or the hue of app `id`, with the kit's
/// controls, and the [`LOOK`] unless `ui.theme` leaves it out (`Auto` does
/// when the app `ships_css`). `Look::None`: nothing.
#[cfg(not(target_arch = "wasm32"))]
pub fn sheet(ui: &aio_core::config::Ui, id: &str, ships_css: bool) -> String {
    use aio_core::config::{Look, Neutral};
    let look = match ui.theme {
        Look::None => return String::new(),
        Look::Tokens => "",
        Look::Auto if ships_css => "",
        _ if ui.layout => LOOK,
        _ => LOOK_BARE,
    };
    made(&aio_config::colors::tokens(ui.hue.unwrap_or_else(|| hue(id)), ui.neutral == Neutral::Soft), look)
}

/// The tokens of `head` ([`aio_config::colors::tokens`]), `look` and the kit's
/// controls: what `aio::theme!()` expands to, its tokens made as the app
/// builds, naming only the look `[ui]` asks for, so a page carries no other.
#[doc(hidden)]
pub fn made(head: &str, look: &str) -> String {
    let look = if look.is_empty() { String::new() } else { format!("{look}\n") };
    closed(head) + "\n" + &look + super::kit_css()
}

/// What `aio::use_css!("assets/style.css")` puts before the app's `sheets`
/// (their text now: under `ax dev`, as saved), from `[ui]` as the app was
/// built: the tokens of `head` with the kit's controls, and `look`. With
/// `auto` (`theme = "auto"`) the look is there while the sheets hold no
/// rule, and steps aside once they do: the app then styles every plain
/// element itself, as it would with no framework. No `head`: nothing
/// (`theme = "none"`).
#[doc(hidden)]
pub fn before(head: &str, look: &str, auto: bool, sheets: &[String]) -> String {
    match head.is_empty() {
        true => String::new(),
        false => made(head, if auto && sheets.iter().any(|s| has_rule(s)) { "" } else { look }),
    }
}

/// Does stylesheet `css` hold anything but comments and space?
fn has_rule(mut css: &str) -> bool {
    loop {
        css = css.trim_start();
        match css.strip_prefix("/*") {
            Some(rest) => css = rest.split_once("*/").map_or("", |(_, after)| after),
            None => return !css.is_empty(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use aio_config::colors::{Hsl, contrast, luminance, oklab_mix_luminance};
    use aio_core::config::{Look, Ui};

    #[test]
    fn an_auto_look_steps_aside_once_the_apps_sheets_hold_a_rule() {
        let s = |css: &str| vec![css.to_string()];
        let (head, look) = ("--aio-bg:#fff", "LOOK{}");
        let with = |auto, css: &str| before(head, look, auto, &s(css)).contains("LOOK{}");
        assert!(with(true, "") && with(true, " /* notes */\n/* more */ "), "no rule yet: the whole look");
        assert!(!with(true, "/* mine */ main { max-width: 40rem }"), "a rule: the app's stage");
        assert!(with(true, "/* unclosed"), "a comment never closed holds no rule");
        assert!(with(false, "main{}"), "theme = \"full\": the look stays under the app's sheet");
        assert!(before(head, "", false, &s("")).contains(head), "tokens and the kit either way");
        assert_eq!(before("", look, true, &s("")), "", "theme = \"none\": nothing");
    }

    /// The browser's tokens tail: the same rules, no comments.
    #[test]
    fn the_danger_ink_shrinks_to_the_same_rules() {
        let min = aio_core::shrunk!(css, DANGER_INK_CSS);
        assert!(!min.contains("/*") && !min.contains('\n') && min.len() * 2 < DANGER_INK_CSS.len(), "{min}");
        assert!(min.contains("@supports (color:color(from red srgb-linear calc(r * 0.5) g b)){:root{--aio-on-danger:"));
        assert!(min.contains("calc(clamp(0,(1791 - (2126 * r + 7152 * g + 722 * b)) * 10,1))"), "{min}");
        assert!(min.ends_with("@media (prefers-contrast:more){:root{--aio-border:var(--aio-text);--aio-muted:var(--aio-text);--aio-shadow-1:none;--aio-shadow-2:none}}"), "{min}");
    }

    #[test]
    fn the_look_follows_the_theme_mode_its_hue_and_layout() {
        // aio tests/app-theme.test.ts, standalone-theme-auto-app-css.test.ts.
        let ui = |theme, hue, layout| Ui { theme, hue, layout, ..Ui::default() };
        let full = sheet(&ui(Look::Full, None, true), "kit", false);
        assert_eq!(
            full,
            format!("{}\n{LOOK}\n{}", tokens_css(hue("kit"), false), super::super::CSS),
            "the whole theme"
        );
        assert!(
            full.contains(":where(.container)") && !full.contains(":where(main)"),
            "the page shell is opt-in: a bare <main> is the app's"
        );
        assert_eq!(sheet(&ui(Look::Auto, None, true), "kit", false), full, "auto: the look while the app has no CSS");
        let tokens = sheet(&ui(Look::Tokens, None, true), "kit", false);
        assert_eq!(sheet(&ui(Look::Auto, None, true), "kit", true), tokens, "and steps aside when it has");
        assert!(tokens.contains("--aio-hue:") && tokens.contains(".aio-btn {"), "tokens and the kit's controls");
        assert!(!tokens.contains("body{") && !tokens.contains(":where(.container)"), "nothing paints a bare element");
        assert_eq!(super::super::theme_css(hue("kit")), tokens, "theme_css: the tokens and the kit's controls");
        assert_eq!(sheet(&ui(Look::None, None, true), "kit", false), "");
        assert!(sheet(&ui(Look::Full, Some(210), true), "kit", true).contains("--aio-hue:210;"), "the hue knob");
        let bare = sheet(&ui(Look::Full, None, false), "kit", false);
        assert!(!bare.contains(":where(.container)") && !bare.contains(":where(.card)"), "no layout");
        assert!(
            bare.contains(":where(h1,h2,h3,h4,h5,h6)") && bare.contains("prefers-reduced-motion"),
            "the look stays"
        );
        assert!(bare.contains("/* ── the three environments ") && bare.contains(".aio-btn {"));
        assert_eq!(bare.matches('{').count(), bare.matches('}').count());
        let soft = Ui { neutral: aio_core::config::Neutral::Soft, ..Ui::default() };
        assert!(sheet(&soft, "kit", false).starts_with(&tokens_css(hue("kit"), true)), "[ui] neutral = \"soft\"");
    }

    #[test]
    fn the_hue_is_the_ids_and_the_same_on_every_machine() {
        assert_eq!((hue("notes"), hue("todo"), hue("contacts")), (226, 61, 40));
    }

    #[test]
    fn the_tokens_are_aios_byte_for_byte() {
        assert_eq!(tokens_css(hue("todo"), false), include_str!("../../tests/fixtures/aio-theme-tokens-61.css"));
        let green = tokens_css(115, false);
        assert!(green.contains("--aio-accent-ink:hsl(115 68% 30%);"), "solved per hue: {green}");
        assert!(green.contains("--aio-shadow-1:0 1px 2px #1b231a14;"));
    }

    #[test]
    fn a_blue_takes_white_ink_and_soft_neutrals_are_near_grey() {
        let blue = tokens_css(230, true);
        assert!(blue.contains("--aio-on-accent:#fff;"), "{blue}");
        assert!(blue.contains("--aio-text:hsl(230 4% 12%);") && blue.contains("--aio-surface-2:hsl(230 4% 97%);"));
        assert!(tokens_css(61, false).contains("--aio-on-accent:hsl(61 45% 11%);"), "a yellow keeps its colour");
    }

    /// Colour token `name`: the dark block's when `dark` and it sets one,
    /// else the light block's.
    fn token_in(css: &str, name: &str, dark: bool) -> Hsl {
        let (light, dark_block) = css.split_once("prefers-color-scheme: dark").unwrap();
        let key = format!("{name}:");
        let block = if dark && dark_block.contains(&key) { dark_block } else { light };
        let v = block[block.find(&key).unwrap() + key.len()..].split(';').next().unwrap();
        if v == "#fff" {
            return (0.0, 0.0, 1.0);
        }
        let n: Vec<f64> = v
            .trim_start_matches("hsl(")
            .trim_end_matches(')')
            .split(' ')
            .map(|p| p.trim_end_matches('%').parse().unwrap())
            .collect();
        (n[0], n[1] / 100.0, n[2] / 100.0)
    }

    #[test]
    fn labels_and_accent_text_clear_aa_on_every_surface_and_every_hue() {
        for soft in [false, true] {
            for h in 0..360 {
                let css = tokens_css(h, soft);
                let r = |a: Hsl, b: Hsl| contrast(luminance(a), luminance(b));
                let accent = token_in(&css, "--aio-accent", false);
                assert!(r(accent, token_in(&css, "--aio-on-accent", false)) >= 4.5, "hue {h}: the fill's label");
                for dark in [false, true] {
                    let ink = token_in(&css, "--aio-accent-ink", dark);
                    let surface = token_in(&css, "--aio-surface", dark);
                    for bg in ["--aio-bg", "--aio-surface", "--aio-surface-2"] {
                        assert!(r(ink, token_in(&css, bg, dark)) >= 4.5, "hue {h} dark {dark}: accent text on {bg}");
                    }
                    let tint = oklab_mix_luminance(accent, surface, 0.1);
                    assert!(contrast(luminance(ink), tint) >= 4.5, "hue {h} dark {dark}: accent text on the tint");
                    let text = r(token_in(&css, "--aio-text", dark), token_in(&css, "--aio-bg", dark));
                    assert!(text >= 7.0, "hue {h} dark {dark}: body text {text}");
                }
            }
        }
    }

    #[test]
    fn one_layer_no_alpha_on_a_colour_function_no_float_noise_and_real_shadows() {
        for h in [0, 61, 115, 230, 356] {
            let css = tokens_css(h, false);
            assert!(
                css.starts_with("@layer aio {") && css.matches("@layer").count() == 1,
                "one layer: the app's CSS wins"
            );
            assert_eq!(css.matches('{').count(), css.matches('}').count());
            let alpha =
                |l: &str| l.match_indices(')').any(|(i, _)| l[i + 1..].starts_with(|c: char| c.is_ascii_hexdigit()));
            assert!(!css.lines().any(alpha), "a colour function with an alpha suffix");
            let noisy = |l: &str| {
                l.split(|c: char| !(c.is_ascii_digit() || c == '.'))
                    .any(|n| n.split_once('.').is_some_and(|(_, f)| f.len() >= 4))
            };
            assert!(!css.lines().any(noisy), "float noise");
            let shadows: Vec<&str> = css
                .match_indices("--aio-shadow-")
                .map(|(i, _)| css[i..].split_once(':').unwrap().1.split(';').next().unwrap())
                .collect();
            assert_eq!(shadows.iter().filter(|s| **s == "none").count(), 2, "off for prefers-contrast: more");
            for layer in shadows.iter().filter(|s| **s != "none").flat_map(|s| s.split(',')) {
                let w: Vec<&str> = layer.split(' ').collect();
                assert!(
                    (4..=5).contains(&w.len()) && w[..w.len() - 1].iter().all(|v| *v == "0" || v.ends_with("px")),
                    "{layer}"
                );
                assert!(
                    w[w.len() - 1].starts_with('#') && w[w.len() - 1][1..].chars().all(|c| c.is_ascii_hexdigit()),
                    "{layer}"
                );
            }
        }
    }
}
