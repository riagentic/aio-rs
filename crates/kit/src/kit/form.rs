//! Buttons, inputs and the field that labels them (aio's `Button`, `Input`,
//! `Textarea`, `Select`, `Checkbox`, `Field`). A `Field` hands its label,
//! hint, error and `required` to the control inside it by context: the label
//! targets the control (`for`), the control is named, described by the hint or
//! error, `aria-invalid` and `aria-required`. A caller's own attribute wins.
//! Every prop that may change is a [`Prop`]: the control follows it.
use super::{join, use_id};
use aio_core::ui::prelude::*;

/// What a button is for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Variant {
    Primary,
    #[default]
    Secondary,
    Ghost,
    Danger,
}

/// How big a button is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Size {
    Sm,
    #[default]
    Md,
    Lg,
}

impl Variant {
    pub fn key(self) -> &'static str {
        ["primary", "secondary", "ghost", "danger"][self as usize]
    }
}

impl Size {
    pub fn key(self) -> &'static str {
        ["sm", "md", "lg"][self as usize]
    }
}

/// A kit button's classes.
pub(super) fn btn_class(variant: Variant, size: Size, class: &str) -> String {
    join(&format!("aio-btn aio-btn--{} aio-btn--{}", variant.key(), size.key()), class)
}

/// A button: `type="button"` unless said, so it never submits a form by accident.
#[component]
pub fn Button(
    #[props(default)] variant: Prop<Variant>,
    #[props(default)] size: Prop<Size>,
    #[props(default = String::from("button"), into)] r#type: Prop<String>,
    #[props(default)] disabled: Prop<bool>,
    #[props(default, into)] class: Prop<String>,
    onclick: Option<EventHandler<MouseEvent>>,
    /// Its element, to focus it later.
    onmounted: Option<EventHandler<MountedEvent>>,
    #[props(extends = GlobalAttributes)] attributes: Vec<Attribute>,
    children: View,
) -> View {
    let tip = use_tip();
    rsx! {
        button {
            r#type,
            class: btn_class(variant.get(), size.get(), &class.get()),
            "aria-describedby": tip,
            disabled,
            onclick: move |e| if let Some(f) = onclick { f.call(e) },
            onmounted: move |e| if let Some(f) = onmounted { f.call(e) },
            ..attributes,
            {children}
        }
    }
}

/// What a `Field` tells the control inside it.
#[derive(Clone, Copy)]
struct FieldCx {
    said: Memo<Said>,
    /// Whether a control took the label's `for` (the first one does).
    claimed: Signal<bool>,
}

#[derive(Clone, Default, PartialEq)]
struct Said {
    base: String,
    labelled: bool,
    /// The id of the hint or error that describes the control.
    described: Option<String>,
    error: bool,
    required: bool,
}

/// What a control takes from the field around it (read in its holes:
/// each follows the field).
#[derive(Clone, Default)]
pub(super) struct Wiring {
    /// The control's id, if it took the label's `for`.
    pub id: Option<String>,
    cx: Option<FieldCx>,
    tip: Option<String>,
    group: bool,
}

impl Wiring {
    /// The hint's or error's id and the tooltip's, if any.
    pub fn described(&self) -> Option<String> {
        let own = self.cx.and_then(|f| f.said.with(|s| s.described.clone()));
        match (own, self.tip.clone()) {
            (Some(a), Some(b)) => Some(format!("{a} {b}")),
            (a, b) => a.or(b),
        }
    }

    /// The field's label's id, for a group (a group is named by its field).
    pub fn labelledby(&self) -> Option<String> {
        self.cx.filter(|_| self.group).and_then(|f| f.said.with(|s| s.labelled.then(|| format!("{}-label", s.base))))
    }

    /// The field has an error.
    pub fn invalid(&self) -> bool {
        !self.group && self.cx.is_some_and(|f| f.said.with(|s| s.error))
    }

    pub fn required(&self) -> Option<&'static str> {
        (!self.group && self.cx.is_some_and(|f| f.said.with(|s| s.required))).then_some("true")
    }
}

/// The bubble id of the tooltip around a control, if any.
fn use_tip() -> Option<String> {
    try_context::<super::controls::Tip>().map(|t| t.0)
}

