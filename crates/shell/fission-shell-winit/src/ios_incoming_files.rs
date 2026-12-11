use crate::incoming_files::{deliver_native_file, IncomingFileReadStream};
use block::ConcreteBlock;
use fission_core::BoxFissionDataStream;
use objc::declare::ClassDecl;
use objc::runtime::{
    class_addMethod, class_getInstanceMethod, method_getImplementation, method_setImplementation,
    object_getClass, Class, Imp, Method, Object, Protocol, Sel, BOOL, NO, YES,
};
use objc::{class, msg_send, sel, sel_impl};
use std::collections::HashMap;
use std::ffi::CStr;
use std::os::raw::c_void;
use std::path::Path;
use std::ptr;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

#[link(name = "Foundation", kind = "framework")]
extern "C" {}
#[link(name = "UIKit", kind = "framework")]
extern "C" {}

static INSTALLED: AtomicBool = AtomicBool::new(false);
static OPEN_URL_ORIGINAL: AtomicUsize = AtomicUsize::new(0);
static HOOKED_CLASS: AtomicUsize = AtomicUsize::new(0);
static RETAINED_LAUNCH_OBSERVER: OnceLock<usize> = OnceLock::new();
static RETAINED_FALLBACK_DELEGATE: OnceLock<usize> = OnceLock::new();

fn launch_url_paths() -> &'static Mutex<HashMap<String, Instant>> {
    static PATHS: OnceLock<Mutex<HashMap<String, Instant>>> = OnceLock::new();
    PATHS.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Installs launch and open-URL forwarding before UIKit starts its event loop.
pub(crate) fn install() {
    if INSTALLED.swap(true, Ordering::AcqRel) {
        return;
    }
    unsafe {
        let center: *mut Object = msg_send![class!(NSNotificationCenter), defaultCenter];
        let name: *mut Object = msg_send![class!(NSString), stringWithUTF8String:
            c"UIApplicationDidFinishLaunchingNotification".as_ptr()];
        let block = ConcreteBlock::new(move |notification: *mut Object| {
            unsafe { on_application_did_finish_launching(notification) };
        })
        .copy();
        let observer: *mut Object = msg_send![center,
            addObserverForName: name
            object: ptr::null_mut::<Object>()
            queue: ptr::null_mut::<Object>()
            usingBlock: &*block
        ];
        if !observer.is_null() {
            let retained = objc::runtime::objc_retain(observer);
            let _ = RETAINED_LAUNCH_OBSERVER.set(retained as usize);
        }
    }
}

unsafe fn on_application_did_finish_launching(notification: *mut Object) {
    if notification.is_null() {
        return;
    }
    let user_info: *mut Object = msg_send![notification, userInfo];
    if !user_info.is_null() {
        let key: *mut Object = msg_send![class!(NSString), stringWithUTF8String:
            c"UIApplicationLaunchOptionsURLKey".as_ptr()];
        let url: *mut Object = msg_send![user_info, objectForKey: key];
        if !url.is_null() {
            receive_file_url(url, true);
        }
    }
    install_application_open_url_hook();
}

unsafe fn install_application_open_url_hook() {
    let application: *mut Object = msg_send![class!(UIApplication), sharedApplication];
    if application.is_null() {
        return;
    }
    let mut delegate: *mut Object = msg_send![application, delegate];
    if delegate.is_null() {
        delegate = create_fallback_delegate();
        if delegate.is_null() {
            return;
        }
        let _: () = msg_send![application, setDelegate: delegate];
        return;
    }
    let class = object_getClass(delegate) as *mut Class;
    if class.is_null() || HOOKED_CLASS.load(Ordering::Acquire) == class as usize {
        return;
    }
    install_open_url_method(class);
    HOOKED_CLASS.store(class as usize, Ordering::Release);
}

unsafe fn install_open_url_method(class: *mut Class) {
    let selector = sel!(application:openURL:options:);
    let original_method = class_getInstanceMethod(class, selector);
    let original = if original_method.is_null() {
        0
    } else {
        method_getImplementation(original_method) as usize
    };
    let wrapper: Imp = std::mem::transmute::<
        extern "C" fn(&mut Object, Sel, *mut Object, *mut Object, *mut Object) -> BOOL,
        Imp,
    >(incoming_application_open_url);
    let added = class_addMethod(class, selector, wrapper, c"c@:@@@".as_ptr());
    if added != NO {
        OPEN_URL_ORIGINAL.store(original, Ordering::Release);
        return;
    }

    let method = class_getInstanceMethod(class, selector) as *mut Method;
    if !method.is_null() {
        let original = method_setImplementation(method, wrapper);
        OPEN_URL_ORIGINAL.store(original as usize, Ordering::Release);
    }
}

fn create_fallback_delegate() -> *mut Object {
    unsafe {
        let Some(delegate_class) = fallback_delegate_class() else {
            return ptr::null_mut();
        };
        let delegate: *mut Object = msg_send![delegate_class, new];
        if !delegate.is_null() {
            let _ = RETAINED_FALLBACK_DELEGATE.set(delegate as usize);
        }
        delegate
    }
}

