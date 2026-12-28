use crate::{
    AnyElement, AnyEntity, AnyWeakEntity, App, AvailableSpace, Bounds, ContentMask, Context,
    Element, ElementId, Entity, EntityId, GlobalElementId, InspectorElementId, IntoElement,
    LayoutId, LineLayoutIndex, PaintIndex, Pixels, PrepaintStateIndex, Render, RenderOnce, Size, Style,
    StyleRefinement, TextHalo, TextInk, TextStyle, WeakEntity,
};
use crate::{Empty, Window};
use anyhow::Result;
use collections::FxHashSet;
use refineable::Refineable;
use std::mem;
use std::{
    any::{TypeId, type_name},
    fmt,
    ops::Range,
};

/// A dynamically-typed view handle that can be downcast to a specific `Entity<V>`.
///
/// This is the type-erased counterpart to [`ViewElement`]: it holds an entity plus
/// a function pointer to its render, and is itself a [`View`], so embedding it as an
/// element goes through the same [`ViewElement`] machinery as any other view.
#[derive(Clone, Debug)]
pub struct AnyView {
    entity: AnyEntity,
    render: fn(&AnyView, &mut Window, &mut App) -> AnyElement,
    view_type_name: &'static str,
}

impl<V: Render> From<Entity<V>> for AnyView {
    fn from(value: Entity<V>) -> Self {
        AnyView {
            entity: value.into_any(),
            render: any_view::render::<V>,
            view_type_name: type_name::<V>(),
        }
    }
}

impl AnyView {
    /// Embed this view as a cached [`ViewElement`] laid out at `style`.
    ///
    /// The rendered subtree is recycled from the previous frame unless
    /// [Context::notify] was called on the backing entity since it was rendered
    /// (or [Window::refresh] is called, which ignores caching).
    pub fn cached(self, style: StyleRefinement) -> ViewElement<AnyView> {
        self.into_element().cached(style)
    }

    /// Convert this to a weak handle.
    pub fn downgrade(&self) -> AnyWeakView {
        AnyWeakView {
            entity: self.entity.downgrade(),
            render: self.render,
            view_type_name: self.view_type_name,
        }
    }

    /// Convert this to a [Entity] of a specific type.
    /// If this handle does not contain a view of the specified type, returns itself in an `Err` variant.
    pub fn downcast<T: 'static>(self) -> Result<Entity<T>, Self> {
        match self.entity.downcast() {
            Ok(entity) => Ok(entity),
            Err(entity) => Err(Self {
                entity,
                render: self.render,
                view_type_name: self.view_type_name,
            }),
        }
    }

    /// Gets the [TypeId] of the underlying view.
    pub fn entity_type(&self) -> TypeId {
        self.entity.entity_type
    }

    /// The [`EntityId`] of this view.
    pub fn entity_id(&self) -> EntityId {
        self.entity.entity_id()
    }
}

impl PartialEq for AnyView {
    fn eq(&self, other: &Self) -> bool {
        self.entity == other.entity
    }
}

impl Eq for AnyView {}

/// `AnyView` is the type-erased [`View`]: its `render` is a function pointer rather
/// than a concrete type, but it participates in the reactive graph exactly like any
/// other view via [`ViewElement`].
impl View for AnyView {
    fn entity_id(&self) -> Option<EntityId> {
        Some(self.entity.entity_id())
    }

    #[cfg(not(gpui_hot_reload))]
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        (self.render)(&self, window, cx)
    }

    // The stored function pointer was captured from the original binary, so it must be looked up
    // in the jump table to reach the patched render.
    #[cfg(gpui_hot_reload)]
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        subsecond::HotFn::current(self.render).call((&self, window, cx))
    }
}

impl<V: 'static + Render> IntoElement for Entity<V> {
    type Element = ViewElement<Entity<V>>;

    fn into_element(self) -> Self::Element {
        ViewElement::with_type_name(self, type_name::<V>())
    }

    #[inline(never)]
    fn into_any_element(self) -> AnyElement {
        self.into_element().into_any()
    }
}

impl IntoElement for AnyView {
    type Element = ViewElement<AnyView>;

    fn into_element(self) -> Self::Element {
        let view_type_name = self.view_type_name;
        ViewElement::with_type_name(self, view_type_name)
    }
}