/// A control's wiring from the field around it, if any. `named`: it names
/// itself (its own label); `group`: a radio group (named by the field, no
/// `for`, no invalid or required).
pub(super) fn use_field(named: bool, group: bool) -> Wiring {
    let tip = use_tip();
    let cx = try_context::<FieldCx>();
    let mine = once(|| {
        cx.is_some_and(|f| {
            let free = !named && !group && f.said.with_untracked(|s| s.labelled) && !f.claimed.get_untracked();
            if free {
                f.claimed.set(true);
            }
            free
        })
    });
    let id = cx.filter(|_| mine).map(|f| f.said.with_untracked(|s| format!("{}-control", s.base)));
    Wiring { id, cx, tip, group }
}

/// A label and a hint (text, state or any view), and an error that turns
/// the field invalid.
#[component]
pub fn Field(
    label: Option<View>,
    hint: Option<View>,
    #[props(into)] error: Prop<Option<String>>,
    #[props(default)] required: Prop<bool>,
    #[props(default, into)] class: Prop<String>,
    #[props(extends = GlobalAttributes)] attributes: Vec<Attribute>,
    children: View,
) -> View {
    let base = use_id("field");
    let labelled = label.is_some();
    let error = memo(move || error.get().filter(|e| !e.is_empty()));
    let said = {
        let (base, hinted, required) = (base.clone(), hint.is_some(), required);
        memo(move || Said {
            base: base.clone(),
            labelled,
            described: match (error.with(Option::is_some), hinted) {
                (true, _) => Some(format!("{base}-error")),
                (false, true) => Some(format!("{base}-hint")),
                _ => None,
            },
            error: error.with(Option::is_some),
            required: required.get(),
        })
    };
    let cx = provide(|| FieldCx { said, claimed: Signal::new(false) });
    let claimed = cx.claimed;
    rsx! {
        div { class: join("aio-field", &class.get()), ..attributes,
            if labelled {
                label { class: "aio-field__label", id: "{base}-label", r#for: claimed.get().then(|| format!("{base}-control")),
                    {label.clone()}
                    if required.get() {
                        span { class: "aio-field__req", " *" }
                    }
                }
            }
            {children}
            if error.with(Option::is_some) {
                div { class: "aio-field__error", id: "{base}-error", {error.get()} }
            } else if hint.is_some() {
                div { class: "aio-field__hint", id: "{base}-hint", {hint.clone()} }
            }
        }
    }
}

/// An input's classes.
fn input_class(base: &str, invalid: bool, class: &str) -> String {
    join(&format!("{base}{}", if invalid { " aio-input--invalid" } else { "" }), class)
}

/// A range slider (a real `input type="range"`) from `min` (0) to `max`
/// (100) in steps of `step` (1): `oninput` gets the value while it moves,
/// `onchange` when it is let go. The arrow keys, Home, End, Page Up and
/// Page Down move it. Name it with a [`Field`] around it or an
/// `aria-label`; `"aria-valuetext"` says a value that is not a plain
/// number (`"3 of 5"`, `"-6 dB"`).
#[component]
pub fn Slider(
    #[props(default)] value: Prop<f64>,
    #[props(default)] min: Prop<f64>,
    #[props(default = 100.0)] max: Prop<f64>,
    #[props(default = 1.0)] step: Prop<f64>,
    #[props(default)] disabled: Prop<bool>,
    #[props(default, into)] class: Prop<String>,
    oninput: Option<EventHandler<f64>>,
    onchange: Option<EventHandler<f64>>,
    #[props(extends = GlobalAttributes)] mut attributes: Vec<Attribute>,
) -> View {
    let w = use_field(false, false);
    // After `min`, `max` and `step`: the browser fits a value to the range it has then.
    attributes.insert(0, Attribute::live("value", move || value.get().to_string()));
    let said = |f: Option<EventHandler<f64>>| {
        move |e: FormEvent| {
            if let (Some(f), Ok(v)) = (f, e.value().parse::<f64>()) {
                f.call(v)
            }
        }
    };
    rsx! {
        input {
            r#type: "range",
            class: join("aio-slider", &class.get()),
            min: min.get().to_string(),
            max: max.get().to_string(),
            step: step.get().to_string(),
            disabled,
            id: w.id.clone(),
            "aria-describedby": w.described(),
            oninput: said(oninput),
            onchange: said(onchange),
            ..attributes,
        }
    }
}

