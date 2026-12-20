//! The first visible logo must depend on both startup dispatch and an async
//! completion. Don't use a timer, animation or user event to drive this probe.
use crate::{SmokeState, FISSION_LOGO_PNG};
use fission::prelude::*;

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) enum Startup {
    #[default]
    Loading,
    Ready,
    Failed,
}

pub(crate) struct CheckLogo;

impl JobSpec for CheckLogo {
    type Request = ();
    type Ok = ();
    type Err = ();
    const NAME: &'static str = "mobile-smoke.check-logo";
}

pub(crate) const CHECK_LOGO: JobRef<CheckLogo> = JobRef::new(CheckLogo::NAME);

pub(crate) async fn check_logo(_: (), _: JobCtx) -> Result<(), ()> {
    FISSION_LOGO_PNG
        .starts_with(b"\x89PNG\r\n\x1a\n")
        .then_some(())
        .ok_or(())
}

#[fission_reducer(StartProbe)]
pub(crate) fn start_probe(_state: &mut SmokeState, cx: &mut ReducerContext<SmokeState>) {
    let done = cx.effects.bind(LogoChecked, reduce!(logo_checked));
    cx.effects
        .app(CHECK_LOGO, ())
        .on_ok(done.clone())
        .on_err(done);
}

#[fission_reducer(LogoChecked)]
fn logo_checked(state: &mut SmokeState, cx: &mut ReducerContext<SmokeState>) {
    state.startup = if cx.input.job_ok(CHECK_LOGO).is_some() {
        Startup::Ready
    } else {
        Startup::Failed
    };
}
