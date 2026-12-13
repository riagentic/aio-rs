//! Components' props: the builder `rsx!` fills (`#[component]` and
//! `#[derive(Props)]` make it), optional and default props, props that
//! follow state ([`Prop`]), and attributes handed through a component
//! ([`Attribute`], `..attributes`).
//!
//! `Name { a: x, "data-t": "t", child }` in `rsx!` is
//! `Name(builder().a(move || x).__attr("data-t", move || "t").children(…).build())`:
//! every value is a closure, so a prop typed [`Prop`] (or an attribute)
//! follows what it reads and every other prop takes its value once. A
//! required prop left out is a compile error (`build` needs it).
use crate::dom::{AttrSlot, AttrValue, IntoAttr, attr, set_attr_now};
use crate::reactive::{Callback, Mark, Memo, Owner, Signal, fresh, memo_seeded, recorded, replay};

/// A props struct `rsx!` can build: `#[component]` and `#[derive(Props)]` make one.
#[diagnostic::on_unimplemented(
    message = "`{Self}` is no component's props: is the fn a `#[component]`?",
    note = "`#[component] fn Hello(name: String) -> View`; a props struct of your own: `#[derive(Clone, Props)]`"
)]
pub trait Props: Sized {
    type Builder;
    fn builder() -> Self::Builder;

    /// Would a body run with `other` show what it shows with these? Its
    /// plain props are equal (`PartialEq`; one without it never is); a
    /// `Prop`, a view, a handler and attributes follow by themselves.
    #[doc(hidden)]
    fn __same(&self, _other: &Self) -> bool {
        false
    }

    /// A body runs again with `next`: its handlers given by `from` (the
    /// scope of these) live on in `to`, calling what `next`'s call.
    #[doc(hidden)]
    fn __hand(&self, _next: &mut Self, _from: Owner, _to: Owner) {}
}

/// A component with no props.
impl Props for () {
    type Builder = NoPropsBuilder;
    fn builder() -> NoPropsBuilder {
        NoPropsBuilder
    }

    fn __same(&self, _: &Self) -> bool {
        true
    }
}

/// Two values of a prop, compared where their type can be
/// (`(&&Same(a, b)).same()`: method lookup tries `&Same` first).
#[doc(hidden)]
pub struct Same<'a, T>(pub &'a T, pub &'a T);

#[doc(hidden)]
pub trait SameByEq {
    fn same(&self) -> bool;
}

impl<T: PartialEq> SameByEq for &Same<'_, T> {
    fn same(&self) -> bool {
        self.0 == self.1
    }
}

#[doc(hidden)]
pub trait SameByNone {
    fn same(&self) -> bool;
}

impl<T> SameByNone for Same<'_, T> {
    /// Not comparable: taken as changed.
    fn same(&self) -> bool {
        false
    }
}

/// A handler prop handed on to the next props ([`Props::__hand`]).
#[doc(hidden)]
pub trait Hand {
    fn hand(&self, next: &mut Self, from: Owner, to: Owner);
}

impl<A: 'static, R: 'static> Hand for Callback<A, R> {
    fn hand(&self, next: &mut Self, from: Owner, to: Owner) {
        self.hand_on(next, from, to)
    }
}

impl<C: Hand> Hand for Option<C> {
    fn hand(&self, next: &mut Self, from: Owner, to: Owner) {
        if let (Some(was), Some(next)) = (self, next) {
            was.hand(next, from, to)
        }
    }
}

#[doc(hidden)]
pub struct NoPropsBuilder;

impl NoPropsBuilder {
    pub fn build(self) {}
}

/// A required prop that was given (the builder's type says which are).
#[doc(hidden)]
pub struct Set;

/// The props builder of component `c` (its props type found from its signature).
#[doc(hidden)]
pub fn builder_of<P: Props, M, C: crate::Component<P, M>>(_: &C) -> P::Builder {
    P::builder()
}

/// The builder `b`, for a component given attributes: one that takes
/// none is refused here, with [`GlobalAttributes`]'s message.
#[doc(hidden)]
pub fn with_attributes<B: GlobalAttributes>(b: B) -> B {
    b
}

#[doc(hidden)]
pub struct ByVal;
#[doc(hidden)]
pub struct ByOpt;
#[doc(hidden)]
pub struct BySignal;
#[doc(hidden)]
pub struct ByMemo;
#[doc(hidden)]
pub struct ByProp;