/// A weak, dynamically-typed view handle.
pub struct AnyWeakView {
    entity: AnyWeakEntity,
    render: fn(&AnyView, &mut Window, &mut App) -> AnyElement,
    view_type_name: &'static str,
}

impl AnyWeakView {
    /// Upgrade to a strong `AnyView` handle, if the view is still alive.
    pub fn upgrade(&self) -> Option<AnyView> {
        let entity = self.entity.upgrade()?;
        Some(AnyView {
            entity,
            render: self.render,
            view_type_name: self.view_type_name,
        })
    }
}

impl<V: 'static + Render> From<WeakEntity<V>> for AnyWeakView {
    fn from(view: WeakEntity<V>) -> Self {
        AnyWeakView {
            entity: view.into(),
            render: any_view::render::<V>,
            view_type_name: type_name::<V>(),
        }
    }
}

impl PartialEq for AnyWeakView {
    fn eq(&self, other: &Self) -> bool {
        self.entity == other.entity
    }
}

impl std::fmt::Debug for AnyWeakView {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AnyWeakView")
            .field("entity_id", &self.entity.entity_id)
            .finish_non_exhaustive()
    }
}

mod any_view {
    use crate::{AnyElement, AnyView, App, IntoElement, Render, Window};

    pub(crate) fn render<V: 'static + Render>(
        view: &AnyView,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let view = view.clone().downcast::<V>().unwrap();
        // Record the view's Render type name so the accessibility debug dump can
        // attribute nodes to the view that produced them.
        #[cfg(debug_assertions)]
        window
            .a11y
            .view_type_names
            .insert(view.entity_id(), std::any::type_name::<V>());
        view.update(cx, |view, cx| view.render(window, cx).into_any_element())
    }
}

/// A renderable that participates in GPUI's reactive graph — the unifying model
/// behind [`Render`] and [`RenderOnce`].
///
/// When `entity_id()` returns `Some`, that id becomes the view's identity: it gets
/// a unique element-id space (so internal `use_state` / `.id(..)` never collide
/// across siblings) and `cx.notify()` on that entity re-renders only this view's
/// subtree. `None` behaves like a stateless component.
///
/// You rarely implement `View` directly. `Entity<T: Render>` and any `T: RenderOnce`
/// get a blanket impl below; implement it by hand only when a component needs both
/// parent-supplied props *and* a backing entity for identity.
pub trait View: 'static + Sized {
    /// This view's identity, if it has one. A view typically holds the backing
    /// entity as a field and returns its [`EntityId`] here.
    ///
    /// The id becomes this view's [`ElementId`], so two views keyed on the same
    /// entity must not be rendered at the same position in the element tree
    /// (e.g. as siblings under the same parent): their internal element state
    /// (`use_state`, scroll offsets, etc.) would silently collide. Nesting is
    /// fine — the id is scoped by the parent path.
    fn entity_id(&self) -> Option<EntityId>;

    /// Render this view into an element tree, consuming `self`.
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement;
}

/// A stateless component (`RenderOnce`) is a `View` with no identity.
impl<T: RenderOnce> View for T {
    fn entity_id(&self) -> Option<EntityId> {
        None
    }

    #[inline]
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        RenderOnce::render(self, window, cx)
    }
}

/// An entity that renders itself (`Render`) is a `View` keyed on its own id.
impl<T: Render> View for Entity<T> {
    fn entity_id(&self) -> Option<EntityId> {
        Some(Entity::entity_id(self))
    }

    #[inline]
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        self.update(cx, |this, cx| {
            Render::render(this, window, cx).into_any_element()
        })
    }
}

impl<T: Render> Entity<T> {
    /// Embed this entity as a cached [`ViewElement`] laid out at `style`.
    ///
    /// The rendered subtree is reused until the entity is notified (or the
    /// cached bounds / text style change). Caching requires a definite size:
    /// a cached view is laid out from `style` and is *not* measured from its
    /// contents. Use [`ViewElement::new`] (or `.child(entity)`) for the
    /// uncached case.
    #[track_caller]
    pub fn cached(self, style: StyleRefinement) -> ViewElement<Entity<T>> {
        ViewElement::with_type_name(self, type_name::<T>()).cached(style)
    }
}

