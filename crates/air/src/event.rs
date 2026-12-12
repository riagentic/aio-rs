//! Events from the page and air's own payload types, W3C-shaped with the
//! names and methods the views were written against (`e.key()`,
//! `e.modifiers()`, `e.value()`, `e.client_coordinates()`, …). The page
//! sends one frame per event (`page.js`, [`Raw::encode`]): the nodes that
//! listen for it, innermost first, and what it carries. Handlers run in
//! Rust in that order, so it bubbles as in the DOM until one calls
//! [`Event::stop_propagation`].
use std::cell::Cell;
use std::rc::Rc;
use std::str::FromStr;

pub use keyboard_types::{Code, Key, Location, Modifiers};

/// What every event carries, as the page sends it (pure codec).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Raw {
    /// The listening nodes it reached, innermost first.
    pub ids: Vec<u64>,
    pub name: String,
    pub key: String,
    pub code: String,
    pub location: u8,
    pub shift: bool,
    pub ctrl: bool,
    pub alt: bool,
    pub meta: bool,
    pub repeat: bool,
    pub composing: bool,
    pub checked: bool,
    /// The target takes typing: a text `input`, a `textarea`, a `select`,
    /// an editable element (`contenteditable`).
    pub field: bool,
    /// The key presses the focused control: Space or Enter on a button, a
    /// link, a checkbox or radio, a `summary`, or an element in such a role.
    pub presses: bool,
    /// `MouseEvent.button`; `None`: not a mouse event.
    pub button: Option<u8>,
    pub buttons: u16,
    /// client, page, offset (element), screen: x, y each.
    pub points: [f64; 8],
    /// deltaX, deltaY, deltaZ, and `deltaMode`.
    pub delta: [f64; 3],
    pub delta_mode: u8,
    pub value: String,
    /// The target's scrollTop, scrollLeft, scrollWidth, scrollHeight, clientWidth, clientHeight.
    pub scroll: [f64; 6],
    pub pointer_id: i32,
    pub pointer_type: String,
    pub primary: bool,
    /// A form's fields (`submit`), name and value.
    pub values: Vec<(String, String)>,
    /// The picked files: a file input's (`input`, `change`), a form's
    /// (`submit`), in order.
    pub files: Vec<FileData>,
}

struct W(Vec<u8>);

impl W {
    fn u8(&mut self, v: u8) {
        self.0.push(v)
    }
    fn u16(&mut self, v: u16) {
        self.0.extend_from_slice(&v.to_le_bytes())
    }
    fn u32(&mut self, v: u32) {
        self.0.extend_from_slice(&v.to_le_bytes())
    }
    fn f64(&mut self, v: f64) {
        self.0.extend_from_slice(&v.to_le_bytes())
    }
    fn str(&mut self, s: &str) {
        self.bytes(s.as_bytes())
    }
    fn bytes(&mut self, b: &[u8]) {
        self.u32(b.len() as u32);
        self.0.extend_from_slice(b)
    }
}

pub(crate) struct R<'a> {
    pub(crate) b: &'a [u8],
    pub(crate) p: usize,
}

impl R<'_> {
    pub(crate) fn take(&mut self, n: usize) -> Option<&[u8]> {
        let s = self.b.get(self.p..self.p.checked_add(n)?)?;
        self.p += n;
        Some(s)
    }
    pub(crate) fn u8(&mut self) -> Option<u8> {
        Some(self.take(1)?[0])
    }
    fn u16(&mut self) -> Option<u16> {
        Some(u16::from_le_bytes(self.take(2)?.try_into().ok()?))
    }
    pub(crate) fn u32(&mut self) -> Option<u32> {
        Some(u32::from_le_bytes(self.take(4)?.try_into().ok()?))
    }
    pub(crate) fn f64(&mut self) -> Option<f64> {
        Some(f64::from_le_bytes(self.take(8)?.try_into().ok()?))
    }
    pub(crate) fn str(&mut self) -> Option<String> {
        String::from_utf8(self.bytes()?.to_vec()).ok()
    }
    pub(crate) fn bytes(&mut self) -> Option<&[u8]> {
        let n = self.u32()? as usize;
        self.take(n)
    }
}