/// What an optional prop (`Option<T>`) takes: a `T` (or what converts to
/// one), an `Option` of one, a signal of an `Option` (read, so followed
/// where the prop follows).
pub trait IntoOpt<T, M> {
    fn into_opt(self) -> Option<T>;
}
impl<T, X: Into<T>> IntoOpt<T, ByVal> for X {
    fn into_opt(self) -> Option<T> {
        Some(self.into())
    }
}
impl<T, X: Into<T>> IntoOpt<T, ByOpt> for Option<X> {
    fn into_opt(self) -> Option<T> {
        self.map(Into::into)
    }
}
impl<T: Clone + 'static> IntoOpt<T, BySignal> for Signal<Option<T>> {
    fn into_opt(self) -> Option<T> {
        self.get()
    }
}
impl<T: Clone + 'static> IntoOpt<T, ByMemo> for Memo<Option<T>> {
    fn into_opt(self) -> Option<T> {
        self.get()
    }
}
impl<T: Clone + 'static> IntoOpt<T, ByProp> for Prop<Option<T>> {
    fn into_opt(self) -> Option<T> {
        self.get()
    }
}

/// What an optional prop takes as a value: a `T` or an `Option` of one
/// (`5`, `Some(5)`: the literal is the prop's type).
#[doc(hidden)]
pub trait OptVal<T> {
    fn into_opt_val(self) -> Option<T>;
}
impl<T> OptVal<T> for T {
    fn into_opt_val(self) -> Option<T> {
        Some(self)
    }
}
impl<T> OptVal<T> for Option<T> {
    fn into_opt_val(self) -> Option<T> {
        self
    }
}

/// What a [`Prop`] takes: a `T` (or what converts to one), or a signal,
/// memo or prop of one (read: the prop follows it).
pub trait IntoValue<T, M> {
    fn into_value(self) -> T;
}
impl<T, X: Into<T>> IntoValue<T, ByVal> for X {
    fn into_value(self) -> T {
        self.into()
    }
}
impl<T: Clone + 'static> IntoValue<T, BySignal> for Signal<T> {
    fn into_value(self) -> T {
        self.get()
    }
}
impl<T: Clone + 'static> IntoValue<T, ByMemo> for Memo<T> {
    fn into_value(self) -> T {
        self.get()
    }
}
impl<T: Clone + 'static> IntoValue<T, ByProp> for Prop<T> {
    fn into_value(self) -> T {
        self.get()
    }
}

#[doc(hidden)]
pub struct ByView;
#[doc(hidden)]
pub struct ByText;

/// What a view prop (`label: View`) takes, as the closure `rsx!` makes of
/// it: a view (`rsx! { b { "Name" } }`), or text (a string, a number, a
/// format string), followed when it reads state.
pub trait IntoView<M> {
    fn into_view(self) -> crate::View;
}
impl<F: FnOnce() -> crate::View> IntoView<ByView> for F {
    fn into_view(self) -> crate::View {
        crate::untrack(self)
    }
}
impl<F: Fn() -> X + 'static, X: std::fmt::Display> IntoView<ByText> for F {
    fn into_view(self) -> crate::View {
        crate::text_view(move || self().to_string())
    }
}

/// What an optional view prop (`title: Option<View>`) takes: what a view
/// prop does, or an `Option<View>` (`None`: none).
pub trait IntoOptView<M> {
    fn into_opt_view(self) -> Option<crate::View>;
}
impl<F: FnOnce() -> crate::View> IntoOptView<ByView> for F {
    fn into_opt_view(self) -> Option<crate::View> {
        Some(crate::untrack(self))
    }
}
impl<F: Fn() -> X + 'static, X: std::fmt::Display> IntoOptView<ByText> for F {
    fn into_opt_view(self) -> Option<crate::View> {
        Some(crate::text_view(move || self().to_string()))
    }
}
impl<F: FnOnce() -> Option<crate::View>> IntoOptView<ByOpt> for F {
    fn into_opt_view(self) -> Option<crate::View> {
        crate::untrack(self)
    }
}

/// What a view prop takes as a value (a constant `rsx!` hands over as it is).
pub trait IntoViewValue<M> {
    fn into_view_value(self) -> crate::View;
}
impl IntoViewValue<ByView> for crate::View {
    fn into_view_value(self) -> crate::View {
        self
    }
}
impl<X: std::fmt::Display> IntoViewValue<ByText> for X {
    fn into_view_value(self) -> crate::View {
        let s = self.to_string();
        crate::text_view(move || s.clone())
    }
}

