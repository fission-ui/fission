//! Opt-in handling of the AppKit application reopen Apple event.

use anyhow::{anyhow, bail, Result};
use fission_test_driver::TestEvent;
use objc::declare::ClassDecl;
use objc::rc::autoreleasepool;
use objc::runtime::{Class, Object, Sel};
use objc::{class, msg_send, sel, sel_impl};
use std::cell::Cell;
use std::ffi::c_void;
use std::ptr::{self, NonNull};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use winit::event_loop::EventLoopProxy;

const CORE_EVENT_CLASS: u32 = u32::from_be_bytes(*b"aevt");
const REOPEN_EVENT_ID: u32 = u32::from_be_bytes(*b"rapp");
pub(crate) const LOG_TARGET: &str = "fission.macos.reopen";

#[link(name = "AppKit", kind = "framework")]
extern "C" {
    static NSApplicationWillFinishLaunchingNotification: *mut Object;
}

struct State {
    proxy: EventLoopProxy<TestEvent>,
    pending: Arc<AtomicBool>,
    registered: Cell<bool>,
}

/// Keeps the receiver and its state alive on the Winit event loop's main thread.
/// This deliberately does not install or inspect the NSApplication delegate.
pub(crate) struct Registration {
    receiver: NonNull<Object>,
    state: Rc<State>,
}

impl Registration {
    pub(crate) fn install(
        proxy: EventLoopProxy<TestEvent>,
        pending: Arc<AtomicBool>,
    ) -> Result<Self> {
        // Winit has already created NSApplication and enforced the main-thread
        // requirement, but has not started running AppKit.
        autoreleasepool(|| unsafe {
            if !is_main_thread() {
                bail!("macOS reopen registration requires the application main thread");
            }
            let state = Rc::new(State {
                proxy,
                pending,
                registered: Cell::new(false),
            });
            let receiver: *mut Object = msg_send![receiver_class(), new];
            let receiver = NonNull::new(receiver)
                .ok_or_else(|| anyhow!("could not allocate the macOS reopen receiver"))?;
            (*receiver.as_ptr()).set_ivar(
                "_fissionState",
                Rc::as_ptr(&state).cast_mut().cast::<c_void>(),
            );

            let app: *mut Object = msg_send![class!(NSApplication), sharedApplication];
            let center: *mut Object = msg_send![class!(NSNotificationCenter), defaultCenter];
            let _: () = msg_send![center,
                addObserver: receiver.as_ptr()
                selector: sel!(fissionWillFinishLaunching:)
                name: NSApplicationWillFinishLaunchingNotification
                object: app
            ];

            Ok(Self { receiver, state })
        })
    }
}

impl Drop for Registration {
    fn drop(&mut self) {
        autoreleasepool(|| unsafe {
            let receiver = self.receiver.as_ptr();
            (*receiver).set_ivar("_fissionState", ptr::null_mut::<c_void>());
            let center: *mut Object = msg_send![class!(NSNotificationCenter), defaultCenter];
            let _: () = msg_send![center, removeObserver: receiver];
            if self.state.registered.get() {
                let manager: *mut Object =
                    msg_send![class!(NSAppleEventManager), sharedAppleEventManager];
                let _: () = msg_send![manager,
                    removeEventHandlerForEventClass: CORE_EVENT_CLASS andEventID: REOPEN_EVENT_ID
                ];
            }
            let _: () = msg_send![receiver, release];
        })
    }
}

fn receiver_class() -> &'static Class {
    static CLASS: OnceLock<&'static Class> = OnceLock::new();
    CLASS.get_or_init(|| {
        let mut decl = ClassDecl::new("FissionMacosReopenReceiver", class!(NSObject))
            .expect("register FissionMacosReopenReceiver");
        decl.add_ivar::<*mut c_void>("_fissionState");
        unsafe {
            decl.add_method(
                sel!(fissionWillFinishLaunching:),
                will_finish_launching as extern "C" fn(&Object, Sel, *mut Object),
            );
            decl.add_method(
                sel!(fissionHandleReopen:withReplyEvent:),
                handle_reopen as extern "C" fn(&Object, Sel, *mut Object, *mut Object),
            );
        }
        decl.register()
    })
}

unsafe fn is_main_thread() -> bool {
    let is_main: objc::runtime::BOOL = msg_send![class!(NSThread), isMainThread];
    is_main != objc::runtime::NO
}

extern "C" fn will_finish_launching(receiver: &Object, _cmd: Sel, _notification: *mut Object) {
    unsafe {
        if !is_main_thread() {
            return;
        }
        let state = (*receiver.get_ivar::<*mut c_void>("_fissionState")).cast::<State>();
        let Some(state) = state.as_ref() else { return };
        if state.registered.replace(true) {
            return;
        }
        let manager: *mut Object = msg_send![class!(NSAppleEventManager), sharedAppleEventManager];
        let receiver = ptr::from_ref(receiver).cast_mut();
        let _: () = msg_send![manager,
            setEventHandler: receiver
            andSelector: sel!(fissionHandleReopen:withReplyEvent:)
            forEventClass: CORE_EVENT_CLASS
            andEventID: REOPEN_EVENT_ID
        ];
        log::debug!(target: LOG_TARGET, "registered");
    }
}

extern "C" fn handle_reopen(receiver: &Object, _cmd: Sel, event: *mut Object, _reply: *mut Object) {
    unsafe {
        if !is_main_thread() {
            return;
        }
        let state = (*receiver.get_ivar::<*mut c_void>("_fissionState")).cast::<State>();
        let Some(state) = state.as_ref() else { return };
        if !event.is_null() && log::log_enabled!(target: LOG_TARGET, log::Level::Debug) {
            let class: u32 = msg_send![event, eventClass];
            let id: u32 = msg_send![event, eventID];
            log::debug!(target: LOG_TARGET, "received {class:08x}/{id:08x}");
        }
        if !state.pending.swap(true, Ordering::Relaxed) {
            let _ = state.proxy.send_event(TestEvent::Wake);
        }
    }
}