/// The frame kinds the page sends.
pub(crate) const EVENT: u8 = 1;
pub(crate) const EVAL: u8 = 2;
/// An event the page waits on (a key: `page.js` holds the frame it would
/// draw next until the key's edits are in): taken as an event, and the host
/// sends [`ANSWERED`] after the flush that follows it.
pub const ASKED: u8 = 3;
/// The frame that ends the answer to an [`ASKED`] event: one byte, no edit.
pub const ANSWERED: [u8; 1] = [0];
/// [`ANSWERED`] for an event whose handler prevented its default
/// ([`Root::default_prevented`](crate::Root::default_prevented)): the page
/// prevents it.
pub const PREVENTED: [u8; 2] = [0, 1];

impl Raw {
    /// The frame the page sends (`page.js` writes the same).
    pub fn encode(&self) -> Vec<u8> {
        let mut w = W(vec![EVENT]);
        w.u16(self.ids.len() as u16);
        self.ids.iter().for_each(|i| w.f64(*i as f64));
        w.str(&self.name);
        w.str(&self.key);
        w.str(&self.code);
        w.u8(self.location);
        let flags =
            [self.shift, self.ctrl, self.alt, self.meta, self.repeat, self.composing, self.checked, self.primary];
        let flags = flags.iter().chain([&self.field, &self.presses]).enumerate();
        w.u16(flags.fold(0, |f, (i, b)| f | (*b as u16) << i));
        w.u8(self.button.unwrap_or(255));
        w.u16(self.buttons);
        self.points.iter().chain(&self.delta).for_each(|v| w.f64(*v));
        w.u8(self.delta_mode);
        w.str(&self.value);
        self.scroll.iter().for_each(|v| w.f64(*v));
        w.u32(self.pointer_id as u32);
        w.str(&self.pointer_type);
        w.u16(self.values.len() as u16);
        for (k, v) in &self.values {
            w.str(k);
            w.str(v);
        }
        w.u16(self.files.len() as u16);
        for f in &self.files {
            w.str(&f.field);
            w.str(&f.name);
            w.str(&f.content_type);
            w.f64(f.last_modified as f64);
            w.bytes(&f.bytes);
        }
        w.0
    }

    /// An event frame, or `None` if malformed.
    pub fn decode(b: &[u8]) -> Option<Raw> {
        let mut r = R { b, p: 0 };
        if !matches!(r.u8()?, EVENT | ASKED) {
            return None;
        }
        let n = r.u16()?;
        let ids = (0..n).map(|_| r.f64().map(|i| i as u64)).collect::<Option<Vec<_>>>()?;
        let (name, key, code) = (r.str()?, r.str()?, r.str()?);
        let location = r.u8()?;
        let f = r.u16()?;
        let bit = |i: u8| f & (1 << i) != 0;
        let button = Some(r.u8()?).filter(|b| *b != 255);
        let buttons = r.u16()?;
        let mut points = [0.0; 8];
        for p in &mut points {
            *p = r.f64()?;
        }
        let mut delta = [0.0; 3];
        for d in &mut delta {
            *d = r.f64()?;
        }
        let delta_mode = r.u8()?;
        let value = r.str()?;
        let mut scroll = [0.0; 6];
        for s in &mut scroll {
            *s = r.f64()?;
        }
        let pointer_id = r.u32()? as i32;
        let pointer_type = r.str()?;
        let n = r.u16()?;
        let values = (0..n).map(|_| Some((r.str()?, r.str()?))).collect::<Option<Vec<_>>>()?;
        let n = r.u16()?;
        let files = (0..n)
            .map(|_| {
                let (field, name, content_type, last_modified) = (r.str()?, r.str()?, r.str()?, r.f64()? as u64);
                Some(FileData { field, name, content_type, last_modified, bytes: r.bytes()?.into() })
            })
            .collect::<Option<Vec<_>>>()?;
        (r.p == b.len()).then_some(Raw {
            ids,
            name,
            key,
            code,
            location,
            shift: bit(0),
            ctrl: bit(1),
            alt: bit(2),
            meta: bit(3),
            repeat: bit(4),
            composing: bit(5),
            checked: bit(6),
            primary: bit(7),
            field: bit(8),
            presses: bit(9),
            button,
            buttons,
            points,
            delta,
            delta_mode,
            value,
            scroll,
            pointer_id,
            pointer_type,
            values,
            files,
        })
    }