/// What an optional view prop takes as a value.
pub trait IntoOptViewValue<M> {
    fn into_opt_view_value(self) -> Option<crate::View>;
}
impl IntoOptViewValue<ByView> for crate::View {
    fn into_opt_view_value(self) -> Option<crate::View> {
        Some(self)
    }
}
impl<X: std::fmt::Display> IntoOptViewValue<ByText> for X {
    fn into_opt_view_value(self) -> Option<crate::View> {
        Some(self.into_view_value())
    }
}
impl IntoOptViewValue<ByOpt> for Option<crate::View> {
    fn into_opt_view_value(self) -> Option<crate::View> {
        self
    }
}

/// A handler prop's argument and answer, for typing a closure given to it.
#[doc(hidden)]
pub trait CallbackOf {
    type A;
    type R;
}
impl<A, R> CallbackOf for Callback<A, R> {
    type A = A;
    type R = R;
}
impl<C: CallbackOf> CallbackOf for Option<C> {
    type A = C::A;
    type R = C::R;
}

// ------------------------------------------------------------------ Prop

/// A prop that follows state: given `value: name.get()`, the component
/// sees each new value (read it in a hole: `"{value}"`, `value.get()` in an
/// attribute). Given a plain value, it is that value. `Copy`, as a signal
/// is: a handle whose value lives as long as the view that gave it.
pub struct Prop<T: 'static>(Held<T>);

enum Held<T: 'static> {
    /// A constant: a signal nothing writes, read untracked.
    Const(Signal<T>),
    Live(Memo<T>),
}

impl<T> Clone for Prop<T> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<T> Copy for Prop<T> {}
impl<T> Clone for Held<T> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<T> Copy for Held<T> {}

impl<T: PartialEq + Clone> PartialEq for Prop<T> {
    /// The same value now (untracked).
    fn eq(&self, other: &Self) -> bool {
        self.get_untracked() == other.get_untracked()
    }
}

impl<T: Default> Default for Prop<T> {
    fn default() -> Self {
        Self::new(T::default())
    }
}

impl<T> From<T> for Prop<T> {
    fn from(v: T) -> Self {
        Self::new(v)
    }
}

impl<T: PartialEq + Clone> From<Signal<T>> for Prop<T> {
    fn from(s: Signal<T>) -> Self {
        Self::derive(Box::new(move || s.get()))
    }
}

impl<T> From<Memo<T>> for Prop<T> {
    fn from(m: Memo<T>) -> Self {
        Self(Held::Live(m))
    }
}

impl<T: 'static> Prop<T> {
    /// A constant.
    pub fn new(v: T) -> Self {
        Self(Held::Const(Signal::new(v)))
    }

    /// `f()`, again whenever what it read changes; a constant if it read nothing.
    pub fn derive(f: Box<dyn Fn() -> T>) -> Self
    where
        T: PartialEq,
    {
        // Its first value is the probe's: `f` runs once at mount.
        let (v, marks) = recorded(&f);
        if marks.is_empty() { Self::new(v) } else { Self(Held::Live(memo_seeded(f, v, marks))) }
    }

    /// `f` of the value; subscribes.
    pub fn with<R>(&self, f: impl FnOnce(&T) -> R) -> R {
        match self.0 {
            Held::Const(s) => s.with_untracked(f),
            Held::Live(m) => m.with(f),
        }
    }

    pub fn with_untracked<R>(&self, f: impl FnOnce(&T) -> R) -> R {
        match self.0 {
            Held::Const(s) => s.with_untracked(f),
            Held::Live(m) => m.with_untracked(f),
        }
    }

    /// The value, cloned; subscribes.
    pub fn get(&self) -> T
    where
        T: Clone,
    {
        self.with(T::clone)
    }

    pub fn get_untracked(&self) -> T
    where
        T: Clone,
    {
        self.with_untracked(T::clone)
    }

    /// Does it follow something (else it is a constant)?
    pub fn is_live(&self) -> bool {
        matches!(self.0, Held::Live(_))
    }
}

impl<T: std::fmt::Display> std::fmt::Display for Prop<T> {
    /// Subscribes: `"{value}"` in a view follows the prop.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.with(|v| v.fmt(f))
    }
}

impl<T: std::fmt::Debug> std::fmt::Debug for Prop<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.with(|v| v.fmt(f))
    }
}

impl<'a, T: IntoAttr<'static> + Clone> IntoAttr<'a> for Prop<T> {
    fn into_attr(self) -> AttrValue<'a> {
        self.get().into_attr()
    }
}

