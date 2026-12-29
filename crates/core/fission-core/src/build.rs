use crate::{build_context::BuildCtx, GlobalState, View};
use std::any::{type_name, Any, TypeId};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::marker::PhantomData;

type NextPortalSeq = unsafe fn(*mut ()) -> u64;
type RegisterRuntimeReducer = unsafe fn(*mut (), crate::ActionId, crate::BoxedReducer);

struct BuildScope {
    state_type: TypeId,
    state_name: &'static str,
    ctx: *mut (),
    view: *const (),
    resources: *mut crate::registry::ResourceRegistry,
    motion_declarations: *mut Vec<crate::motion::MotionDeclaration>,
    /// Only the immediately preceding registration is needed for the typical
    /// convert-then-assign-ID path. Never carry it across build passes.
    last_motion_owner: Option<crate::WidgetId>,
    video_nodes: *mut Vec<crate::registry::VideoRegistration>,
    web_nodes: *mut Vec<crate::registry::WebRegistration>,
    portals: *mut Vec<crate::registry::PortalEntry>,
    route_outcome: *mut Option<crate::RouteBuildOutcome>,
    next_portal_seq: NextPortalSeq,
    register_runtime_reducer: RegisterRuntimeReducer,
    runtime: *const crate::RuntimeState,
    env: *const crate::Env,
    layout: Option<*const crate::LayoutSnapshot>,
    local_state_ordinals: HashMap<(crate::WidgetId, &'static str, &'static str), usize>,
    local_state_seen: HashSet<crate::state::LocalStateKey>,
    widget_id_stack: Vec<WidgetOwner>,
    identity_stack: Vec<crate::WidgetId>,
    /// Next implicit identity ordinal for each parent identity and widget kind.
    implicit_widget_seq: HashMap<(u128, u32, u128), u32>,
    providers: HashMap<TypeId, Vec<Box<dyn Any + Send + Sync>>>,
}

#[derive(Clone, Copy)]
struct WidgetOwner {
    id: crate::WidgetId,
    conversion: Option<&'static str>,
}

thread_local! {
    static BUILD_SCOPES: RefCell<Vec<BuildScope>> = const { RefCell::new(Vec::new()) };
}

#[derive(Debug)]
pub struct BuildCtxHandle<S: GlobalState> {
    _state: PhantomData<fn() -> S>,
}

impl<S: GlobalState> Clone for BuildCtxHandle<S> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<S: GlobalState> Copy for BuildCtxHandle<S> {}

#[derive(Debug)]
pub struct ViewHandle<S: GlobalState> {
    _state: PhantomData<fn() -> S>,
}

impl<S: GlobalState> Clone for ViewHandle<S> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<S: GlobalState> Copy for ViewHandle<S> {}

