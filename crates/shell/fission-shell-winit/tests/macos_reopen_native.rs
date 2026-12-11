//! A real Apple event round-trip on the AppKit main thread. The Platform
//! workflow runs this explicitly; ordinary workspace tests don't open a window.
#[cfg(target_os = "macos")]
fn main() -> anyhow::Result<()> {
    if std::env::args().any(|arg| arg == "--run-native-reopen") {
        native::run()?;
    }
    Ok(())
}

#[cfg(not(target_os = "macos"))]
fn main() {}

#[cfg(target_os = "macos")]
mod native {
    use anyhow::{anyhow, bail, ensure, Result};
    use dispatch::Queue;
    use fission_core::ui::Text;
    use fission_shell_winit::{TrayAppSwitcherPolicy, TrayConfig, TrayIconSource, WinitApp};
    use objc::runtime::{Object, BOOL, NO};
    use objc::{class, msg_send, sel, sel_impl};
    use std::ffi::{c_char, CStr};
    use std::ptr;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::time::{Duration, Instant};

    const TITLE: &str = "Fission macOS Reopen Test";
    const POLL: Duration = Duration::from_millis(50);
    static STARTED: AtomicBool = AtomicBool::new(false);
    static FINISHED: AtomicBool = AtomicBool::new(false);
    static REGISTERED: AtomicUsize = AtomicUsize::new(0);
    static RECEIVED: AtomicUsize = AtomicUsize::new(0);
    static RESTORED: AtomicUsize = AtomicUsize::new(0);

    struct ReopenLog;
    static LOG: ReopenLog = ReopenLog;

    impl log::Log for ReopenLog {
        fn enabled(&self, metadata: &log::Metadata<'_>) -> bool {
            metadata.target() == "fission.macos.reopen"
        }

        fn log(&self, record: &log::Record<'_>) {
            if self.enabled(record.metadata()) {
                match record.args().to_string().as_str() {
                    "registered" => REGISTERED.fetch_add(1, Ordering::Relaxed),
                    "received 61657674/72617070" => RECEIVED.fetch_add(1, Ordering::Relaxed),
                    "restored-primary" => RESTORED.fetch_add(1, Ordering::Relaxed),
                    _ => 0,
                };
                eprintln!("{}", record.args());
            }
        }

        fn flush(&self) {}
    }

    pub fn run() -> Result<()> {
        log::set_logger(&LOG).map_err(|error| anyhow!("{error}"))?;
        log::set_max_level(log::LevelFilter::Debug);
        std::thread::spawn(|| {
            std::thread::sleep(Duration::from_secs(30));
            fail(anyhow!(
                "the native reopen test did not finish in 30 seconds"
            ));
        });

        let tray = TrayConfig::new(TrayIconSource::rgba(vec![255; 4 * 16 * 16], 16, 16))
            .app_switcher_policy(TrayAppSwitcherPolicy::Visible);
        WinitApp::<(), _>::new(Text::new("Native macOS reopen"))
            .with_title(TITLE)
            .with_tray(tray)
            .with_macos_reopen_main_window()
            .with_frame_hook(|_| {
                if !STARTED.swap(true, Ordering::Relaxed) {
                    // Enter after Winit yields to AppKit. A GPU frame doesn't
                    // have to present for a native window lifecycle test.
                    Queue::main().exec_async(|| check(unsafe { hide_and_send() }));
                }
                false
            })
            .run()?;
        ensure!(
            FINISHED.load(Ordering::Relaxed),
            "window exited before verification"
        );
        ensure!(
            RECEIVED.load(Ordering::Relaxed) == 1,
            "expected one native event"
        );
        ensure!(
            RESTORED.load(Ordering::Relaxed) == 1,
            "expected one window restore"
        );
        Ok(())
    }