impl<T: std::fmt::Display> crate::IntoChild for Prop<T> {
    fn into_child(self) -> crate::Child {
        crate::Child::Text(self.to_string())
    }
}

// ------------------------------------------------------------- attributes

/// An attribute handed through a component (`"data-t": "save"`, `id`,
/// `aria-*`): a name and a value, constant or following state. A component
/// with `#[props(extends = GlobalAttributes)] attributes: Vec<Attribute>`
/// takes them; `..attributes` on an element sets them there (after the
/// element's own, so they win).
#[derive(Clone)]
pub struct Attribute {
    pub name: &'static str,
    value: AttrSrc,
}

#[derive(Clone)]
enum AttrSrc {
    Const(AttrValue<'static>),
    /// `f`, and its probe's value with what it read: the first hole that
    /// sets it takes that, so `f` runs once at mount.
    Live(std::rc::Rc<dyn Fn() -> AttrValue<'static>>, Seed),
}

type Seed = std::rc::Rc<std::cell::Cell<Option<(AttrValue<'static>, Vec<Mark>)>>>;

impl Attribute {
    /// `name` set to `v`.
    pub fn new(name: &'static str, v: impl IntoAttr<'static>) -> Self {
        Self { name, value: AttrSrc::Const(v.into_attr()) }
    }

    /// `name` set to `f()`, again whenever what it read changes.
    pub fn derive(name: &'static str, f: Box<dyn Fn() -> AttrValue<'static>>) -> Self {
        let (v, marks) = recorded(&f);
        let value = match marks.is_empty() {
            true => AttrSrc::Const(v),
            false => AttrSrc::Live(f.into(), std::rc::Rc::new(std::cell::Cell::new(Some((v, marks))))),
        };
        Self { name, value }
    }

    /// `name` set to `f()`, following what it reads (a control's own
    /// attribute that a caller's may replace).
    pub fn live<X: IntoAttr<'static>>(name: &'static str, f: impl Fn() -> X + 'static) -> Self {
        Self::derive(name, Box::new(move || f().into_attr()))
    }

    /// Its value now (untracked).
    pub fn value(&self) -> AttrValue<'static> {
        match &self.value {
            AttrSrc::Const(v) => v.clone(),
            AttrSrc::Live(f, _) => crate::untrack(|| f()),
        }
    }
}

impl std::fmt::Debug for Attribute {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Attribute({})", self.name)
    }
}

impl PartialEq for Attribute {
    fn eq(&self, other: &Self) -> bool {
        self.name == other.name && self.value() == other.value()
    }
}

/// `..attributes` on element `id`: each set there, a following one as a hole.
#[doc(hidden)]
pub fn spread(id: u64, attrs: Vec<Attribute>) {
    for a in attrs {
        match a.value {
            AttrSrc::Const(v) => set_attr_now(id, a.name, &v),
            AttrSrc::Live(f, seed) => attr(
                id,
                a.name,
                Box::new(move |s: &mut AttrSlot| {
                    s.set(match seed.take() {
                        Some((v, marks)) if fresh(&marks) => {
                            replay(&marks);
                            v
                        }
                        _ => f(),
                    })
                }),
            ),
        }
    }
}

/// The builder of a component that takes attributes (`#[props(extends =
/// GlobalAttributes)]`): `"data-t": …`, `id: …`, `aria_label: …`,
/// `..attributes` given to it land in its `attributes`.
#[diagnostic::on_unimplemented(
    message = "this component takes no attributes (`\"name\": value`, `id`, `..attributes`)",
    note = "a component takes them with `#[props(extends = GlobalAttributes)] attributes: Vec<Attribute>`"
)]
#[doc(hidden)]
pub trait GlobalAttributes: Sized {
    fn __push(&mut self, a: Attribute);

    fn __attr<X: IntoAttr<'static>, F: Fn() -> X + 'static>(mut self, name: &'static str, f: F) -> Self {
        self.__push(Attribute::derive(name, Box::new(move || f().into_attr())));
        self
    }

    fn __attr_const<X: IntoAttr<'static>>(mut self, name: &'static str, v: X) -> Self {
        self.__push(Attribute::new(name, v));
        self
    }

    fn __spread(mut self, attrs: Vec<Attribute>) -> Self {
        attrs.into_iter().for_each(|a| self.__push(a));
        self
    }
}