#[doc(hidden)]
pub fn enter<S, R>(ctx: &mut BuildCtx<S>, view: &View<'_, S>, f: impl FnOnce() -> R) -> R
where
    S: GlobalState,
{
    enter_with_root(ctx, view, crate::WidgetId::app_root(), f)
}

/// Runs an authoring pass beneath a deterministic application mount identity.
///
/// First-party shells use this to pass their configured root. Embedders hosting
/// multiple independent trees in one runtime must provide distinct root ids.
#[doc(hidden)]
pub fn enter_with_root<S, R>(
    ctx: &mut BuildCtx<S>,
    view: &View<'_, S>,
    root_id: crate::WidgetId,
    f: impl FnOnce() -> R,
) -> R
where
    S: GlobalState,
{
    BUILD_SCOPES.with(|scopes| {
        // SAFETY: ctx is live and exclusively borrowed until the scope is popped.
        // Project its fields from the same raw pointer as the typed handle. New
        // mutable reborrows of the fields could invalidate the stored ctx pointer.
        let ctx = ctx as *mut BuildCtx<S>;
        scopes.borrow_mut().push(BuildScope {
            state_type: TypeId::of::<S>(),
            state_name: type_name::<S>(),
            ctx: ctx.cast::<()>(),
            view: (view as *const View<'_, S>).cast::<()>(),
            resources: unsafe { &raw mut (*ctx).resources },
            motion_declarations: unsafe { &raw mut (*ctx).motion_declarations },
            last_motion_owner: None,
            video_nodes: unsafe { &raw mut (*ctx).video_nodes },
            web_nodes: unsafe { &raw mut (*ctx).web_nodes },
            portals: unsafe { &raw mut (*ctx).portals },
            route_outcome: unsafe { &raw mut (*ctx).route_outcome },
            next_portal_seq: next_portal_seq::<S>,
            register_runtime_reducer: register_runtime_reducer::<S>,
            runtime: view.runtime(),
            env: view.env(),
            layout: view
                .layout()
                .map(|layout| layout as *const crate::LayoutSnapshot),
            local_state_ordinals: HashMap::new(),
            local_state_seen: HashSet::new(),
            widget_id_stack: Vec::new(),
            identity_stack: vec![root_id],
            implicit_widget_seq: HashMap::new(),
            providers: HashMap::new(),
        });
    });

    struct PopGuard;
    impl Drop for PopGuard {
        fn drop(&mut self) {
            BUILD_SCOPES.with(|scopes| {
                let mut scopes = scopes.borrow_mut();
                let Some(scope) = scopes.pop() else {
                    return;
                };
                if scopes.is_empty() {
                    unsafe {
                        (*scope.runtime)
                            .local_widget_state
                            .retain_active(&scope.local_state_seen);
                    }
                } else if let Some(parent) = scopes.last_mut() {
                    parent.local_state_seen.extend(scope.local_state_seen);
                }
            });
        }
    }

    let _guard = PopGuard;
    f()
}

unsafe fn next_portal_seq<S: GlobalState>(ctx: *mut ()) -> u64 {
    let ctx = unsafe { &mut *ctx.cast::<BuildCtx<S>>() };
    ctx.portal_seq_for_scoped_build()
}

unsafe fn register_runtime_reducer<S: GlobalState>(
    ctx: *mut (),
    action_id: crate::ActionId,
    reducer: crate::BoxedReducer,
) {
    let ctx = unsafe { &mut *ctx.cast::<BuildCtx<S>>() };
    ctx.register_runtime_reducer(action_id, reducer);
}

pub(crate) fn resolve_local_state<T>(
    component: &'static str,
    field: &'static str,
    make_default: impl FnOnce() -> T,
) -> crate::StateField<T>
where
    T: Clone + Send + Sync + 'static,
{
    let (runtime, key) = BUILD_SCOPES.with(|scopes| {
        let mut scopes = scopes.borrow_mut();
        let Some(scope) = scopes.last_mut() else {
            panic!(
                "Fission local widget state field `{}` on `{}` was accessed outside an active build pass",
                field, component
            );
        };

        let key_path = scope
            .identity_stack
            .iter()
            .map(|id| id.as_u128().to_string())
            .collect::<Vec<_>>();
        let identity = scope
            .identity_stack
            .last()
            .copied()
            .unwrap_or_else(crate::WidgetId::app_root);
        if scope.widget_id_stack.last().map(|owner| owner.id) == Some(identity)
            && scope.identity_stack.len() > 1
        {
            let parent = scope.identity_stack[scope.identity_stack.len() - 2];
            scope
                .local_state_ordinals
                .entry((parent, component, field))
                .and_modify(|next| *next += 1)
                .or_insert(0);
        }
        let next = scope
            .local_state_ordinals
            .entry((identity, component, field))
            .and_modify(|next| *next += 1)
            .or_insert(0);
        let ordinal = *next;
        let key = crate::state::LocalStateKey::new_scoped(component, field, key_path, ordinal);
        if !scope.local_state_seen.insert(key.clone()) {
            panic!(
                "Duplicate Fission local widget state identity for `{}` on `{}`.",
                field, component
            );
        }
        (scope.runtime, key)
    });
    let value = unsafe { &*runtime }
        .local_widget_state
        .get_or_insert_with(key.clone(), make_default);
    crate::StateField::resolved(key, value)
}

pub fn with_widget_id<R>(id: crate::WidgetId, f: impl FnOnce() -> R) -> R {
    with_owner(
        WidgetOwner {
            id,
            conversion: None,
        },
        f,
    )
}

pub(crate) fn with_widget_conversion<W, R>(id: crate::WidgetId, f: impl FnOnce() -> R) -> R {
    with_owner(
        WidgetOwner {
            id,
            conversion: Some(type_name::<W>()),
        },
        f,
    )
}

fn with_owner<R>(owner: WidgetOwner, f: impl FnOnce() -> R) -> R {
    let pushed = BUILD_SCOPES.with(|scopes| {
        let mut scopes = scopes.borrow_mut();
        if let Some(scope) = scopes.last_mut() {
            scope.widget_id_stack.push(owner);
            scope.identity_stack.push(owner.id);
            true
        } else {
            false
        }
    });

    struct PopGuard(bool);
    impl Drop for PopGuard {
        fn drop(&mut self) {
            if self.0 {
                BUILD_SCOPES.with(|scopes| {
                    if let Some(scope) = scopes.borrow_mut().last_mut() {
                        scope.widget_id_stack.pop();
                        scope.identity_stack.pop();
                    }
                });
            }
        }
    }

    let _guard = PopGuard(pushed);
    f()
}

/// Runs widget conversion without inheriting an enclosing explicit widget ID.
///
/// Authoring layers use this when a concrete widget already carries its own
/// explicit ID. Structural identity remains active, while `current_widget_id`
/// behaves exactly as it does for a directly converted widget value.
#[doc(hidden)]
pub fn without_widget_id<R>(f: impl FnOnce() -> R) -> R {
    let saved = BUILD_SCOPES.with(|scopes| {
        scopes
            .borrow_mut()
            .last_mut()
            .map(|scope| std::mem::take(&mut scope.widget_id_stack))
    });

    struct RestoreGuard(Option<Vec<WidgetOwner>>);
    impl Drop for RestoreGuard {
        fn drop(&mut self) {
            if let Some(saved) = self.0.take() {
                BUILD_SCOPES.with(|scopes| {
                    if let Some(scope) = scopes.borrow_mut().last_mut() {
                        scope.widget_id_stack = saved;
                    }
                });
            }
        }
    }

    let _guard = RestoreGuard(saved);
    f()
}

/// Runs child construction beneath an automatically derived structural scope.
///
/// The scope participates in local-state identity but is not an explicit
/// application-visible widget id.
#[doc(hidden)]
pub fn with_implicit_widget_id<R>(id: crate::WidgetId, f: impl FnOnce() -> R) -> R {
    let pushed = BUILD_SCOPES.with(|scopes| {
        let mut scopes = scopes.borrow_mut();
        if let Some(scope) = scopes.last_mut() {
            scope.identity_stack.push(id);
            true
        } else {
            false
        }
    });

    struct PopGuard(bool);
    impl Drop for PopGuard {
        fn drop(&mut self) {
            if self.0 {
                BUILD_SCOPES.with(|scopes| {
                    if let Some(scope) = scopes.borrow_mut().last_mut() {
                        scope.identity_stack.pop();
                    }
                });
            }
        }
    }

    let _guard = PopGuard(pushed);
    f()
}

/// Returns the current structural identity used by authoring helpers.
#[doc(hidden)]
pub fn current_identity() -> Option<crate::WidgetId> {
    BUILD_SCOPES.with(|scopes| {
        scopes
            .borrow()
            .last()
            .and_then(|scope| scope.identity_stack.last().copied())
    })
}

/// Derives a stable scope for one invocation of `widgets!`.
#[doc(hidden)]
pub fn collection_scope(file: &str, line: u32, column: u32) -> crate::WidgetId {
    let parent = current_identity().unwrap_or_else(crate::WidgetId::app_root);
    crate::WidgetId::scoped_location(parent.as_u128(), file, line, column)
}

// An implicit child scope (Compose component, slot, responsive branch or
// widgets! element) is structurally nested, not another owner of this ID.
fn current_owner() -> Option<WidgetOwner> {
    BUILD_SCOPES.with(|scopes| {
        let scopes = scopes.borrow();
        let scope = scopes.last()?;
        let owner = *scope.widget_id_stack.last()?;
        (scope.identity_stack.last() == Some(&owner.id)).then_some(owner)
    })
}

pub fn current_widget_id() -> Option<crate::WidgetId> {
    current_owner().map(|owner| owner.id)
}

/// Only the root control being converted may bind its motion to the final ID.
/// A calendar's buttons, for example, are inside its conversion but are not
/// the calendar. The type name is local to this call, never a persistent key;
/// WidgetIdExt also supports borrowed values which have no static TypeId.
#[doc(hidden)]
pub fn converting_widget_id<W>() -> Option<crate::WidgetId> {
    current_owner()
        .filter(|owner| owner.conversion == Some(type_name::<W>()))
        .map(|owner| owner.id)
}

/// Allocates the next deterministic identity for a composed widget in the
/// active authoring scope.
///
/// Framework crates use a stable, widget-specific `salt` so independently
/// composed controls cannot consume one another's identity namespace.
#[doc(hidden)]
pub fn next_implicit_widget_id(salt: u32) -> Option<crate::WidgetId> {
    next_implicit_widget_id_for(salt, None)
}

/// Allocates an implicit identity for a widget that dispatches `action` when used.
///
/// Implicit identities count in build order, so without a discriminator every button under one
/// parent shares a count and a longer list built first shifts the identity of each button after
/// it: focus, hover and motion then land on a different control. Counting per action type keeps
/// a button's identity tied to what it does, so only buttons of the same action affect it.
#[doc(hidden)]
pub fn next_implicit_widget_id_for(
    salt: u32,
    action: Option<&crate::ActionEnvelope>,
) -> Option<crate::WidgetId> {
    let discriminator = action.map(|action| action.id.as_u128()).unwrap_or(0);
    BUILD_SCOPES.with(|scopes| {
        let mut scopes = scopes.borrow_mut();
        let scope = scopes.last_mut()?;
        let parent = scope
            .identity_stack
            .last()
            .map(|id| id.as_u128())
            .unwrap_or(0x1337_C0DE_0000_0000);
        // Each parent and widget kind counts separately, so a widget's identity does not shift
        // when a widget of another kind, or under another parent, is built before it.
        let next = scope
            .implicit_widget_seq
            .entry((parent, salt, discriminator))
            .or_insert(0);
        let sequence = *next;
        *next = next.wrapping_add(1);
        if discriminator == 0 {
            return Some(crate::WidgetId::derived(parent, &[salt, sequence]));
        }
        let parts = [
            (discriminator >> 96) as u32,
            (discriminator >> 64) as u32,
            (discriminator >> 32) as u32,
            discriminator as u32,
        ];
        Some(crate::WidgetId::derived(
            parent,
            &[salt, parts[0], parts[1], parts[2], parts[3], sequence],
        ))
    })
}

pub fn provide<T, R>(value: T, f: impl FnOnce() -> R) -> R
where
    T: Clone + Send + Sync + 'static,
{
    BUILD_SCOPES.with(|scopes| {
        let mut scopes = scopes.borrow_mut();
        let Some(scope) = scopes.last_mut() else {
            panic!(
                "Fission build provider `{}` was installed outside an active build pass",
                type_name::<T>()
            );
        };
        scope
            .providers
            .entry(TypeId::of::<T>())
            .or_default()
            .push(Box::new(value));
    });

    struct PopGuard<T: 'static> {
        _provider: PhantomData<T>,
    }
    impl<T: 'static> Drop for PopGuard<T> {
        fn drop(&mut self) {
            BUILD_SCOPES.with(|scopes| {
                if let Some(scope) = scopes.borrow_mut().last_mut() {
                    let provider_type = TypeId::of::<T>();
                    if let Some(values) = scope.providers.get_mut(&provider_type) {
                        values.pop();
                        if values.is_empty() {
                            scope.providers.remove(&provider_type);
                        }
                    }
                }
            });
        }
    }

    let _guard = PopGuard::<T> {
        _provider: PhantomData,
    };
    f()
}

