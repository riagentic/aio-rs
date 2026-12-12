# Theming and styles

An app's look is plain CSS: aio's first, as `[ui]` in `aio.toml` asks
(the kit's theme: its `--aio-*` tokens and the kit's controls; with
`theme = "full"` the look of plain elements too), then the app's own
stylesheets. Under `ax dev` a saved stylesheet shows at once, with no
compile. Feature `kit`.

- **Use the theme** to get a readable, accessible app from one hue, and
  the kit's controls styled. It styles nothing else: a plain `button` or
  `kbd` looks as the browser draws it.
- **Add the look** to have plain elements styled too: `[ui] theme =
  "auto"`, as the app template writes, has it while the app's stylesheet
  holds no rule; `"full"` keeps it under the app's rules. A port that
  brings its own CSS looks as it did (`"auto"`, or `"tokens"`).
- **Bring your own CSS** on top (it wins: the theme sits in `@layer aio`),
  or adopt the theme as a file of the app's own, or leave aio's CSS out.

## The page's CSS

<!-- ask: style the app with my own CSS -->

```rust,ignore
// ax create's template (src/lib.rs), compiled by ax's own tests:
style { {aio::use_css!("assets/style.css")} }
```

`aio::use_css!("file.css", …)` makes the page's stylesheet by convention:
aio's CSS as `[ui]` in `aio.toml` asks, then the files, light or dark as
`[ui] scheme` says. The longer form, `aio::use_css!(scheme, made…;
"file.css", …)`, is for an app that picks them itself:

- Sheets made in code go before the `;` and come first (aio's:
  `&aio::theme!()`, which reads `[ui]` as the app builds); files follow,
  paths from the package's folder.
- A dev build re-reads a saved file and redraws within 0.05 s, no compile;
  in a browser under `ax dev --web` the page asks the dev server. A
  release build has the files built in (`include_str!`) and reads none.
- Put it in a hole (`style { {aio::use_css!(..)} }`), where it follows
  the saved files; never keep CSS in `once` (made once, stale after an
  edit).