    fn modifiers(&self) -> Modifiers {
        let mut m = Modifiers::empty();
        for (on, b) in [
            (self.shift, Modifiers::SHIFT),
            (self.ctrl, Modifiers::CONTROL),
            (self.alt, Modifiers::ALT),
            (self.meta, Modifiers::META),
        ] {
            m.set(b, on);
        }
        m
    }
}

/// An event a handler gets: its data (`Deref`: `e.key()`), and what it
/// tells the page and the handlers above.
pub struct Event<T> {
    data: Rc<T>,
    flow: Rc<Flow>,
}

/// Where an event stands: stopped (no handler above runs), its default prevented.
#[doc(hidden)]
#[derive(Default)]
pub struct Flow {
    pub(crate) stopped: Cell<bool>,
    pub(crate) prevented: Cell<bool>,
    /// The page sent it and no longer waits for its answer: a
    /// `prevent_default()` now reaches no one (a dev build says so).
    pub(crate) late: Cell<bool>,
}

impl<T> Clone for Event<T> {
    fn clone(&self) -> Self {
        Self { data: self.data.clone(), flow: self.flow.clone() }
    }
}

impl<T> std::ops::Deref for Event<T> {
    type Target = T;
    fn deref(&self) -> &T {
        &self.data
    }
}

impl<T: std::fmt::Debug> std::fmt::Debug for Event<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.data.fmt(f)
    }
}

impl<T> Event<T> {
    pub fn new(data: T) -> Self {
        Self { data: Rc::new(data), flow: Rc::default() }
    }

    pub(crate) fn with_flow(data: T, flow: Rc<Flow>) -> Self {
        Self { data: Rc::new(data), flow }
    }

    pub fn data(&self) -> Rc<T> {
        self.data.clone()
    }

    /// The handlers on the nodes above don't get it.
    pub fn stop_propagation(&self) {
        self.flow.stopped.set(true)
    }

    /// The page doesn't do what it does of itself for this event. It works
    /// where the page waits for the views' answer: a `keydown` in a
    /// desktop window (answered within 50 ms), and every event in a web
    /// build (the handler runs inside the page's event), in the handler's
    /// own run (not after an `await`). Elsewhere the page has moved on
    /// when the views hear the event: name what it must not do on the
    /// element, `"data-aio-prevent": "ArrowUp Tab wheel"`, which also
    /// holds for a key answered late. A dev build says so once per call
    /// that came too late. A handled `submit` never navigates, and a link
    /// whose click a handler on it (or in it) hears never follows it.
    /// Recorded for [`default_prevented`](Self::default_prevented).
    #[track_caller]
    pub fn prevent_default(&self) {
        self.flow.prevented.set(true);
        if cfg!(feature = "dev") && self.flow.late.get() {
            too_late(std::panic::Location::caller());
        }
    }

    pub fn default_prevented(&self) -> bool {
        self.flow.prevented.get()
    }

    /// Not [`prevent_default`](Self::prevent_default)ed (aio-rs 0.1's name).
    pub fn default_action_enabled(&self) -> bool {
        !self.default_prevented()
    }

    /// The same event, its data mapped.
    pub fn map<U>(&self, f: impl FnOnce(&T) -> U) -> Event<U> {
        Event { data: Rc::new(f(&self.data)), flow: self.flow.clone() }
    }
}