pub fn try_read<T>() -> Option<T>
where
    T: Clone + Send + Sync + 'static,
{
    BUILD_SCOPES.with(|scopes| {
        let scopes = scopes.borrow();
        scopes.iter().rev().find_map(|scope| {
            scope
                .providers
                .get(&TypeId::of::<T>())
                .and_then(|values| values.last())
                .and_then(|value| value.downcast_ref::<T>())
                .cloned()
        })
    })
}

pub fn read<T>() -> T
where
    T: Clone + Send + Sync + 'static,
{
    try_read::<T>().unwrap_or_else(|| {
        panic!(
            "Fission build provider `{}` was not found in the active build scope",
            type_name::<T>()
        )
    })
}

pub fn current<S>() -> (BuildCtxHandle<S>, ViewHandle<S>)
where
    S: GlobalState,
{
    assert_current_scope::<S>();
    (
        BuildCtxHandle {
            _state: PhantomData,
        },
        ViewHandle {
            _state: PhantomData,
        },
    )
}

/// Registers a portal when a build pass is active, returning whether it was registered.
///
/// Framework widgets use this to lift a surface such as an open context menu above all content.
/// Outside a build pass, for example when a widget is lowered directly, nothing is registered and
/// the caller keeps rendering the surface in place.
pub fn try_register_portal(
    layer: crate::PortalLayer,
    id: Option<crate::WidgetId>,
    node: crate::Widget,
) -> bool {
    let target = BUILD_SCOPES.with(|scopes| {
        scopes
            .borrow()
            .last()
            .map(|scope| (scope.ctx, scope.portals, scope.next_portal_seq))
    });
    let Some((ctx, portals, next_portal_seq)) = target else {
        return false;
    };
    unsafe {
        let seq = next_portal_seq(ctx);
        (*portals).push(crate::registry::PortalEntry {
            layer,
            seq,
            id,
            anchor: None,
            node,
        });
    }
    true
}