/// The element type for [`View`] implementations. Wraps a `View` and hooks it
/// into layout, prepaint, and paint. Constructed via [`ViewElement::new`].
#[doc(hidden)]
pub struct ViewElement<V: View> {
    view: Option<V>,
    entity_id: Option<EntityId>,
    cached_style: Option<StyleRefinement>,
    /// Set by [`ViewElement::fit`]: the epoch the cached frame must match.
    fit: Option<u64>,
    /// Set by [`ViewElement::redraw_on_reads`].
    reads: bool,
    /// Set by [`ViewElement::keep_when_outer_redraws`].
    keep_inside: bool,
    /// Set by [`ViewElement::keep_through_faint_fades`].
    faint: bool,
    #[cfg(any(test, feature = "test-support"))]
    drawn_name: &'static str,
    #[cfg(feature = "profiler")]
    view_type_name: &'static str,
    #[cfg(debug_assertions)]
    source: &'static core::panic::Location<'static>,
}

impl<V: View> ViewElement<V> {
    /// Wrap a [`View`] as an element.
    #[track_caller]
    pub fn new(view: V) -> Self {
        Self::with_type_name(view, type_name::<V>())
    }

    /// Wraps a view whose draw time profiling attributes to `view_type_name`,
    /// such as an entity's type rather than [`Entity`]'s.
    #[track_caller]
    #[cfg_attr(
        not(any(feature = "profiler", test, feature = "test-support")),
        expect(unused_variables)
    )]
    pub(crate) fn with_type_name(view: V, view_type_name: &'static str) -> Self {
        let entity_id = view.entity_id();
        ViewElement {
            entity_id,
            cached_style: None,
            fit: None,
            reads: false,
            keep_inside: false,
            faint: false,
            #[cfg(any(test, feature = "test-support"))]
            drawn_name: view_type_name,
            #[cfg(feature = "profiler")]
            view_type_name,
            view: Some(view),
            #[cfg(debug_assertions)]
            source: core::panic::Location::caller(),
        }
    }

    /// Enable caching of this view's rendered subtree, laid out at `style`.
    /// The composer supplies the layout style because caching skips rendering
    /// the contents to measure them.
    ///
    /// Crate-private on purpose: caching is only sound for entity-backed views,
    /// where [`Context::notify`] is the contract that busts the cache. A stateless
    /// view has no such contract, so a frozen subtree could never be invalidated.
    /// Reach this through [`Entity::cached`] or [`AnyView::cached`], which are
    /// entity-backed by construction.
    pub(crate) fn cached(mut self, style: StyleRefinement) -> Self {
        self.cached_style = Some(style);
        self
    }

    /// Size a cached view from its contents, so it can sit in a list of rows of different
    /// heights. When the view renders, it is measured like an uncached view; when it keeps
    /// its last frame, it keeps the size it had. It keeps its last frame even when a cached
    /// view around it renders again (a plain cached view inside a view that renders again
    /// renders too), so everything it shows must notify the view when it changes. Passing a
    /// different `epoch` renders it again, for changes that do not notify it.
    /// [`Window::refresh`] still renders it again.
    pub fn fit(mut self, epoch: u64) -> Self {
        self.fit = Some(epoch);
        self
    }

    /// Render a view cached with [`ViewElement::fit`] again when an entity it read while it
    /// was drawn changes, like a plain cached view. Without this, only its owner (the epoch)
    /// and a notification of the view itself render it again.
    pub fn redraw_on_reads(mut self) -> Self {
        self.reads = true;
        self
    }

    /// Keep the last frame of a cached view when a cached view around it renders again, as
    /// long as it was not notified and its bounds, content mask, text style, opacity, halo and ink
    /// are the same. Without this, a cached view renders again whenever a cached view around
    /// it does. [`Window::refresh`] still renders it again. Whoever places the view must make
    /// it render again (by notifying it, or by placing it under another opacity) when what it
    /// shows changes without a notification.
    pub fn keep_when_outer_redraws(mut self) -> Self {
        self.keep_inside = true;
        self
    }

    /// Keep the last frame of a cached view while the opacity around it moves by less than a
    /// visible step. Whoever places the view must notify it or change its epoch when what it
    /// shows changes without a notification.
    pub fn keep_through_faint_fades(mut self) -> Self {
        self.faint = true;
        self
    }
}