/// A `prevent_default()` the page can't hear, said once per call site.
fn too_late(at: &std::panic::Location<'_>) {
    thread_local!(static SAID: std::cell::RefCell<Vec<(String, u32)>> = const { std::cell::RefCell::new(vec![]) });
    let key = (at.file().to_owned(), at.line());
    if SAID.with_borrow(|s| s.contains(&key)) {
        return;
    }
    SAID.with_borrow_mut(|s| s.push(key));
    crate::warn(
        "ui:prevent-default",
        &format!(
            "`prevent_default()` at {at} did nothing: the page had moved on when the view heard the event (only a \
             desktop window's `keydown`, and a web build's events, wait for the handler's own run). Name what the \
             page must not do on the element instead: `\"data-aio-prevent\": \"ArrowUp Tab wheel\"` (said once \
             per call)"
        ),
    );
}

/// A payload made from what the page sent.
pub trait FromRaw: Sized + 'static {
    fn from_raw(r: &Raw) -> Self;
}

/// Points in the window, the page, the element, the screen (CSS px).
pub mod geometry {
    macro_rules! point {
        ($($n:ident),*) => {$(
            #[derive(Clone, Copy, Debug, Default, PartialEq)]
            pub struct $n {
                pub x: f64,
                pub y: f64,
            }
            impl $n {
                pub fn new(x: f64, y: f64) -> Self {
                    Self { x, y }
                }
            }
        )*};
    }
    point!(ClientPoint, PagePoint, ElementPoint, ScreenPoint);

    /// How far a wheel turned, in its unit.
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub enum WheelDelta {
        Pixels(Vector),
        Lines(Vector),
        Pages(Vector),
    }

    #[derive(Clone, Copy, Debug, Default, PartialEq)]
    pub struct Vector {
        pub x: f64,
        pub y: f64,
        pub z: f64,
    }

    impl WheelDelta {
        /// The amounts, whatever the unit.
        pub fn strip_units(&self) -> Vector {
            match self {
                Self::Pixels(v) | Self::Lines(v) | Self::Pages(v) => *v,
            }
        }
    }

    /// A size in CSS px.
    #[derive(Clone, Copy, Debug, Default, PartialEq)]
    pub struct PixelsSize {
        pub width: f64,
        pub height: f64,
    }

    impl PixelsSize {
        pub fn new(width: f64, height: f64) -> Self {
            Self { width, height }
        }
    }

    /// A point in CSS px.
    pub type PixelsPoint = ClientPoint;

    /// An offset in CSS px (`MountedData::scroll`).
    #[derive(Clone, Copy, Debug, Default, PartialEq)]
    pub struct PixelsVector2D {
        pub x: f64,
        pub y: f64,
    }

    impl PixelsVector2D {
        pub fn new(x: f64, y: f64) -> Self {
            Self { x, y }
        }
    }

    /// An element's box (`MountedData::get_client_rect`): its corner and size.
    #[derive(Clone, Copy, Debug, Default, PartialEq)]
    pub struct Rect {
        pub origin: PixelsPoint,
        pub size: PixelsSize,
    }

    impl Rect {
        pub fn new(origin: PixelsPoint, size: PixelsSize) -> Self {
            Self { origin, size }
        }
        pub fn width(&self) -> f64 {
            self.size.width
        }
        pub fn height(&self) -> f64 {
            self.size.height
        }
        pub fn min_x(&self) -> f64 {
            self.origin.x
        }
        pub fn min_y(&self) -> f64 {
            self.origin.y
        }
        pub fn max_x(&self) -> f64 {
            self.origin.x + self.size.width
        }
        pub fn max_y(&self) -> f64 {
            self.origin.y + self.size.height
        }
    }
}

/// How a scroll moves.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ScrollBehavior {
    #[default]
    Instant,
    Smooth,
}
use geometry::*;

/// A mouse button (`MouseEvent.button`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MouseButton {
    Primary,
    Auxiliary,
    Secondary,
    Fourth,
    Fifth,
    Unknown,
}

impl MouseButton {
    fn from_button(b: u8) -> Self {
        match b {
            0 => Self::Primary,
            1 => Self::Auxiliary,
            2 => Self::Secondary,
            3 => Self::Fourth,
            4 => Self::Fifth,
            _ => Self::Unknown,
        }
    }