/// Whether the current build pass has already registered a portal with `id`.
///
/// A widget that can be built more than once in a pass, such as a drag source that appears in
/// several alternative panels, uses this to register its shared surface once.
pub fn portal_is_registered(id: crate::WidgetId) -> bool {
    BUILD_SCOPES.with(|scopes| {
        scopes.borrow().last().is_some_and(|scope| unsafe {
            (*scope.portals).iter().any(|entry| entry.id == Some(id))
        })
    })
}

pub fn try_register_video(registration: crate::registry::VideoRegistration) {
    let video_nodes =
        BUILD_SCOPES.with(|scopes| scopes.borrow().last().map(|scope| scope.video_nodes));
    if let Some(video_nodes) = video_nodes {
        unsafe {
            (*video_nodes).push(registration);
        }
    }
}

pub fn try_register_motion(declaration: crate::motion::MotionDeclaration) {
    let registration = BUILD_SCOPES.with(|scopes| {
        scopes.borrow().last().map(|scope| {
            (scope.motion_declarations, unsafe {
                (&*scope.env).motion_preference
            })
        })
    });
    if let Some((motion_declarations, preference)) = registration {
        unsafe {
            (*motion_declarations).push(declaration.resolve_for_preference(preference));
        }
    }
}

/// Returns whether a control needs to emit its motion declarations. A widget
/// converted before this pass still needs registration, even if its ID matches.
pub(crate) fn begin_motion_registration(
    id: crate::WidgetId,
    previous: Option<crate::WidgetId>,
    previous_part: Option<crate::WidgetId>,
) -> bool {
    BUILD_SCOPES.with(|scopes| {
        let mut scopes = scopes.borrow_mut();
        let Some(scope) = scopes.last_mut() else {
            return false;
        };
        if previous == Some(id) && scope.last_motion_owner == Some(id) {
            return false;
        }
        scope.last_motion_owner = Some(id);
        if let Some(previous) = previous {
            // SAFETY: the active build owns this vector for the scope's lifetime.
            unsafe {
                (*scope.motion_declarations).retain(|declaration| {
                    declaration.id != previous && Some(declaration.id) != previous_part
                });
            }
        }
        true
    })
}