pub(crate) struct ViewElementState {
    pub(crate) prepaint_range: Range<PrepaintStateIndex>,
    pub(crate) paint_range: Range<PaintIndex>,
    cache_key: ViewElementCacheKey,
    /// The entities the view accessed while it was last drawn, in any phase,
    /// restored when its prepaint is reused so the window stays subscribed.
    accessed_entities: FxHashSet<EntityId>,
    /// What a view cached with [`ViewElement::fit`] kept while it rendered during layout:
    /// the element states it read (animations, hover fades, scroll offsets) and its shaped
    /// lines. Layout comes before `prepaint_range`, so reusing the prepaint alone would drop
    /// them, and the view would start over (an animation playing again) when it renders next.
    pub(crate) layout_kept: FitKept,
}

/// See [`ViewElementState::layout_kept`].
#[derive(Default)]
pub(crate) struct FitKept {
    pub(crate) element_states: Vec<(GlobalElementId, TypeId)>,
    pub(crate) line_layouts: Range<LineLayoutIndex>,
}

impl FitKept {
    /// Carry what was kept into the frame being drawn, and point at where it is now.
    fn reuse(&mut self, window: &mut Window) {
        window
            .next_frame
            .accessed_element_states
            .extend(self.element_states.iter().cloned());
        let start = window.text_system().layout_index();
        window
            .text_system()
            .reuse_layouts(self.line_layouts.clone());
        let end = window.text_system().layout_index();
        self.line_layouts = start..end;
    }
}

struct ViewElementCacheKey {
    bounds: Bounds<Pixels>,
    content_mask: ContentMask<Pixels>,
    text_style: TextStyle,
    opacity: f32,
    halo: Option<TextHalo>,
    ink: Option<TextInk>,
}

#[cfg(not(gpui_hot_reload))]
#[inline]
fn render_view<V: View>(view: V, window: &mut Window, cx: &mut App) -> AnyElement {
    view.render(window, cx).into_any_element()
}

/// Every view and component render passes through this hot-patchable boundary, so the
/// patched code for that render and everything it calls runs on the next frame.
#[cfg(gpui_hot_reload)]
fn render_view<V: View>(view: V, window: &mut Window, cx: &mut App) -> AnyElement {
    #[inline(never)]
    fn render_view_impl<V: View>(view: V, window: &mut Window, cx: &mut App) -> AnyElement {
        view.render(window, cx).into_any_element()
    }

    subsecond::HotFn::current(render_view_impl::<V>).call((view, window, cx))
}

impl<V: View> Element for ViewElement<V> {
    type RequestLayoutState = Option<AnyElement>;
    type PrepaintState = Option<AnyElement>;

    fn id(&self) -> Option<ElementId> {
        self.entity_id.map(ElementId::View)
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        #[cfg(debug_assertions)]
        return Some(self.source);

        #[cfg(not(debug_assertions))]
        return None;
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        if let Some(entity_id) = self.entity_id {
            // Stateful path: create a reactive boundary.
            #[cfg(feature = "profiler")]
            let start = window.window_profiler.begin_view();
            let view = &mut self.view;
            #[cfg(any(test, feature = "test-support"))]
            let name = self.drawn_name;
            let layout = request_layout_view(
                entity_id,
                self.cached_style.as_ref(),
                self.fit,
                window,
                cx,
                &mut |window, cx| {
                    #[cfg(any(test, feature = "test-support"))]
                    window.next_frame.drawn_views.push((entity_id, name));
                    render_view(view.take().unwrap(), window, cx)
                },
            );
            #[cfg(feature = "profiler")]
            window.window_profiler.end_view(
                start,
                self.view_type_name,
                crate::profiler::ViewPhase::RequestLayout,
            );
            layout
        } else {
            // Stateless path: isolate subtree via type name (no entity identity).
            request_layout_component(type_name::<V>(), window, cx, &mut |window, cx| {
                render_view(self.view.take().unwrap(), window, cx)
            })
        }
    }