fn fallback_delegate_class() -> Option<&'static Class> {
    static CLASS: OnceLock<usize> = OnceLock::new();
    let value = *CLASS.get_or_init(|| unsafe {
        if let Some(class) = Class::get("FissionIncomingFileDelegate") {
            return class as *const Class as usize;
        }
        let Some(mut declaration) = ClassDecl::new("FissionIncomingFileDelegate", class!(NSObject))
        else {
            return 0;
        };
        if let Some(protocol) = Protocol::get("UIApplicationDelegate") {
            declaration.add_protocol(protocol);
        }
        declaration.add_method(
            sel!(application:openURL:options:),
            incoming_application_open_url
                as extern "C" fn(&mut Object, Sel, *mut Object, *mut Object, *mut Object) -> BOOL,
        );
        declaration.register() as *const Class as usize
    });
    (value != 0).then(|| unsafe { &*(value as *const Class) })
}

extern "C" fn incoming_application_open_url(
    _this: &mut Object,
    _selector: Sel,
    application: *mut Object,
    url: *mut Object,
    options: *mut Object,
) -> BOOL {
    let is_file = unsafe { receive_file_url(url, false) };
    let original = OPEN_URL_ORIGINAL.load(Ordering::Acquire);
    if original != 0 {
        let original: unsafe extern "C" fn(
            &mut Object,
            Sel,
            *mut Object,
            *mut Object,
            *mut Object,
        ) -> BOOL = unsafe { std::mem::transmute(original as *const c_void) };
        let handled = unsafe { original(_this, _selector, application, url, options) };
        return if is_file { YES } else { handled };
    }
    if is_file {
        YES
    } else {
        NO
    }
}

/// Returns whether `url` was a local file and its coordinated read was scheduled.
unsafe fn receive_file_url(url: *mut Object, cold_start: bool) -> bool {
    if url.is_null() {
        return false;
    }
    let is_file: BOOL = msg_send![url, isFileURL];
    if is_file == NO {
        return false;
    }

    let path_object: *mut Object = msg_send![url, path];
    let Some(path) = ns_string(path_object) else {
        eprintln!("fission-shell-winit: opened iOS file URL has no path");
        return false;
    };
    if let Ok(mut launch_paths) = launch_url_paths().lock() {
        launch_paths.retain(|_, received_at| received_at.elapsed() < Duration::from_secs(5));
        if cold_start {
            if launch_paths.contains_key(&path) {
                return true;
            }
            launch_paths.insert(path.clone(), Instant::now());
        } else if launch_paths.remove(&path).is_some() {
            return true;
        }
    }

    let dedupe_path = path.clone();
    let retained_url = objc::runtime::objc_retain(url);
    let scoped: BOOL = msg_send![url, startAccessingSecurityScopedResource];
    let name_object: *mut Object = msg_send![url, lastPathComponent];
    let name = ns_string(name_object).unwrap_or_else(|| "opened-file".into());
    let scope = IosSecurityScope {
        url: retained_url as usize,
        scoped: scoped != NO,
    };
    match std::thread::Builder::new()
        .name("incoming-file-reader".into())
        .spawn(move || {
            let pool = unsafe { objc::runtime::objc_autoreleasePoolPush() };
            let opened = crate::ios_file_picker::open_coordinated_file(Path::new(&path));
            drop(scope);
            unsafe { objc::runtime::objc_autoreleasePoolPop(pool) };
            let file = match opened {
                Ok(file) => file,
                Err(error) => {
                    eprintln!(
                        "fission-shell-winit: could not read the iOS file ({}): {}",
                        error.code, error.message
                    );
                    return;
                }
            };
            let byte_len = file.metadata().ok().map(|metadata| metadata.len());
            let content_type = crate::ios_file_picker::content_type_for_name(&name);
            let stream: BoxFissionDataStream = Box::pin(IncomingFileReadStream::new(file));
            if let Err(error) =
                deliver_native_file(name, content_type, byte_len, cold_start, stream)
            {
                eprintln!(
                    "fission-shell-winit: incoming iOS file was rejected ({}): {}",
                    error.code, error.message
                );
            }
        }) {
        Ok(_) => true,
        Err(error) => {
            if cold_start {
                if let Ok(mut launch_paths) = launch_url_paths().lock() {
                    launch_paths.remove(&dedupe_path);
                }
            }
            eprintln!("fission-shell-winit: could not schedule the iOS file read: {error}");
            false
        }
    }
}

struct IosSecurityScope {
    url: usize,
    scoped: bool,
}

// SAFETY: the retained URL is moved to one reader thread and is never accessed
// concurrently; Drop releases it on that same thread after coordination ends.
unsafe impl Send for IosSecurityScope {}

impl Drop for IosSecurityScope {
    fn drop(&mut self) {
        unsafe {
            let url = self.url as *mut Object;
            if self.scoped {
                let _: () = msg_send![url, stopAccessingSecurityScopedResource];
            }
            objc::runtime::objc_release(url);
        }
    }
}

unsafe fn ns_string(value: *mut Object) -> Option<String> {
    if value.is_null() {
        return None;
    }
    let pointer: *const std::os::raw::c_char = msg_send![value, UTF8String];
    (!pointer.is_null()).then(|| CStr::from_ptr(pointer).to_string_lossy().into_owned())
}

#[no_mangle]
pub unsafe extern "C" fn fission_ios_receive_opened_file(url: *mut c_void, cold_start: u8) {
    let _ = receive_file_url(url.cast(), cold_start != 0);
}