pub fn try_current_runtime_state() -> Option<&'static crate::RuntimeState> {
    BUILD_SCOPES.with(|scopes| {
        scopes
            .borrow()
            .last()
            .map(|scope| unsafe { &*scope.runtime })
    })
}

pub(crate) fn try_current_env() -> Option<&'static crate::Env> {
    BUILD_SCOPES.with(|scopes| scopes.borrow().last().map(|scope| unsafe { &*scope.env }))
}

fn requested_common_scope<S: GlobalState>() -> bool {
    TypeId::of::<S>() == TypeId::of::<()>()
}

fn assert_current_scope<S: GlobalState>() {
    BUILD_SCOPES.with(|scopes| {
        let scopes = scopes.borrow();
        if requested_common_scope::<S>() {
            if scopes.is_empty() {
                panic!(
                    "Fission build context for `{}` requested outside an active build pass",
                    type_name::<S>()
                );
            }
            return;
        }

        let Some(scope) = scopes
            .iter()
            .rev()
            .find(|scope| scope.state_type == TypeId::of::<S>())
        else {
            panic!(
                "Fission build context for `{}` requested outside an active build pass",
                type_name::<S>()
            );
        };
        let _ = scope.state_name;
    });
}

fn exact_scope_index<S: GlobalState>(scopes: &[BuildScope]) -> Option<usize> {
    scopes
        .iter()
        .enumerate()
        .rev()
        .find_map(|(index, scope)| (scope.state_type == TypeId::of::<S>()).then_some(index))
}

impl<S: GlobalState> BuildCtxHandle<S> {
    fn with_exact_ctx<R>(&self, f: impl FnOnce(&mut BuildCtx<S>) -> R) -> R {
        let ctx = BUILD_SCOPES.with(|scopes| {
            let scopes = scopes.borrow();
            let Some(index) = exact_scope_index::<S>(&scopes) else {
                panic!(
                    "Fission build context for `{}` requested outside an active build pass",
                    type_name::<S>()
                );
            };
            scopes[index].ctx.cast::<BuildCtx<S>>()
        });
        // Build scopes are entered and exited synchronously by the shell.
        // Handles only resolve while that scope is active, so this raw
        // pointer never outlives the build pass that created it.
        unsafe { f(&mut *ctx) }
    }