    // Called only on AppKit's main queue. Read the actual windows again on
    // every poll; the stored address is an identity, not dereferenced.
    unsafe fn primary() -> Result<*mut Object> {
        let app: *mut Object = msg_send![class!(NSApplication), sharedApplication];
        let windows: *mut Object = msg_send![app, windows];
        let count: usize = msg_send![windows, count];
        for index in 0..count {
            let window: *mut Object = msg_send![windows, objectAtIndex: index];
            let title: *mut Object = msg_send![window, title];
            let title: *const c_char = msg_send![title, UTF8String];
            if !title.is_null() && CStr::from_ptr(title).to_bytes() == TITLE.as_bytes() {
                return Ok(window);
            }
        }
        bail!("could not find the primary NSWindow");
    }

    unsafe fn flags(window: *mut Object) -> (bool, bool) {
        let visible: BOOL = msg_send![window, isVisible];
        let minimized: BOOL = msg_send![window, isMiniaturized];
        (visible != NO, minimized != NO)
    }

    unsafe fn hide_and_send() -> Result<()> {
        ensure!(
            REGISTERED.load(Ordering::Relaxed) == 1,
            "expected one registered handler"
        );
        ensure!(
            RECEIVED.load(Ordering::Relaxed) == 0 && RESTORED.load(Ordering::Relaxed) == 0,
            "cold launch ran the reopen handler"
        );
        let window = primary()?;
        ensure!(flags(window) == (true, false), "primary was not visible");
        let _: () = msg_send![window, orderOut: ptr::null_mut::<Object>()];
        ensure!(flags(window) == (false, false), "primary did not hide");

        // A self-directed AppKit event needs no inter-app Automation or
        // Accessibility permission. Don't call the selector or send a Wake.
        let descriptor = class!(NSAppleEventDescriptor);
        let address: *mut Object = msg_send![descriptor, currentProcessDescriptor];
        ensure!(!address.is_null(), "missing Apple event address");
        let event: *mut Object = msg_send![descriptor,
            appleEventWithEventClass: u32::from_be_bytes(*b"aevt")
            eventID: u32::from_be_bytes(*b"rapp")
            targetDescriptor: address
            returnID: -1i16
            transactionID: 0i32
        ];
        ensure!(!event.is_null(), "could not construct aevt/rapp");
        let mut error: *mut Object = ptr::null_mut();
        let _: *mut Object = msg_send![event,
            sendEventWithOptions: 1usize // NSAppleEventSendNoReply
            timeout: 5.0f64
            error: &mut error
        ];
        ensure!(
            error.is_null(),
            "Apple Event Manager rejected the self-send"
        );
        schedule_poll(window as usize, Instant::now());
        Ok(())
    }

    fn schedule_poll(identity: usize, began: Instant) {
        Queue::main().exec_after(POLL, move || check(unsafe { poll(identity, began) }));
    }

    unsafe fn poll(identity: usize, began: Instant) -> Result<()> {
        let received = RECEIVED.load(Ordering::Relaxed);
        let restored = RESTORED.load(Ordering::Relaxed);
        ensure!(
            received <= 1 && restored <= 1,
            "duplicate reopen: {received} received, {restored} restored"
        );
        let window = primary()?;
        ensure!(
            window as usize == identity,
            "a different NSWindow replaced the primary"
        );
        if received == 1 && restored == 1 && flags(window) == (true, false) {
            FINISHED.store(true, Ordering::Relaxed);
            let _: () = msg_send![window, performClose: ptr::null_mut::<Object>()];
        } else {
            ensure!(
                began.elapsed() < Duration::from_secs(15),
                "no native restore: {received} received, {restored} restored; window flags {:?}",
                flags(window)
            );
            schedule_poll(identity, began);
        }
        Ok(())
    }

    fn check(result: Result<()>) {
        if let Err(error) = result {
            fail(error);
        }
    }

    fn fail(error: anyhow::Error) -> ! {
        eprintln!("{error:#}");
        std::process::exit(1)
    }
}