    fn prepaint(
        &mut self,
        global_id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        element: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<AnyElement> {
        if let Some(entity_id) = self.entity_id {
            // Stateful path.
            #[cfg(feature = "profiler")]
            let start = window.window_profiler.begin_view();
            let prepainted = prepaint_view(
                entity_id,
                self.cached_style.is_some().then_some(self.fit).flatten(),
                self.keep_inside,
                self.faint,
                global_id,
                bounds,
                element,
                window,
                cx,
                &mut |window, cx| {
                    #[cfg(any(test, feature = "test-support"))]
                    window.next_frame.drawn_views.push((entity_id, self.drawn_name));
                    render_view(self.view.take().unwrap(), window, cx)
                },
            );
            #[cfg(feature = "profiler")]
            window.window_profiler.end_view(
                start,
                self.view_type_name,
                crate::profiler::ViewPhase::Prepaint,
            );
            prepainted
        } else {
            // Stateless path: just prepaint the element.
            prepaint_component(type_name::<V>(), element, window, cx)
        }
    }

    fn paint(
        &mut self,
        global_id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        element: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        if let Some(entity_id) = self.entity_id {
            // Stateful path.
            #[cfg(feature = "profiler")]
            let start = window.window_profiler.begin_view();
            paint_view(
                entity_id,
                self.cached_style.is_some(),
                self.fit.is_none() || self.reads,
                self.faint,
                global_id,
                element,
                window,
                cx,
            );
            #[cfg(feature = "profiler")]
            window.window_profiler.end_view(
                start,
                self.view_type_name,
                crate::profiler::ViewPhase::Paint,
            );
        } else {
            // Stateless path: just paint the element.
            paint_component(std::any::type_name::<V>(), element, window, cx);
        }
    }
}

/// A view that renders nothing
pub struct EmptyView;

impl Render for EmptyView {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        Empty
    }
}

#[inline(never)]
fn request_layout_view(
    entity_id: EntityId,
    cached_style: Option<&StyleRefinement>,
    fit: Option<u64>,
    window: &mut Window,
    cx: &mut App,
    render: &mut dyn FnMut(&mut Window, &mut App) -> AnyElement,
) -> (LayoutId, Option<AnyElement>) {
    window.with_rendered_view(entity_id, |window| {
        let caching_disabled = window.is_inspector_picking(cx);
        match cached_style {
            Some(style) if !caching_disabled && fit.is_some() => {
                let kept = window
                    .fit_sizes
                    .get(&entity_id)
                    .filter(|(_, epoch)| Some(*epoch) == fit)
                    .map(|(size, _)| *size)
                    .filter(|_| fit_keeps(entity_id, window));
                if let Some(size) = kept {
                    // Keep the last frame at the height it had. The width still comes from
                    // `style`: if it changes, prepaint renders the view again (see there)
                    let mut root_style = Style::default();
                    root_style.refine(style);
                    root_style.size.height = size.height.into();
                    let layout_id = window.request_layout(root_style, None, cx);
                    return (layout_id, None);
                }
                // Render now, measured from the contents
                let refreshing = mem::replace(&mut window.refreshing, true);
                let states_start = window.next_frame.accessed_element_states.len();
                let lines_start = window.text_system().layout_index();
                let ((element, layout_id), accessed) = cx.detect_accessed_entities(|cx| {
                    let mut element = render(window, cx);
                    let layout_id = element.request_layout(window, cx);
                    (element, layout_id)
                });
                window.refreshing = refreshing;
                window.fit_accessed.insert(entity_id, accessed);
                let kept = FitKept {
                    element_states: window.next_frame.accessed_element_states[states_start..]
                        .to_vec(),
                    line_layouts: lines_start..window.text_system().layout_index(),
                };
                window.fit_kept.insert(entity_id, kept);
                (layout_id, Some(element))
            }
            Some(style) if !caching_disabled => {
                let mut root_style = Style::default();
                root_style.refine(style);
                let layout_id = window.request_layout(root_style, None, cx);
                (layout_id, None)
            }
            _ => {
                let mut element = render(window, cx);
                let layout_id = element.request_layout(window, cx);
                (layout_id, Some(element))
            }
        }
    })
}

#[inline(never)]
fn request_layout_component(
    name: &'static str,
    window: &mut Window,
    cx: &mut App,
    render: &mut dyn FnMut(&mut Window, &mut App) -> AnyElement,
) -> (LayoutId, Option<AnyElement>) {
    window.with_id(ElementId::from(name), |window| {
        let mut element = render(window, cx);
        let layout_id = element.request_layout(window, cx);
        (layout_id, Some(element))
    })
}

#[inline(never)]
/// Whether a view cached with [`ViewElement::fit`] may keep its last frame.
fn fit_keeps(entity_id: EntityId, window: &Window) -> bool {
    !window.dirty_views.contains(&entity_id) && !window.refreshed
}