    /// Binds an action payload to one handler per action type in this build.
    ///
    /// Repeated bindings retain distinct payloads but share the first handler
    /// registered for that [`crate::ActionId`]. Use [`Self::register`] for
    /// intentional multicast handling.
    pub fn bind<A, H>(&self, action: A, handler: H) -> crate::ActionEnvelope
    where
        A: crate::Action,
        H: crate::registry::IntoHandler<S, A> + Send + Sync + 'static,
    {
        self.with_exact_ctx(|ctx| ctx.bind(action, handler))
    }

    /// Binds an action to one semantic control instance.
    ///
    /// Unlike [`Self::bind`], handlers with the same action payload type are
    /// isolated by the owning widget and semantic name. The framework derives
    /// the effective action ID and always includes the action type.
    pub fn bind_scoped<A, H>(
        &self,
        owner: crate::WidgetId,
        name: &str,
        action: A,
        handler: H,
    ) -> crate::ActionEnvelope
    where
        A: crate::Action,
        H: crate::registry::IntoHandler<S, A> + Send + Sync + 'static,
    {
        self.with_exact_ctx(|ctx| ctx.bind_scoped(owner, name, action, handler))
    }

    pub fn register<A, H>(&self, handler: H)
    where
        A: crate::Action,
        H: crate::registry::IntoHandler<S, A> + Send + Sync + 'static,
    {
        self.with_exact_ctx(|ctx| ctx.register::<A, H>(handler));
    }

    /// Binds a reducer to one retained local-state field.
    ///
    /// Effects emitted here use the runtime's request IDs, but `Effects::bind`
    /// cannot create completion reducers for this field: that API binds app
    /// state, not a retained field's owner/key. Bind a local continuation during
    /// the build with `bind_local` and pass its action to `on_ok` or `on_err`.
    pub fn bind_local<T, A, H>(
        &self,
        action: A,
        field: crate::StateField<T>,
        handler: H,
    ) -> crate::ActionEnvelope
    where
        T: crate::GlobalState + Clone + 'static,
        A: crate::Action,
        H: crate::registry::IntoHandler<T, A> + Send + Sync + 'static,
    {
        let action_id = field.action_id::<A>();
        let field_key = field.key().clone();
        let reducer: crate::BoxedReducer = Box::new(
            move |app_states,
                  envelope: &crate::ActionEnvelope,
                  _target,
                  _effects,
                  _input,
                  _callback_registry,
                  next_req_id|
                  -> anyhow::Result<()> {
                let action: A = envelope
                    .decode_for_handler(_input)
                    .map_err(crate::registry::ActionDeserializationError::new)?;
                let Some(store) = app_states
                    .get_mut(&TypeId::of::<crate::state::LocalStateStore>())
                    .and_then(|state| state.downcast_mut::<crate::state::LocalStateStore>())
                else {
                    anyhow::bail!("Fission local widget state store is not registered in Runtime");
                };
                let mut effects_builder = crate::Effects::<T>::new_headless(*next_req_id);
                let mut reducer_ctx = crate::ReducerContext {
                    effects: &mut effects_builder,
                    input: _input,
                };
                store.update::<T>(&field_key, |value| {
                    handler.call(value, action, &mut reducer_ctx)
                })?;
                *next_req_id = effects_builder.next_request_id();
                _effects.extend(effects_builder.out);
                Ok(())
            },
        );

        let (ctx, register_runtime_reducer) = BUILD_SCOPES.with(|scopes| {
            let scopes = scopes.borrow();
            let Some(scope) = scopes.last() else {
                panic!(
                    "Fission build context for `{}` requested outside an active build pass",
                    type_name::<S>()
                );
            };
            (scope.ctx, scope.register_runtime_reducer)
        });
        unsafe {
            register_runtime_reducer(ctx, action_id, reducer);
        }

        crate::ActionEnvelope {
            id: action_id,
            payload: action.encode(),
        }
    }

    pub fn register_motion(&self, declaration: crate::motion::MotionDeclaration) {
        let (motion_declarations, preference) = BUILD_SCOPES.with(|scopes| {
            let scopes = scopes.borrow();
            let Some(scope) = scopes.last() else {
                panic!(
                    "Fission build context for `{}` requested outside an active build pass",
                    type_name::<S>()
                );
            };
            (scope.motion_declarations, unsafe {
                (&*scope.env).motion_preference
            })
        });
        unsafe {
            (*motion_declarations).push(declaration.resolve_for_preference(preference));
        }
    }

