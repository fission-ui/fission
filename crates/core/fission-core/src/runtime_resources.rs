use super::*;
use crate::async_runtime::ServiceStopPayload;
use crate::registry::{
    ResourcePolicy, RuntimeResourceDeclaration, RuntimeResourceKind, TimerMissedTickPolicy,
    TimerResource,
};
use crate::ResourceExecutionContext;

#[derive(Debug, Clone)]
enum ActiveResourceKind {
    Job,
    Service {
        service_name: String,
        slot_key: String,
    },
    Timer {
        interval_ms: u64,
        payload: Vec<u8>,
        on_tick: Option<ActionEnvelope>,
        next_fire_at: CurrentTime,
        missed_tick_policy: TimerMissedTickPolicy,
    },
}

#[derive(Debug, Clone)]
pub(super) struct ActiveResource {
    generation: u64,
    deps: Option<Vec<u8>>,
    policy: ResourcePolicy,
    kind: ActiveResourceKind,
}

impl Runtime {
    pub(super) fn tick_resource_timers(&mut self) -> Result<usize> {
        let now = self.clock().current_time();
        let mut ticks = Vec::new();

        for resource in self.active_resources.values_mut() {
            if let ActiveResourceKind::Timer {
                interval_ms,
                payload,
                on_tick,
                next_fire_at,
                missed_tick_policy,
            } = &mut resource.kind
            {
                let Some(action) = on_tick.clone() else {
                    continue;
                };

                let interval_ms = (*interval_ms).max(1);
                if now >= *next_fire_at {
                    match missed_tick_policy {
                        TimerMissedTickPolicy::CatchUp => {
                            while now >= *next_fire_at {
                                ticks.push((action.clone(), payload.clone()));
                                *next_fire_at = next_fire_at.saturating_add(interval_ms);
                            }
                        }
                        TimerMissedTickPolicy::Coalesce => {
                            ticks.push((action.clone(), payload.clone()));
                            // Deadline-style UI timers carry no value for old
                            // intervals. Skip elapsed deadlines before the
                            // current reducer can reconcile its next state.
                            let elapsed = now.saturating_sub(*next_fire_at);
                            let elapsed_intervals = (elapsed / interval_ms).saturating_add(1);
                            *next_fire_at = next_fire_at
                                .saturating_add(interval_ms.saturating_mul(elapsed_intervals));
                        }
                    }
                }
            }
        }

        let dispatched = ticks.len();
        for (action, payload) in ticks {
            self.dispatch_node_with_input(
                action,
                WidgetId::derived(0, &[0]),
                &ActionInput::TimerTick { payload },
            )?;
        }

        Ok(dispatched)
    }

    pub fn reconcile_resources(
        &mut self,
        declarations: Vec<RuntimeResourceDeclaration>,
    ) -> Result<()> {
        let now = self.clock().current_time();
        let mut existing = std::mem::take(&mut self.active_resources);
        let mut next = HashMap::new();

        for declaration in declarations {
            let key = declaration.key.clone();
            match existing.remove(&key) {
                Some(current)
                    if current.policy == declaration.policy
                        && current.deps == declaration.deps
                        && current.matches_kind(&declaration.kind) =>
                {
                    next.insert(key, current);
                }
                Some(current) if declaration.policy == ResourcePolicy::PreserveOnChange => {
                    next.insert(key, current);
                }
                Some(current) => {
                    self.stop_resource(&key, &current);
                    let replacement = self.start_resource(declaration, now);
                    next.insert(key, replacement);
                }
                None => {
                    let resource = self.start_resource(declaration, now);
                    next.insert(key, resource);
                }
            }
        }

        for (key, resource) in existing {
            self.stop_resource(&key, &resource);
        }

        self.active_resources = next;
        Ok(())
    }

    pub fn resource_generation(&self, key: &str) -> Option<u64> {
        self.active_resources
            .get(key)
            .map(|resource| resource.generation)
    }