    fn bit(self) -> u16 {
        match self {
            Self::Primary => 1,
            Self::Secondary => 2,
            Self::Auxiliary => 4,
            Self::Fourth => 8,
            Self::Fifth => 16,
            Self::Unknown => 0,
        }
    }
}

/// The buttons held (`MouseEvent.buttons`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MouseButtons(u16);

impl MouseButtons {
    pub fn contains(&self, b: MouseButton) -> bool {
        b.bit() != 0 && self.0 & b.bit() != 0
    }
    pub fn is_empty(&self) -> bool {
        self.0 == 0
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct KeyboardData {
    key: String,
    code: String,
    location: u8,
    modifiers: Modifiers,
    repeat: bool,
    composing: bool,
    field: bool,
    presses: bool,
}

impl KeyboardData {
    /// A key press as the views get one (`key_event`).
    pub fn new(key: Key, code: Code, location: Location, modifiers: Modifiers, repeat: bool) -> Self {
        let location = match location {
            Location::Standard => 0,
            Location::Left => 1,
            Location::Right => 2,
            Location::Numpad => 3,
        };
        Self {
            key: key.to_string(),
            code: code.to_string(),
            location,
            modifiers,
            repeat,
            composing: false,
            field: false,
            presses: false,
        }
    }
    pub fn key(&self) -> Key {
        Key::from_str(&self.key).unwrap_or(Key::Unidentified)
    }
    pub fn code(&self) -> Code {
        Code::from_str(&self.code).unwrap_or(Code::Unidentified)
    }
    pub fn location(&self) -> Location {
        match self.location {
            1 => Location::Left,
            2 => Location::Right,
            3 => Location::Numpad,
            _ => Location::Standard,
        }
    }
    pub fn modifiers(&self) -> Modifiers {
        self.modifiers
    }
    pub fn is_auto_repeating(&self) -> bool {
        self.repeat
    }
    pub fn is_composing(&self) -> bool {
        self.composing
    }
    /// Pressed in a field that takes typing: a text `input` (not a
    /// checkbox, radio, button, range, color or file one), a `textarea`, a
    /// `select`, a `contenteditable` element.
    pub fn in_field(&self) -> bool {
        self.field
    }
    /// Presses the focused control, which acts on it itself (the browser,
    /// or its role's handler): Space or Enter on a button, a link, a
    /// checkbox or radio, a `summary`, or an element whose role is
    /// `button`, `switch`, `checkbox`, `menuitem`, `tab` or `link`.
    pub fn presses_control(&self) -> bool {
        self.presses
    }
}

impl FromRaw for KeyboardData {
    fn from_raw(r: &Raw) -> Self {
        Self {
            key: r.key.clone(),
            code: r.code.clone(),
            location: r.location,
            modifiers: r.modifiers(),
            repeat: r.repeat,
            composing: r.composing,
            field: r.field,
            presses: r.presses,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct MouseData {
    points: [f64; 8],
    button: Option<u8>,
    buttons: u16,
    modifiers: Modifiers,
}

impl MouseData {
    pub fn client_coordinates(&self) -> ClientPoint {
        ClientPoint::new(self.points[0], self.points[1])
    }
    pub fn page_coordinates(&self) -> PagePoint {
        PagePoint::new(self.points[2], self.points[3])
    }
    pub fn element_coordinates(&self) -> ElementPoint {
        ElementPoint::new(self.points[4], self.points[5])
    }
    pub fn screen_coordinates(&self) -> ScreenPoint {
        ScreenPoint::new(self.points[6], self.points[7])
    }
    /// The button that made this event.
    pub fn trigger_button(&self) -> Option<MouseButton> {
        self.button.map(MouseButton::from_button)
    }
    pub fn held_buttons(&self) -> MouseButtons {
        MouseButtons(self.buttons)
    }
    pub fn modifiers(&self) -> Modifiers {
        self.modifiers
    }
}

impl FromRaw for MouseData {
    fn from_raw(r: &Raw) -> Self {
        Self { points: r.points, button: r.button, buttons: r.buttons, modifiers: r.modifiers() }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct PointerData {
    mouse: MouseData,
    pointer_id: i32,
    pointer_type: String,
    primary: bool,
}

impl std::ops::Deref for PointerData {
    type Target = MouseData;
    fn deref(&self) -> &MouseData {
        &self.mouse
    }
}

impl PointerData {
    pub fn pointer_id(&self) -> i32 {
        self.pointer_id
    }
    pub fn pointer_type(&self) -> String {
        self.pointer_type.clone()
    }
    pub fn is_primary(&self) -> bool {
        self.primary
    }
}

impl FromRaw for PointerData {
    fn from_raw(r: &Raw) -> Self {
        Self {
            mouse: MouseData::from_raw(r),
            pointer_id: r.pointer_id,
            pointer_type: r.pointer_type.clone(),
            primary: r.primary,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct WheelData {
    mouse: MouseData,
    delta: [f64; 3],
    mode: u8,
}

impl std::ops::Deref for WheelData {
    type Target = MouseData;
    fn deref(&self) -> &MouseData {
        &self.mouse
    }
}

impl WheelData {
    pub fn delta(&self) -> WheelDelta {
        let v = Vector { x: self.delta[0], y: self.delta[1], z: self.delta[2] };
        match self.mode {
            1 => WheelDelta::Lines(v),
            2 => WheelDelta::Pages(v),
            _ => WheelDelta::Pixels(v),
        }
    }
}

impl FromRaw for WheelData {
    fn from_raw(r: &Raw) -> Self {
        Self { mouse: MouseData::from_raw(r), delta: r.delta, mode: r.delta_mode }
    }
}

/// A drag's event: the mouse's, and the text it carries
/// (`dataTransfer`'s `text/plain`, read by the page as the event fires).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DragData {
    mouse: MouseData,
    text: String,
}

impl std::ops::Deref for DragData {
    type Target = MouseData;
    fn deref(&self) -> &MouseData {
        &self.mouse
    }
}

impl DragData {
    /// What the drag carries.
    pub fn data_transfer(&self) -> DataTransfer {
        DataTransfer { text: self.text.clone() }
    }
}

impl FromRaw for DragData {
    fn from_raw(r: &Raw) -> Self {
        Self { mouse: MouseData::from_raw(r), text: r.value.clone() }
    }
}

/// A drag's data, as the page read it: its `text/plain` (the page puts an
/// element's `data-drag` there as its drag starts).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DataTransfer {
    text: String,
}

impl DataTransfer {
    /// The `text/plain` item, if any.
    pub fn get_as_text(&self) -> Option<String> {
        Some(self.text.clone()).filter(|t| !t.is_empty())
    }
}

/// A field's or a form's event (`input`, `change`, `submit`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FormData {
    value: String,
    checked: bool,
    values: Vec<(String, String)>,
    files: Vec<FileData>,
}

/// A picked file, its contents read by the page (0.1's `FileData`, the same methods).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FileData {
    pub(crate) field: String,
    pub(crate) name: String,
    pub(crate) content_type: String,
    pub(crate) last_modified: u64,
    pub(crate) bytes: std::sync::Arc<[u8]>,
}

impl FileData {
    /// The form field it came from (`submit`); a file input's own event: "".
    pub fn field(&self) -> String {
        self.field.clone()
    }
    pub fn name(&self) -> String {
        self.name.clone()
    }
    pub fn size(&self) -> u64 {
        self.bytes.len() as u64
    }
    /// Its MIME type as the browser guessed it from the name.
    pub fn content_type(&self) -> Option<String> {
        Some(self.content_type.clone()).filter(|t| !t.is_empty())
    }
    /// When it was last changed, in ms since the Unix epoch.
    pub fn last_modified(&self) -> u64 {
        self.last_modified
    }
    /// Its contents (already here: the page read them before it sent the event).
    pub async fn read_bytes(&self) -> std::io::Result<Vec<u8>> {
        Ok(self.bytes.to_vec())
    }
    /// Its contents as UTF-8 text.
    pub async fn read_string(&self) -> std::io::Result<String> {
        String::from_utf8(self.bytes.to_vec()).map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))
    }
}

impl FormData {
    /// The field's value (a checkbox's: its `value`; see [`checked`](Self::checked)).
    pub fn value(&self) -> String {
        self.value.clone()
    }
    pub fn checked(&self) -> bool {
        self.checked
    }
    /// A submitted form's fields, in order (a name may come more than once).
    pub fn values(&self) -> Vec<(String, String)> {
        self.values.clone()
    }
    /// The picked files: a file input's, or a submitted form's (each with its field).
    pub fn files(&self) -> Vec<FileData> {
        self.files.clone()
    }
}

impl FromRaw for FormData {
    fn from_raw(r: &Raw) -> Self {
        Self { value: r.value.clone(), checked: r.checked, values: r.values.clone(), files: r.files.clone() }
    }
}

/// How far the scrolled element is.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ScrollData {
    s: [f64; 6],
}

impl ScrollData {
    pub fn scroll_top(&self) -> f64 {
        self.s[0]
    }
    pub fn scroll_left(&self) -> f64 {
        self.s[1]
    }
    pub fn scroll_width(&self) -> f64 {
        self.s[2]
    }
    pub fn scroll_height(&self) -> f64 {
        self.s[3]
    }
    pub fn client_width(&self) -> f64 {
        self.s[4]
    }
    pub fn client_height(&self) -> f64 {
        self.s[5]
    }
}

impl FromRaw for ScrollData {
    fn from_raw(r: &Raw) -> Self {
        Self { s: r.scroll }
    }
}

/// An element's new size (`onresize`: the page watches the element).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ResizeData {
    size: geometry::PixelsSize,
}

impl ResizeData {
    /// Its border box.
    pub fn get_border_box_size(&self) -> Result<geometry::PixelsSize, String> {
        Ok(self.size)
    }

    /// Its content box (the border box here: the kit's boxes have none).
    pub fn get_content_box_size(&self) -> Result<geometry::PixelsSize, String> {
        Ok(self.size)
    }
}

impl FromRaw for ResizeData {
    /// The page puts the box in the event's client point.
    fn from_raw(r: &Raw) -> Self {
        Self { size: geometry::PixelsSize::new(r.points[0], r.points[1]) }
    }
}

/// Whether an element came into view or left it (`onvisible`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct VisibleData {
    on: bool,
}

impl VisibleData {
    pub fn is_intersecting(&self) -> Result<bool, String> {
        Ok(self.on)
    }
}

impl FromRaw for VisibleData {
    /// The page puts 1 (in view) or 0 in the event's client x.
    fn from_raw(r: &Raw) -> Self {
        Self { on: r.points[0] != 0.0 }
    }
}

/// An event that carries nothing the views read (focus, clipboard, media…).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PlainData {}

impl FromRaw for PlainData {
    fn from_raw(_: &Raw) -> Self {
        Self {}
    }
}

impl FromRaw for () {
    fn from_raw(_: &Raw) -> Self {}
}

pub type KeyboardEvent = Event<KeyboardData>;
pub type MouseEvent = Event<MouseData>;
pub type PointerEvent = Event<PointerData>;
pub type WheelEvent = Event<WheelData>;
pub type FormEvent = Event<FormData>;
pub type ScrollEvent = Event<ScrollData>;
pub type DragEvent = Event<DragData>;
pub type FocusData = PlainData;
pub type FocusEvent = Event<PlainData>;
pub type ClipboardEvent = Event<PlainData>;
pub type CompositionEvent = Event<PlainData>;
pub type AnimationEvent = Event<PlainData>;
pub type TransitionEvent = Event<PlainData>;
pub type ToggleEvent = Event<PlainData>;
pub type MediaEvent = Event<PlainData>;
pub type ImageEvent = Event<PlainData>;
pub type SelectionEvent = Event<PlainData>;
pub type TouchEvent = Event<PointerData>;
pub type MountedEvent = Event<crate::dom::MountedData>;
pub type ResizeEvent = Event<ResizeData>;
pub type VisibleEvent = Event<VisibleData>;

/// A key press as the views get one, for a key heard elsewhere (a guest
/// page, the host) and handed to the views' handlers.
pub fn key_event(key: Key, modifiers: Modifiers, repeat: bool) -> KeyboardEvent {
    Event::new(KeyboardData::new(key, Code::Unidentified, Location::Standard, modifiers, repeat))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::future::Future;

    #[test]
    fn an_event_frame_reads_back_as_written() {
        let e = Raw {
            ids: vec![42, 7],
            name: "keydown".into(),
            key: "ArrowDown".into(),
            code: "ArrowDown".into(),
            value: "é".into(),
            shift: true,
            checked: true,
            field: true,
            presses: true,
            button: Some(2),
            points: [1.5, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0],
            values: vec![("name".into(), "Ann".into())],
            ..Raw::default()
        };
        let mut asked = e.encode();
        asked[0] = ASKED;
        assert_eq!(Raw::decode(&asked).as_ref(), Some(&e), "a key the page waits on is the same event");
        assert_eq!(Raw::decode(&e.encode()), Some(e));
        assert_eq!(Raw::decode(&[1, 2]), None, "cut short");
        assert_eq!(Raw::decode(&[9]), None, "not an event");
    }

    #[test]
    fn picked_files_travel_whole_and_read_as_0_1_read_them() {
        let f = |field: &str, name: &str, t: &str, b: &[u8]| FileData {
            field: field.into(),
            name: name.into(),
            content_type: t.into(),
            last_modified: 1_700_000_000_123,
            bytes: b.into(),
        };
        let e = Raw {
            name: "submit".into(),
            values: vec![("photo".into(), "a.png".into())],
            files: vec![f("photo", "a.png", "image/png", &[0, 255, 10]), f("", "b", "", b"h\xc3\xa9")],
            ..Raw::default()
        };
        let back = Raw::decode(&e.encode()).expect("decodes");
        assert_eq!(back, e);
        let files = FormData::from_raw(&back).files();
        assert_eq!((files[0].field(), files[0].name(), files[0].size()), ("photo".into(), "a.png".into(), 3));
        assert_eq!((files[0].content_type(), files[1].content_type()), (Some("image/png".into()), None));
        assert_eq!(files[0].last_modified(), 1_700_000_000_123);
        let read = |f: &FileData| {
            let w = std::task::Waker::noop();
            let mut cx = std::task::Context::from_waker(w);
            let s = std::pin::pin!(f.read_string()).poll(&mut cx);
            let b = std::pin::pin!(f.read_bytes()).poll(&mut cx);
            match (s, b) {
                (std::task::Poll::Ready(s), std::task::Poll::Ready(b)) => (s.ok(), b.unwrap()),
                _ => panic!("the contents are already here"),
            }
        };
        assert_eq!(read(&files[1]), (Some("hé".into()), "hé".as_bytes().to_vec()));
        assert_eq!(read(&files[0]).0, None, "not UTF-8");
        let cut = &e.encode()[..e.encode().len() - 1];
        assert_eq!(Raw::decode(cut), None, "a file cut short");
    }

    #[test]
    fn payloads_read_as_the_dom_says() {
        let r = Raw { key: "a".into(), code: "KeyA".into(), ctrl: true, button: Some(0), buttons: 1, ..Raw::default() };
        let k = KeyboardData::from_raw(&r);
        assert_eq!((k.key(), k.code(), k.modifiers()), (Key::Character("a".into()), Code::KeyA, Modifiers::CONTROL));
        let m = MouseData::from_raw(&r);
        assert_eq!(m.trigger_button(), Some(MouseButton::Primary));
        assert!(m.held_buttons().contains(MouseButton::Primary) && !m.held_buttons().contains(MouseButton::Secondary));
        let e = key_event(Key::ArrowDown, Modifiers::SHIFT, true);
        assert_eq!((e.key(), e.modifiers(), e.is_auto_repeating()), (Key::ArrowDown, Modifiers::SHIFT, true));
    }
}