    /// Declares that the authored widget tree depends on a scroll node's offset.
    ///
    /// Use this when a custom component reads `view.runtime().scroll.get_offset`
    /// to virtualize or otherwise change its composed children. The Winit shell
    /// rebuilds the authored tree when a declared scroll offset changes; ordinary
    /// scroll views continue using compositor-only translation.
    pub fn mark_scroll_build_dependency(&self, scroll_id: crate::WidgetId) {
        self.with_exact_ctx(|ctx| ctx.mark_scroll_build_dependency(scroll_id));
    }

    /// Opts a TextInput into an observable scroll snapshot keyed by its public ID.
    ///
    /// Call this while composing the widget tree when a component reads
    /// `view.runtime().text_input_scroll` to update content as the input scrolls.
    /// The shell resolves the input ID to its internal scroll node and rebuilds
    /// the authored tree only when that scroll offset changes. Inputs that are
    /// not opted in retain compositor-only scrolling.
    pub fn mark_text_input_scroll_dependency(&self, input_id: crate::WidgetId) {
        self.with_exact_ctx(|ctx| ctx.mark_text_input_scroll_dependency(input_id));
    }

    pub fn register_video(&self, registration: crate::registry::VideoRegistration) {
        let video_nodes = BUILD_SCOPES.with(|scopes| {
            let scopes = scopes.borrow();
            let Some(scope) = scopes.last() else {
                panic!(
                    "Fission build context for `{}` requested outside an active build pass",
                    type_name::<S>()
                );
            };
            scope.video_nodes
        });
        unsafe {
            (*video_nodes).push(registration);
        }
    }

    pub fn register_web_view(&self, registration: crate::registry::WebRegistration) {
        let web_nodes = BUILD_SCOPES.with(|scopes| {
            let scopes = scopes.borrow();
            let Some(scope) = scopes.last() else {
                panic!(
                    "Fission build context for `{}` requested outside an active build pass",
                    type_name::<S>()
                );
            };
            scope.web_nodes
        });
        unsafe {
            (*web_nodes).push(registration);
        }
    }

    /// Declares the result of the active protected route for the host shell.
    pub fn declare_route_outcome(&self, outcome: crate::RouteBuildOutcome) {
        let route_outcome = BUILD_SCOPES.with(|scopes| {
            let scopes = scopes.borrow();
            let Some(scope) = scopes.last() else {
                panic!("protected route declared outside an active build pass");
            };
            scope.route_outcome
        });
        unsafe {
            match &*route_outcome {
                None => *route_outcome = Some(outcome),
                Some(current) if current == &outcome => {}
                Some(current) => panic!(
                    "conflicting protected-route outcomes in one build: {current:?} and {outcome:?}"
                ),
            }
        }
    }

    pub fn with_resources<R>(
        &self,
        f: impl FnOnce(&mut crate::registry::ResourceRegistry) -> R,
    ) -> R {
        let resources = BUILD_SCOPES.with(|scopes| {
            let scopes = scopes.borrow();
            let Some(scope) = scopes.last() else {
                panic!(
                    "Fission build context for `{}` requested outside an active build pass",
                    type_name::<S>()
                );
            };
            scope.resources
        });
        unsafe { f(&mut *resources) }
    }

    pub fn register_portal(&self, node: crate::Widget) {
        self.register_portal_with_layer(crate::PortalLayer::Default, None, node);
    }

    pub fn register_portal_with_id(&self, id: crate::WidgetId, node: crate::Widget) {
        self.register_portal_with_layer(crate::PortalLayer::Default, Some(id), node);
    }

    pub fn register_portal_with_layer(
        &self,
        layer: crate::PortalLayer,
        id: Option<crate::WidgetId>,
        node: crate::Widget,
    ) {
        self.push_portal(layer, id, None, node);
    }

    /// Registers a portal positioned against `anchor`.
    ///
    /// Content is built before the widget that portals it, so a popup inside another popup's
    /// content registers first. Naming the anchor lets the popup be ordered after the portal
    /// that contains its anchor, so it draws above that portal and is dismissed before it.
    pub fn register_anchored_portal(
        &self,
        layer: crate::PortalLayer,
        id: Option<crate::WidgetId>,
        anchor: crate::WidgetId,
        node: crate::Widget,
    ) {
        self.push_portal(layer, id, Some(anchor), node);
    }