- `scheme` is light or dark: `aio::ui::scheme()` (`[ui] scheme`: the
  OS's by default), or the app's own `bool` (below).

`aio::ui::page_css(&[sheets], scheme)` is the same without the live
reload, for CSS an app builds itself.

## One hue

```rust
use aio::config::{Look, Ui};
use aio::kit::theme;

# fn main() {
// Every --aio-* colour comes from one hue, hashed from the app's id.
let hue = theme::hue("notes");
assert_eq!(hue, theme::hue("notes"), "the same on every machine");
let tokens = theme::tokens_css(hue, false);
assert!(tokens.starts_with("@layer aio") && tokens.contains("--aio-accent:"));

// [ui] in aio.toml, as the kit's sheet reads it.
let ui = Ui { hue: Some(210), ..Ui::default() };
let css = theme::sheet(&ui, "notes", false);
assert!(css.contains("--aio-hue:210;"));
assert_eq!(theme::sheet(&Ui { theme: Look::None, ..ui }, "notes", false), "", "no aio CSS at all");
# }
```

- `aio::kit::theme::hue(id)`: the hue of an app id (aio's `appHue`: hashed
  over the slug the id makes, so `My Notes` and `my-notes` are one colour;
  a rename recolours, a new machine doesn't).
- `aio::hue!()`: the app's own hue as it builds (`Config::hue`: `[ui] hue`,
  else its id's), the one its page, icon, splash and download window share.
- `aio::kit::theme::tokens_css(hue, soft)`: the tokens alone, light and
  dark; `soft` keeps the neutrals near grey (the accent keeps the hue).
  The inks are solved for contrast against that hue, so text stays
  readable (4.6:1) whatever it is.
- `aio::use_css!("assets/style.css")`: the page's CSS by convention, what
  the template writes: what `[ui]` in the app's `aio.toml` asks for
  (below), then the files, in the scheme `[ui] scheme` names. Under
  `theme = "auto"` the look is there while the files hold no rule (a
  comment is none), and steps aside once they do, as you save under
  `ax dev`.
- `aio::theme!()`: what `[ui]` asks for, read as it builds:
  `theme::sheet(&ui, id, true)`, for a page whose own stylesheets follow
  (`auto` is `tokens` here). For the longer form,
  `aio::use_css!(scheme, &aio::theme!(); "assets/style.css")`, when the
  app picks the scheme or adds sheets made in code.
- `aio::kit::theme::sheet(&cfg.ui, &cfg.app.id, ships_css)`: the same
  from any `[ui]`, `[ui] neutral = "soft"` included (aio's `"neutral":
  "soft"`).
- `aio::kit::theme_css(hue)`: the tokens and the kit's controls alone
  (`theme = "tokens"`). Only the kit's classes (`.aio-*`) are styled.
- `aio::kit::theme::LOOK`: the look of plain elements and the layout
  classes ([below](#what-the-look-styles)), for a page that builds its
  CSS itself (`theme_css(hue) + LOOK` is `theme = "full"`).

## `[ui]` in `aio.toml`

```toml
[app]
id = "notes"

[ui]
theme = "auto"   # tokens | auto | full | none
hue = 210        # the accent's hue in degrees; unset: hashed from the id
layout = true    # .container as a centred page, and .card .row .stack .grid
```

| `theme` | The page gets |
|---|---|
| `tokens` | the tokens and the kit's controls; plain elements look as the browser draws them |
| `auto` (default, the template's) | the whole look while the app ships no rule of its own (`aio::use_css!("assets/style.css")` looks at the files; `theme::sheet`'s `ships_css`; `aio::theme!()` is for a page that does), then `tokens`: your stylesheet owns every plain element |
| `full` | the whole look, the app's stylesheet over it |
| `none` | no aio CSS at all, not even its base rules: the app brings every rule, and the kit is bare |

`layout = false` keeps how elements look and drops the page layout:
the `.container` page shell and the classes `.card`, `.stack`, `.row`,
`.grid`, `.muted`, `.badge`.

## What the look styles

With `[ui] theme = "full"` (or `auto`, the template's, while the app ships
no CSS, or `aio::kit::theme::LOOK` on a page that builds its own CSS),
plain semantic HTML is already styled, so the markup an app writes anyway
looks finished:

- type: headings, paragraphs, links, lists, `blockquote`, `hr`, `code`,
  `pre`, `kbd`;
- controls: `button` (quiet by default: a border, a soft shadow, its
  label centred, as a button's is; `class: "primary"` and a
  `type="submit"` button take the accent, `ghost` and `danger` the other
  two; a list row made of a button takes `class: "aio-plain"`), `input`,
  `select`, `textarea`, checkboxes and radios, `label`, `fieldset`,
  `legend`, `progress`;
- data: `table` (rows light up under the pointer), `img`, `video`,
  `canvas`, `svg` (never wider than their box), `dialog`, `details`;
- the page, opt in: `class="container"` on `<main>` (or any box) makes it
  a centred page `--aio-page` (72rem) wide, padded; on a `<header>` or
  `<footer>`, a full-bleed bar whose content lines up with it. Without the
  class, `<main>` and the bars are the app's to lay out (a sidebar grid, a
  canvas, a map).

| Class | Does |
|---|---|
| `.container` | the page shell: a centred, padded column; on a `header`/`footer`, a full-bleed bar lined up with it |
| `.card` | surface, border, radius, soft shadow |
| `.stack` | a column with a gap |
| `.row` | a wrapping row, centred, with a gap |
| `.grid` | a responsive grid (columns of at least 15rem) |
| `.muted` | the quiet ink |
| `.badge` | a small accent pill |
| `.aio-plain` | a button with no look (a sidebar entry, a list row): no padding, border, shadow or centring, the text's own font and colour; any rule of the app's wins over it. In every mode but `none` |

Every rule sits in `@layer aio` and most are written with `:where(..)`,
so any rule of the app's wins over it, even a bare `button { .. }`. Each is
written in logical properties (`margin-inline`, `text-align: start`), so
`[app] dir = "rtl"` mirrors the whole look.

The look also answers three settings a person makes on their device:

| Setting | The look |
|---|---|
| a coarse pointer (a phone) | buttons and fields at least 44 px tall |
| `prefers-contrast: more` | borders and quiet ink become the text colour, no shadows (in `tokens` mode too), thicker focus rings and borders |
| `forced-colors: active` (Windows high contrast) | borders where backgrounds separated, the focus ring in the system's highlight |
| `prefers-reduced-motion` | no transitions |

| You want | Do |
|---|---|
| a finished look, no CSS to write | nothing: `theme = "auto"` |
| your own design, the kit's controls in your colours | write rules in `assets/style.css`; `auto` steps down to `tokens` |
| no aio CSS at all | `theme = "none"` |
| aio's look, frozen, to build on | `ax theme adopt` |
| aio's look, following aio-rs as it changes, with your CSS over it | `theme = "full"` |

## Tokens

The tokens are custom properties on `:root`; set one in your own CSS to
change everything made from it.

| Token | Is | Default |
|---|---|---|
| `--aio-hue` | the hue every colour is made from | from the app's id, or `[ui] hue` |
| `--aio-accent`, `--aio-on-accent` | the accent fill, the text on it | solved from the hue |
| `--aio-accent-ink` | the accent as text (a link, an active tab), readable on every background | solved, 4.6:1 |
| `--aio-bg`, `--aio-surface`, `--aio-surface-2`, `--aio-tint` | the page, a card, a raised part, an accent-tinted surface | near white / near black, a touch of the hue |
| `--aio-text`, `--aio-muted`, `--aio-border` | ink, quiet ink, lines | |
| `--aio-ring` | the focus ring (a `box-shadow`) | 3 px of the accent |
| `--aio-ok`, `--aio-warn`, `--aio-danger`, `--aio-on-danger` | status colours; the ink on danger is solved from the fill | green, amber, red |
| `--aio-series-1` … `--aio-series-8` | a chart's series, in order, set by the kit's sheet ([drawing](drawing.md)) | blue, orange, aqua, yellow, magenta, green, violet, red; checked for colour-blind eyes, light and dark |
| `--aio-s-1` … `--aio-s-6` | spacing | .25, .5, .75, 1, 1.5, 2.5 rem |
| `--aio-r-1` … `--aio-r-4` | radii | 6, 10, 14, 20 px |
| `--aio-page` | `.container`'s width | 72rem |
| `--aio-font`, `--aio-mono` | type | the system's UI and mono fonts |
| `--aio-shadow-1`, `--aio-shadow-2` | a hairline shadow, a raised one | tinted by the hue |

The dark side of every colour token is in the same sheet, under
`prefers-color-scheme: dark` (which `use_css!`'s `dark` turns on or off:
below).

### The kit's own tokens

The kit's controls read `--aio-ui-*` tokens, each defaulting to the
theme's, so a theme-wide change reaches them and a kit-only one reaches
nothing else:

| Kit token | Defaults to | Colours |
|---|---|---|
| `--aio-ui-accent` | `--aio-accent` | a primary fill, a focus ring |
| `--aio-ui-on-accent` | `--aio-on-accent` | the ink on that fill |
| `--aio-ui-accent-ink` | `--aio-accent-ink` | the accent as text (an active tab, a Markdown link) |
| `--aio-ui-ink`, `--aio-ui-ink-soft` | `--aio-text`, `--aio-muted` | text, quiet text |
| `--aio-ui-bg` | `--aio-surface` | a field's background |
| `--aio-ui-surface` | `--aio-surface-2` | a secondary button |
| `--aio-ui-line` | `--aio-border` | borders |
| `--aio-ui-danger`, `--aio-ui-on-danger` | `--aio-danger`, `--aio-on-danger` | a destructive action |
| `--aio-ui-ok`, `--aio-ui-warn` | `--aio-ok`, `--aio-warn` | a success or warning mark (an alert's, a toast's, the connection pill's) |
| `--aio-ui-radius` | `--aio-r-2` | corners |
| `--aio-ui-font` | `--aio-font` | the controls' typeface |

```css
/* assets/style.css: an unlayered rule beats the theme without !important */
:root {
  --aio-accent: #7c3aed;     /* a rebrand sets the fill… */
  --aio-accent-ink: #6d28d9; /* …and the accent as text, readable on the page */
  --aio-ui-radius: 12px;     /* the kit's corners only */
}
.toolbar { display: flex; gap: var(--aio-s-2); border-bottom: 1px solid var(--aio-border); }
```

The colours are computed in Rust from the hue when the sheet is made, so
setting `--aio-hue` in CSS changes nothing by itself: change the hue with
`[ui] hue` (all colours re-solved), or set the colour tokens you want.

The kit's classes come with the theme: `aio::ui::btn("primary")` is
`aio-btn aio-btn--primary aio-btn--md` (variants `primary`, `secondary`,
`ghost`, `danger`), `aio::ui::input_cls(extra, invalid)` an input's. A
kit control on a page that nothing styles shows as bare HTML, and a dev
build says so once in the log.

## Dark mode

<!-- ask: follow dark mode, or fix light or dark -->

By default the page follows the OS, as it changes (aio's automatic dark
mode): `[ui] scheme = "system"` in `aio.toml`, what `aio::ui::scheme()`
gives the template. The sheets stay as written, so every
`@media (prefers-color-scheme: dark)` rule and `light-dark(a, b)` follows
the OS with no render. `scheme = "light"` or `"dark"` fixes one. Code
that draws its own colours (a canvas, a chart) reads
`aio::ui::use_dark()`, a `Memo<bool>` that follows the OS too. A test
turns the OS dark with `ui.set_os_dark(true)` (or mounts dark:
`aio::testing::Mount::default().dark()`).

A `bool` instead of the scheme is the app's own choice: `true` applies
the sheets' dark rules and the dark side of every `light-dark(a, b)`,
`false` the light ones, whatever the OS says (a phone in dark mode never
darkens half of a light app). To offer a choice, keep it in a cell and
pass it:

```rust
use aio::ui::prelude::*;

#[aio::cell(persist, id = "look")]
pub struct Look {
    pub dark: bool,
}

#[aio::methods]
impl Look {
    pub fn set_dark(&mut self, dark: bool) {
        self.dark = dark;
    }
}

aio::client!(Look, look);

#[component]
fn App() -> View {
    use_live();
    let dark = part(|l| &l.dark);
    let theme = aio::kit::theme_css(aio::kit::theme::hue("notes"));
    rsx! {
        style { {aio::ui::page_css(&[&theme, aio::kit::theme::LOOK, "body { font-size: 15px }"], dark.get())} }
        aio::kit::Switch { checked: dark.get(), label: "Dark", "data-t": "dark",
            onchange: move |on| _ = aio::act!(set_dark(on)) }
        p { "data-t": "text", "Notes" }
    }
}

# fn main() {
let mut ui = aio::testing::TestUi::new(App);
let light = ui.style("text", "color");
ui.click("dark");
assert!(ui.checked("dark"));
assert_ne!(ui.style("text", "color"), light, "the app's switch, not the OS, turned the text light");
# }
```

How it works: `aio::ui::page_css` (and `use_css!`) rewrite the sheets
for the app's choice: each `@media (prefers-color-scheme: dark)` becomes
`@media all` when `dark`, `@media not all` when not, and each
`light-dark(a, b)` its side; token rules on `:root` also apply to a
`[data-theme]` element. So an app's own dark rules, written the usual
way, follow the app's switch too, and a dark OS never darkens half of a
light app.

On Android, `[build.android] color_scheme = "light" | "dark"` fixes the
system bars and WebView whatever the phone's setting (unset: the
phone's). `aio_shell::Window { background: Some(["#fff", "#111"]), .. }`
is what shows before the first paint.

## Checking contrast

Every `TestUi` mount audits the page as aio's dev build did: text whose
colour over its backdrop is under WCAG AA (4.5:1, 3:1 for large text) is
said in the test's output. A dev build (`ax dev`) audits the running page
too, once it has held still for a second after a change (every 10 s on
a page that changes every frame, in its idle time), each finding said once in the log as a
`ui` warning (the app's log; `ax dev`'s output under `--web`).
`TestUi::contrast()` returns the findings, to fail on them:

```rust
use aio::ui::prelude::*;

#[component]
fn App() -> View {
    rsx! {
        p { style: "color: #111; background: #fff", "Readable" }
        p { style: "color: #ccc; background: #fff", "Faint" }
        // A backdrop the audit can't see (text over a video): skipped.
        div { "data-aio-contrast": "skip",
            p { style: "color: #eee; background: #fff", "Over the video" }
        }
    }
}

# fn main() {
let ui = aio::testing::TestUi::new(App);
let bad = ui.contrast();
assert_eq!(bad.len(), 1, "{bad:?}");
assert!(bad[0].contains("Faint") && bad[0].contains("needs 4.5:1"));
# }
```

A backdrop with an image can't be judged and is skipped. Only the exact
value `"skip"` counts. `ui.shot()` draws the page as a PNG to look at.

## Your own copy: `ax theme adopt`

`ax theme adopt <app>` writes the theme for the app's hue and `[ui]` into
`assets/aio-theme.css`: from then on the app's own file, in its git
history, edited like any stylesheet, and no aio-rs upgrade moves its
look. It keeps `@layer aio`, so the app's unlayered rules still beat it
without `!important`: override a piece without deleting it. Adopting is
for building on aio's look and keeping it still; `theme = "full"` is the
living version, which moves when aio-rs's look does. Pass it first instead of `theme_css` and `LOOK`:
`aio::use_css!(false; "assets/aio-theme.css", "assets/style.css")`.
`--force` writes over an adopted file.

## A CSS toolchain: `[build] css`

<!-- ask: use Tailwind or Sass -->

```toml
[app]
id = "notes"

[build]
css = "tailwindcss -i src/app.css -o assets/style.css"
```

The command (split on spaces, or an argv list; never through a shell)
runs in the app's folder before every build ax makes (`ax start`,
`restart`, `watch`, `dev`, `build`, `test`) and on every change under
`ax dev`, so what `include_str!` embeds is fresh. It fails loud: a build
stops on it, `ax dev` says so and keeps the running app. Tailwind, PostCSS
and Sass all fit; point their output at a file `use_css!` names.

### Tailwind and the theme together

The tokens are plain custom properties, so Tailwind v4 reads them:

```css
/* src/app.css */
@import "tailwindcss";

@theme {
  --color-accent: var(--aio-accent);
  --color-surface: var(--aio-surface);
  --color-ink: var(--aio-text);
}
```

Shipping that output as `assets/style.css` makes `theme = "auto"` step
down to `tokens`: the colours and the kit stay, the element look goes, and
Tailwind's own reset takes its place.

### Class names

The page has one stylesheet, so class names are global: prefix your
own by component (`.timeline-track`, not `.track`). Two components that
pick the same name share rules, and the symptom is visual, which no test
sees. Classes starting `aio-` are the kit's.

- **Scoped classes** (aio's `css` tag): `aio::ui::css("color: red;
  &:hover { … }")` is a class named by a hash of its rule (FNV-1a, as
  aio's), so it can't meet another; its rule goes in the page once per
  window, scoped by native nesting (`@keyframes` lifted out), and
  `aio::ui::collect_css()` gives every rule.
- **Two sheets, one class** (aio's `aiol` styles check): `ax lint` warns
  when two top-level `.track { … }` rules of the app's stylesheets set one
  property to two values, naming both places; a selector with more to it
  (`.track:hover`), a rule inside `@media`, custom properties and a
  generated sheet (starting `/*!`) are left alone, and `/* aio-ok(css):
  why */` above the rule says it is meant.

## Right to left

`[app] dir = "rtl"` (or `auto`) sets `<html dir>`; `[app] lang` sets
`<html lang>`; the browser lays the page out from it.
`aio::kit::Direction { rtl: true, .. }` turns a part of the page around
and tells the kit: `Tabs` inside it (or with `rtl: true`) swaps its arrow
keys.

## Gaps against aio

None: aio's scoped classes and its warning for a class two sheets define
differently are both here ([class names](#class-names)).

## Common mistakes

- A kit control with no theme on the page: pass `theme_css(..)` (or the
  adopted file) first; the dev log names the control.
- A port whose buttons centre and whose `kbd`s grow boxes: the look is on
  the page (`theme = "full"`, as apps made before 0.7 have it);
  `theme = "auto"` with `aio::use_css!("assets/style.css")`, or
  `"tokens"`, keeps the kit and drops it.
- A list whose rows are buttons (a launcher, search results) showing
  centred, shadowed rows, and `text-align: left` moving nothing: the look's
  button centres its label as a flex box. Give the rows `class:
  "aio-plain"` (no look of a button), or your own rule
  (`justify-content: flex-start; box-shadow: none`): it wins.
- A page that stays light on a dark OS: `use_css!` or `page_css` was given
  `false` (a fixed scheme). Pass `aio::ui::scheme()`, or use
  `aio::use_css!("assets/style.css")`, which follows `[ui] scheme`.
- `!important` to beat the theme: not needed, an unlayered rule wins.
- `[ui] theme = "none"` and the kit: the controls are then bare, by design.
- CSS in `once`: stale after an edit (above).
- Setting `--aio-hue` in CSS and expecting new colours: the colours were
  solved from the hue in Rust; use `[ui] hue`.
- A rebrand that sets `--aio-accent` but not `--aio-accent-ink`: links
  and the active tab keep the old colour as text.
- A generic class name (`.title`, `.row` of your own): it meets the look's
  `.row` or another component's rule.

## API

`cargo doc -p aio-rs --no-deps --all-features --open`: `aio::use_css!`,
`aio::ui::page_css`, `aio::ui::btn`, `aio::kit::theme`,
`aio::kit::theme_css`, `aio::kit::theme::LOOK`, `aio::config::Ui`.