const FAINT_FADE: f32 = 1. / 1024.;

/// Opacity is compared by bits so that a NaN opacity still matches itself and the view keeps
/// using its cache.
fn same_opacity(kept: f32, now: f32, faint: bool) -> bool {
    kept.to_bits() == now.to_bits() || (faint && (kept - now).abs() < FAINT_FADE)
}

#[allow(clippy::too_many_arguments)]
fn prepaint_view(
    entity_id: EntityId,
    fit: Option<u64>,
    keep_inside: bool,
    faint: bool,
    global_id: Option<&GlobalElementId>,
    bounds: Bounds<Pixels>,
    element: &mut Option<AnyElement>,
    window: &mut Window,
    cx: &mut App,
    render: &mut dyn FnMut(&mut Window, &mut App) -> AnyElement,
) -> Option<AnyElement> {
    window.set_view_id(entity_id);
    window.with_rendered_view(entity_id, |window| {
        if let Some(epoch) = fit {
            window.next_fit_sizes.insert(entity_id, (bounds.size, epoch));
        }
        let kept_inside = keep_inside && window.kept_inside.contains(&entity_id);
        if keep_inside {
            window.next_kept_inside.insert(entity_id);
        }
        if let (Some(mut element), Some(_)) = (element.take_if(|_| fit.is_some()), fit) {
            // Rendered during layout: keep the frame for the next ones
            return window.with_element_state::<ViewElementState, _>(
                global_id.unwrap(),
                |_, window| {
                    let content_mask = window.content_mask();
                    let text_style = window.text_style();
                    let opacity = window.element_opacity();
                    let halo = window.text_halo();
                    let ink = window.text_ink();
                    let refreshing = mem::replace(&mut window.refreshing, true);
                    let prepaint_start = window.prepaint_index();
                    let (_, mut accessed_entities) =
                        cx.detect_accessed_entities(|cx| element.prepaint(window, cx));
                    let prepaint_end = window.prepaint_index();
                    window.refreshing = refreshing;
                    if let Some(rendered) = window.fit_accessed.remove(&entity_id) {
                        accessed_entities.extend(rendered);
                    }
                    let layout_kept = window.fit_kept.remove(&entity_id).unwrap_or_default();
                    (
                        Some(element),
                        ViewElementState {
                            accessed_entities,
                            prepaint_range: prepaint_start..prepaint_end,
                            paint_range: PaintIndex::default()..PaintIndex::default(),
                            cache_key: ViewElementCacheKey {
                                bounds,
                                content_mask,
                                text_style,
                                opacity,
                                halo,
                                ink,
                            },
                            layout_kept,
                        },
                    )
                },
            );
        }
        if let Some(mut element) = element.take() {
            element.prepaint(window, cx);
            return Some(element);
        }

        window.with_element_state::<ViewElementState, _>(
            global_id.unwrap(),
            |element_state, window| {
                let content_mask = window.content_mask();
                let text_style = window.text_style();
                let opacity = window.element_opacity();
                let halo = window.text_halo();
                let ink = window.text_ink();
                let last_size = element_state
                    .as_ref()
                    .map(|state: &ViewElementState| state.cache_key.bounds.size);

                if let Some(mut element_state) = element_state
                    && element_state.cache_key.bounds == bounds
                    && element_state.cache_key.content_mask == content_mask
                    && element_state.cache_key.text_style == text_style
                    && same_opacity(element_state.cache_key.opacity, opacity, faint)
                    && element_state.cache_key.halo == halo
                    && element_state.cache_key.ink == ink
                    && !window.dirty_views.contains(&entity_id)
                    && (!window.refreshing
                        || (fit.is_some() && fit_keeps(entity_id, window))
                        || (kept_inside && !window.refreshed))
                {
                    element_state.layout_kept.reuse(window);
                    let prepaint_start = window.prepaint_index();
                    window.reuse_prepaint(element_state.prepaint_range.clone());
                    cx.entities
                        .extend_accessed(element_state.accessed_entities.iter().copied());
                    let prepaint_end = window.prepaint_index();
                    element_state.prepaint_range = prepaint_start..prepaint_end;

                    return (None, element_state);
                }

                if let Some(epoch) = fit
                    && last_size.is_some_and(|size| size != bounds.size)
                {
                    // A fitted view kept its last height, but its width changed: its contents
                    // may need another height. Measure it again in the next frame
                    window
                        .next_fit_sizes
                        .insert(entity_id, (bounds.size, epoch.wrapping_add(1)));
                    window.request_animation_frame();
                }

                let refreshing = mem::replace(&mut window.refreshing, true);
                let prepaint_start = window.prepaint_index();
                let (element, accessed_entities) = cx.detect_accessed_entities(|cx| {
                    let mut element = render(window, cx);
                    element.layout_as_root(Size::<AvailableSpace>::from(bounds.size), window, cx);
                    element.prepaint_at(bounds.origin, window, cx);
                    element
                });

                let prepaint_end = window.prepaint_index();
                window.refreshing = refreshing;

                (
                    Some(element),
                    ViewElementState {
                        accessed_entities,
                        prepaint_range: prepaint_start..prepaint_end,
                        paint_range: PaintIndex::default()..PaintIndex::default(),
                        cache_key: ViewElementCacheKey {
                            bounds,
                            content_mask,
                            text_style,
                            opacity,
                            halo,
                            ink,
                        },
                        layout_kept: FitKept::default(),
                    },
                )
            },
        )
    })
}