    /// Monotonic runtime-clock deadline for the earliest active timer action.
    ///
    /// Shells use this to wake when a timer is due, even when the app has no
    /// animations or other work that would otherwise request another frame.
    pub fn next_timer_deadline(&self) -> Option<CurrentTime> {
        self.active_timer_deadlines()
            .map(|(_, deadline, _, _)| deadline)
            .min()
    }

    /// Scheduling metadata for shell frame traces. Never expose the payload.
    #[doc(hidden)]
    pub fn active_timer_deadlines(
        &self,
    ) -> impl Iterator<Item = (&str, CurrentTime, u64, TimerMissedTickPolicy)> {
        self.active_resources
            .iter()
            .filter_map(|(key, resource)| match &resource.kind {
                ActiveResourceKind::Timer {
                    on_tick: Some(_),
                    next_fire_at,
                    interval_ms,
                    missed_tick_policy,
                    ..
                } => Some((
                    key.as_str(),
                    *next_fire_at,
                    *interval_ms,
                    *missed_tick_policy,
                )),
                _ => None,
            })
    }

    pub fn is_resource_current(&self, resource: &ResourceExecutionContext) -> bool {
        self.resource_generation(&resource.key) == Some(resource.generation)
    }

    fn start_resource(
        &mut self,
        declaration: RuntimeResourceDeclaration,
        now: CurrentTime,
    ) -> ActiveResource {
        let generation = self.next_resource_generation;
        self.next_resource_generation += 1;

        let context = ResourceExecutionContext {
            key: declaration.key.clone(),
            generation,
        };

        let kind = match declaration.kind {
            RuntimeResourceKind::Job(mut job) => {
                job.effect.resource = Some(context);
                self.enqueue_effect(job.effect);
                ActiveResourceKind::Job
            }
            RuntimeResourceKind::Service(mut service) => {
                service.effect.resource = Some(context);
                let (service_name, slot_key) = match &service.effect.effect {
                    crate::Effect::StartService(payload) => {
                        (payload.service_name.clone(), payload.slot_key.clone())
                    }
                    _ => unreachable!("service resource must lower to StartService"),
                };
                self.enqueue_effect(service.effect);
                ActiveResourceKind::Service {
                    service_name,
                    slot_key,
                }
            }
            RuntimeResourceKind::Timer(timer) => self.start_timer_resource(timer, now),
        };

        ActiveResource {
            generation,
            deps: declaration.deps,
            policy: declaration.policy,
            kind,
        }
    }

    fn start_timer_resource(&self, timer: TimerResource, now: CurrentTime) -> ActiveResourceKind {
        let interval_ms = timer.interval_ms.max(1);
        ActiveResourceKind::Timer {
            interval_ms,
            payload: timer.payload,
            on_tick: timer.on_tick,
            next_fire_at: if timer.immediate {
                now
            } else {
                now.saturating_add(interval_ms)
            },
            missed_tick_policy: timer.missed_tick_policy,
        }
    }

    fn stop_resource(&mut self, key: &str, resource: &ActiveResource) {
        if let ActiveResourceKind::Service {
            service_name,
            slot_key,
        } = &resource.kind
        {
            self.enqueue_effect(EffectEnvelope {
                req_id: 0,
                effect: crate::Effect::StopService(ServiceStopPayload {
                    service_name: service_name.clone(),
                    slot_key: slot_key.clone(),
                }),
                on_ok: None,
                on_err: None,
                service_bindings: None,
                resource: Some(ResourceExecutionContext {
                    key: key.to_string(),
                    generation: resource.generation,
                }),
            });
        }
    }
}

impl ActiveResource {
    fn matches_kind(&self, kind: &RuntimeResourceKind) -> bool {
        match (&self.kind, kind) {
            (ActiveResourceKind::Job, RuntimeResourceKind::Job(_)) => true,
            (
                ActiveResourceKind::Timer {
                    missed_tick_policy: active_policy,
                    ..
                },
                RuntimeResourceKind::Timer(timer),
            ) => active_policy == &timer.missed_tick_policy,
            (ActiveResourceKind::Service { .. }, RuntimeResourceKind::Service(_)) => true,
            _ => false,
        }
    }
}