    fn push_portal(
        &self,
        layer: crate::PortalLayer,
        id: Option<crate::WidgetId>,
        anchor: Option<crate::WidgetId>,
        node: crate::Widget,
    ) {
        let (ctx, portals, next_portal_seq) = BUILD_SCOPES.with(|scopes| {
            let scopes = scopes.borrow();
            let Some(scope) = scopes.last() else {
                panic!(
                    "Fission build context for `{}` requested outside an active build pass",
                    type_name::<S>()
                );
            };
            (scope.ctx, scope.portals, scope.next_portal_seq)
        });
        unsafe {
            let seq = next_portal_seq(ctx);
            (*portals).push(crate::registry::PortalEntry {
                layer,
                seq,
                id,
                anchor,
                node,
            });
        }
    }

    pub fn video_controls(&self, target: crate::WidgetId) -> crate::registry::VideoControlCtx {
        self.with_exact_ctx(|ctx| ctx.video_controls(target))
    }
}

impl<S: GlobalState> ViewHandle<S> {
    fn with_common_scope<R>(&self, f: impl FnOnce(&BuildScope) -> R) -> R {
        BUILD_SCOPES.with(|scopes| {
            let scopes = scopes.borrow();
            let Some(scope) = scopes.last() else {
                panic!(
                    "Fission view for `{}` requested outside an active build pass",
                    type_name::<S>()
                );
            };
            f(scope)
        })
    }

    pub fn state(&self) -> &S {
        BUILD_SCOPES.with(|scopes| {
            let scopes = scopes.borrow();
            let Some(index) = exact_scope_index::<S>(&scopes) else {
                panic!(
                    "Fission view state for `{}` requested outside an active build pass",
                    type_name::<S>()
                );
            };
            unsafe { (*scopes[index].view.cast::<View<'_, S>>()).state }
        })
    }

    pub fn runtime(&self) -> &crate::RuntimeState {
        self.with_common_scope(|scope| unsafe { &*scope.runtime })
    }

    pub fn env(&self) -> &crate::Env {
        self.with_common_scope(|scope| unsafe { &*scope.env })
    }

    pub fn layout(&self) -> Option<&crate::LayoutSnapshot> {
        self.with_common_scope(|scope| unsafe { scope.layout.map(|layout| &*layout) })
    }

    pub fn theme(&self) -> &fission_theme::Theme {
        &self.env().theme
    }

    pub fn i18n(&self) -> &fission_i18n::I18nRegistry {
        &self.env().i18n
    }

    /// Returns the translation of `key` for the current locale, or `key` itself
    /// when the active translations do not define it.
    ///
    /// Falling back to the key keeps a missing translation visible and
    /// searchable instead of rendering an empty label.
    pub fn tr(&self, key: &str) -> String {
        self.env().tr(key)
    }

    pub fn get_rect(&self, id: crate::WidgetId) -> Option<crate::LayoutRect> {
        let node_id: fission_ir::WidgetId = id.into();
        self.layout()
            .and_then(|layout| layout.get_node_rect(node_id))
    }

    pub fn get_constraints(&self, id: crate::WidgetId) -> Option<crate::BoxConstraints> {
        let node_id: fission_ir::WidgetId = id.into();
        self.layout()
            .and_then(|layout| layout.get_node_constraints(node_id))
    }

    pub fn viewport_size(&self) -> crate::LayoutSize {
        self.env().viewport_size
    }

    pub fn select<R>(&self, selector: impl FnOnce(&S) -> R) -> R {
        selector(self.state())
    }

    pub fn select_with<T: crate::view::Selector<S>>(&self) -> T::Output {
        T::select(*self)
    }

    pub fn global(&self) -> <S as crate::view::FissionViewField>::View<'_>
    where
        S: crate::view::FissionViewField,
    {
        <S as crate::view::FissionViewField>::view_field(self.state())
    }

    pub fn motion_value(
        &self,
        widget_id: crate::WidgetId,
        property: crate::MotionPropertyId,
    ) -> crate::MotionValue {
        self.runtime()
            .motion
            .values
            .get(&(widget_id, property.clone()))
            .cloned()
            .unwrap_or_else(|| property.default_value())
    }

    pub fn motion_scalar(
        &self,
        widget_id: crate::WidgetId,
        property: crate::MotionPropertyId,
    ) -> f32 {
        self.runtime().motion.scalar_value(widget_id, property)
    }

    pub fn video_state(&self, widget_id: crate::WidgetId) -> Option<&crate::env::VideoState> {
        self.runtime().video.states.get(&widget_id)
    }
}