/// A one-line text input; `oninput` and `onchange` get the value. Only a
/// controlled input (`value` given) has its value set by the view.
#[component]
pub fn Input(
    #[props(into)] value: Prop<Option<String>>,
    /// Wired to a form's field ([`Form::bind`](super::Form::bind)): its
    /// value, edits and blur; its error marks the input invalid.
    bind: Option<super::Bind>,
    #[props(default = String::from("text"), into)] r#type: Prop<String>,
    #[props(into)] placeholder: Prop<Option<String>>,
    #[props(default)] disabled: Prop<bool>,
    #[props(default)] invalid: Prop<bool>,
    #[props(default, into)] class: Prop<String>,
    oninput: Option<EventHandler<String>>,
    onchange: Option<EventHandler<String>>,
    onkeydown: Option<EventHandler<KeyboardEvent>>,
    #[props(extends = GlobalAttributes)] mut attributes: Vec<Attribute>,
) -> View {
    let w = use_field(false, false);
    if let Some(b) = bind.clone() {
        attributes.insert(0, Attribute::live("value", move || b.value()));
    } else if value.is_live() || value.with_untracked(Option::is_some) {
        attributes.insert(0, Attribute::live("value", move || value.get().unwrap_or_default()));
    }
    let bad = {
        let (w, bind) = (w.clone(), bind.clone());
        memo(move || invalid.get() || w.invalid() || bind.as_ref().is_some_and(super::Bind::invalid))
    };
    let (typed, left) = (bind.clone(), bind);
    rsx! {
        input {
            r#type,
            class: input_class("aio-input", bad.get(), &class.get()),
            placeholder,
            disabled,
            id: w.id.clone(),
            "aria-describedby": w.described(),
            "aria-invalid": bad.get().then_some("true"),
            "aria-required": w.required(),
            oninput: move |e| {
                if let Some(b) = &typed {
                    b.input(e.value());
                }
                if let Some(f) = oninput {
                    f.call(e.value())
                }
            },
            onblur: move |_| if let Some(b) = &left { b.blur() },
            onchange: move |e| if let Some(f) = onchange { f.call(e.value()) },
            onkeydown: move |e| if let Some(f) = onkeydown { f.call(e) },
            ..attributes,
        }
    }
}

/// A multi-line text input; `oninput` gets the value.
#[component]
pub fn Textarea(
    #[props(default, into)] value: Prop<String>,
    /// Wired to a form's field, as [`Input`]'s.
    bind: Option<super::Bind>,
    #[props(into)] placeholder: Prop<Option<String>>,
    #[props(default = 3)] rows: Prop<u32>,
    #[props(default)] disabled: Prop<bool>,
    #[props(default)] invalid: Prop<bool>,
    #[props(default, into)] class: Prop<String>,
    oninput: Option<EventHandler<String>>,
    onkeydown: Option<EventHandler<KeyboardEvent>>,
    #[props(extends = GlobalAttributes)] attributes: Vec<Attribute>,
) -> View {
    let w = use_field(false, false);
    let bad = {
        let (w, bind) = (w.clone(), bind.clone());
        memo(move || invalid.get() || w.invalid() || bind.as_ref().is_some_and(super::Bind::invalid))
    };
    let (shown, typed, left) = (bind.clone(), bind.clone(), bind);
    rsx! {
        textarea {
            class: input_class("aio-input aio-textarea", bad.get(), &class.get()),
            value: match &shown { Some(b) => b.value(), None => value.get() },
            placeholder,
            rows,
            disabled,
            id: w.id.clone(),
            "aria-describedby": w.described(),
            "aria-invalid": bad.get().then_some("true"),
            "aria-required": w.required(),
            oninput: move |e| {
                if let Some(b) = &typed {
                    b.input(e.value());
                }
                if let Some(f) = oninput {
                    f.call(e.value())
                }
            },
            onblur: move |_| if let Some(b) = &left { b.blur() },
            onkeydown: move |e| if let Some(f) = onkeydown { f.call(e) },
            ..attributes,
        }
    }
}