macro_rules! globals {
    ($($m:ident $f:ident $n:literal),* $(,)?) => {
        /// The global attributes by name (`id: "x"`), for a component's builder.
        #[doc(hidden)]
        pub trait GlobalAttributeNames: GlobalAttributes {
            $(
                fn $m<X: IntoAttr<'static>, F: Fn() -> X + 'static>(self, f: F) -> Self { self.__attr($n, f) }
                fn $f<X: IntoAttr<'static>>(self, v: X) -> Self { self.__attr_const($n, v) }
            )*
        }
        impl<B: GlobalAttributes> GlobalAttributeNames for B {}
    };
}

globals!(
    accesskey __fn_accesskey "accesskey",
    autocapitalize __fn_autocapitalize "autocapitalize",
    autofocus __fn_autofocus "autofocus",
    contenteditable __fn_contenteditable "contenteditable",
    dir __fn_dir "dir",
    draggable __fn_draggable "draggable",
    enterkeyhint __fn_enterkeyhint "enterkeyhint",
    hidden __fn_hidden "hidden",
    id __fn_id "id",
    inert __fn_inert "inert",
    inputmode __fn_inputmode "inputmode",
    is __fn_is "is",
    itemid __fn_itemid "itemid",
    itemprop __fn_itemprop "itemprop",
    itemref __fn_itemref "itemref",
    itemscope __fn_itemscope "itemscope",
    itemtype __fn_itemtype "itemtype",
    lang __fn_lang "lang",
    nonce __fn_nonce "nonce",
    part __fn_part "part",
    popover __fn_popover "popover",
    role __fn_role "role",
    slot __fn_slot "slot",
    spellcheck __fn_spellcheck "spellcheck",
    style __fn_style "style",
    tabindex __fn_tabindex "tabindex",
    title __fn_title "title",
    translate __fn_translate "translate",
    aria_activedescendant __fn_aria_activedescendant "aria-activedescendant",
    aria_atomic __fn_aria_atomic "aria-atomic",
    aria_autocomplete __fn_aria_autocomplete "aria-autocomplete",
    aria_busy __fn_aria_busy "aria-busy",
    aria_checked __fn_aria_checked "aria-checked",
    aria_colcount __fn_aria_colcount "aria-colcount",
    aria_colindex __fn_aria_colindex "aria-colindex",
    aria_controls __fn_aria_controls "aria-controls",
    aria_current __fn_aria_current "aria-current",
    aria_describedby __fn_aria_describedby "aria-describedby",
    aria_details __fn_aria_details "aria-details",
    aria_disabled __fn_aria_disabled "aria-disabled",
    aria_errormessage __fn_aria_errormessage "aria-errormessage",
    aria_expanded __fn_aria_expanded "aria-expanded",
    aria_haspopup __fn_aria_haspopup "aria-haspopup",
    aria_hidden __fn_aria_hidden "aria-hidden",
    aria_invalid __fn_aria_invalid "aria-invalid",
    aria_keyshortcuts __fn_aria_keyshortcuts "aria-keyshortcuts",
    aria_label __fn_aria_label "aria-label",
    aria_labelledby __fn_aria_labelledby "aria-labelledby",
    aria_level __fn_aria_level "aria-level",
    aria_live __fn_aria_live "aria-live",
    aria_modal __fn_aria_modal "aria-modal",
    aria_multiselectable __fn_aria_multiselectable "aria-multiselectable",
    aria_orientation __fn_aria_orientation "aria-orientation",
    aria_owns __fn_aria_owns "aria-owns",
    aria_placeholder __fn_aria_placeholder "aria-placeholder",
    aria_posinset __fn_aria_posinset "aria-posinset",
    aria_pressed __fn_aria_pressed "aria-pressed",
    aria_readonly __fn_aria_readonly "aria-readonly",
    aria_relevant __fn_aria_relevant "aria-relevant",
    aria_required __fn_aria_required "aria-required",
    aria_roledescription __fn_aria_roledescription "aria-roledescription",
    aria_rowcount __fn_aria_rowcount "aria-rowcount",
    aria_rowindex __fn_aria_rowindex "aria-rowindex",
    aria_selected __fn_aria_selected "aria-selected",
    aria_setsize __fn_aria_setsize "aria-setsize",
    aria_sort __fn_aria_sort "aria-sort",
    aria_valuemax __fn_aria_valuemax "aria-valuemax",
    aria_valuemin __fn_aria_valuemin "aria-valuemin",
    aria_valuenow __fn_aria_valuenow "aria-valuenow",
    aria_valuetext __fn_aria_valuetext "aria-valuetext",
);