#[inline(never)]
fn prepaint_component(
    name: &'static str,
    element: &mut Option<AnyElement>,
    window: &mut Window,
    cx: &mut App,
) -> Option<AnyElement> {
    window.with_id(ElementId::from(name), |window| {
        element.as_mut().unwrap().prepaint(window, cx);
    });
    Some(element.take().unwrap())
}

#[inline(never)]
fn paint_view(
    entity_id: EntityId,
    cached: bool,
    // Redraw the cached view when an entity it read changes. A fitted view is redrawn when
    // its owner changes the epoch, or when it is notified.
    redraw_on_reads: bool,
    faint: bool,
    global_id: Option<&GlobalElementId>,
    element: &mut Option<AnyElement>,
    window: &mut Window,
    cx: &mut App,
) {
    window.with_rendered_view(entity_id, |window| {
        let caching_disabled = window.is_inspector_picking(cx);
        if cached && !caching_disabled {
            window.with_element_state::<ViewElementState, _>(
                global_id.unwrap(),
                |element_state, window| {
                    let mut element_state = element_state.unwrap();

                    let paint_start = window.paint_index();
                    let opacity = window.element_opacity();
                    let halo = window.text_halo();
                    let ink = window.text_ink();

                    // Prepaint can only predict the opacity paint applies: an ancestor's
                    // hover or drag-over style depends on this frame's hit test, which
                    // isn't known until prepaint finishes. The key records what was
                    // actually painted, and output replayed under a different opacity is
                    // redrawn on the next frame.
                    if let Some(element) = element {
                        let refreshing = mem::replace(&mut window.refreshing, true);
                        let ((), accessed_entities) =
                            cx.detect_accessed_entities(|cx| element.paint(window, cx));
                        element_state.accessed_entities.extend(accessed_entities);
                        window.refreshing = refreshing;
                        element_state.cache_key.opacity = opacity;
                        element_state.cache_key.halo = halo;
                        element_state.cache_key.ink = ink;
                    } else {
                        window.reuse_paint(element_state.paint_range.clone());
                        if !same_opacity(element_state.cache_key.opacity, opacity, faint)
                            || element_state.cache_key.halo != halo
                            || element_state.cache_key.ink != ink
                        {
                            window.request_animation_frame();
                        }
                    }

                    let paint_end = window.paint_index();
                    element_state.paint_range = paint_start..paint_end;
                    if redraw_on_reads {
                        for entity in &element_state.accessed_entities {
                            window
                                .next_frame
                                .view_accesses
                                .entry(*entity)
                                .or_default()
                                .push(entity_id);
                        }
                    }

                    ((), element_state)
                },
            )
        } else {
            element.as_mut().unwrap().paint(window, cx);
        }
    });
}

#[inline(never)]
fn paint_component(
    name: &'static str,
    element: &mut Option<AnyElement>,
    window: &mut Window,
    cx: &mut App,
) {
    window.with_id(ElementId::Name(name.into()), |window| {
        element.as_mut().unwrap().paint(window, cx);
    });
}