/// One choice of a [`Select`] or a [`RadioGroup`](super::RadioGroup).
#[derive(Clone, Debug, PartialEq)]
pub struct Opt {
    pub value: String,
    /// Its text: the option's, a radio's name to a screen reader.
    pub label: String,
    pub disabled: bool,
    /// What a radio shows beside it instead of `label`: any view.
    pub view: Option<View>,
}

impl<S: Into<String>> From<S> for Opt {
    fn from(v: S) -> Self {
        let value = v.into();
        Self { label: value.clone(), value, disabled: false, view: None }
    }
}

impl Opt {
    /// Shown beside its radio instead of its label (aio's `RadioOption.label`
    /// as any view); the label still names it.
    pub fn view(self, v: View) -> Self {
        Self { view: Some(v), ..self }
    }
}

/// A dropdown; `onchange` gets the chosen value.
#[component]
pub fn Select(
    #[props(into)] options: Prop<Vec<Opt>>,
    #[props(default, into)] value: Prop<String>,
    /// Wired to a form's field, as [`Input`]'s.
    bind: Option<super::Bind>,
    #[props(default)] disabled: Prop<bool>,
    #[props(default)] invalid: Prop<bool>,
    #[props(default, into)] class: Prop<String>,
    onchange: Option<EventHandler<String>>,
    #[props(extends = GlobalAttributes)] attributes: Vec<Attribute>,
) -> View {
    let w = use_field(false, false);
    let bad = {
        let (w, bind) = (w.clone(), bind.clone());
        memo(move || invalid.get() || w.invalid() || bind.as_ref().is_some_and(super::Bind::invalid))
    };
    let chosen = {
        let bind = bind.clone();
        memo(move || match &bind {
            Some(b) => b.value(),
            None => value.get(),
        })
    };
    let (picked, left) = (bind.clone(), bind);
    rsx! {
        select {
            class: input_class("aio-input aio-select", bad.get(), &class.get()),
            disabled,
            id: w.id.clone(),
            "aria-describedby": w.described(),
            "aria-invalid": bad.get().then_some("true"),
            "aria-required": w.required(),
            onchange: move |e| {
                if let Some(b) = &picked {
                    b.input(e.value());
                }
                if let Some(f) = onchange {
                    f.call(e.value())
                }
            },
            onblur: move |_| if let Some(b) = &left { b.blur() },
            ..attributes,
            for o in options.get() {
                option { key: "{o.value}", value: "{o.value}", disabled: o.disabled, selected: o.value == chosen.get(), "{o.label}" }
            }
        }
    }
}

/// A checkbox, with an optional label (text or any view) beside it;
/// `onchange` gets the new state.
#[component]
pub fn Checkbox(
    #[props(default)] checked: Prop<bool>,
    /// Wired to a form's bool field ([`Form::bind_check`](super::Form::bind_check)).
    bind: Option<super::Bind>,
    #[props(default)] disabled: Prop<bool>,
    label: Option<View>,
    #[props(default, into)] class: Prop<String>,
    onchange: Option<EventHandler<bool>>,
    #[props(extends = GlobalAttributes)] attributes: Vec<Attribute>,
) -> View {
    let labelled = label.is_some();
    let w = use_field(labelled, false);
    let named = use_id("checkbox");
    let (checked, onchange) = super::bound_check(bind, checked, onchange);
    let input = rsx! {
        input {
            r#type: "checkbox",
            class: if labelled { "aio-checkbox".into() } else { join("aio-checkbox", &class.get()) },
            checked,
            disabled,
            id: w.id.clone(),
            "aria-labelledby": labelled.then(|| format!("{named}-label")),
            "aria-describedby": w.described(),
            "aria-invalid": w.invalid().then_some("true"),
            "aria-required": w.required(),
            oninput: move |e| if let Some(f) = onchange { f.call(e.checked()) },
            ..attributes,
        }
    };
    if !labelled {
        return input;
    }
    rsx! {
        label { class: join("aio-checkbox-row", &class.get()),
            {input}
            span { id: "{named}-label", {label} }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn variants_and_sizes_are_their_class_names() {
        assert_eq!((Variant::default().key(), Variant::Danger.key()), ("secondary", "danger"));
        assert_eq!((Size::default().key(), Size::Lg.key()), ("md", "lg"));
        assert_eq!(Opt::from("a"), Opt { value: "a".into(), label: "a".into(), disabled: false, view: None });
    }
}
