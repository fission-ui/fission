//! View operations must run on the Java main thread, not android_main.

use super::{Marker, Pending};
use android_activity::AndroidApp;
use fission_render::LayoutRect;
use jni::errors::{Error, Result};
use jni::objects::{JObject, JValue};
use jni::{JNIEnv, JavaVM};
use std::sync::{Arc, Mutex};

pub(crate) struct AndroidTextHost {
    app: AndroidApp,
    pending: Mutex<Pending>,
}

impl AndroidTextHost {
    pub(crate) fn new(app: &AndroidApp) -> Arc<Self> {
        Arc::new(Self {
            app: app.clone(),
            pending: Mutex::default(),
        })
    }

    pub(crate) fn update_cursor_area(self: &Arc<Self>, rect: LayoutRect, scale: f32) {
        if let Some(marker) = Marker::new(rect, scale) {
            self.enqueue(|pending| pending.marker = Some(marker));
        }
    }

    pub(crate) fn configure_autofill(self: &Arc<Self>, hints: &[String], allowed: bool) {
        self.enqueue(|pending| pending.configure(hints, allowed));
    }

    fn enqueue(self: &Arc<Self>, update: impl FnOnce(&mut Pending)) {
        {
            let mut pending = self.pending.lock().unwrap_or_else(|e| e.into_inner());
            let already_queued = !pending.is_empty();
            update(&mut pending);
            if already_queued {
                return;
            }
        }
        // A suspended window drops its host. A callback queued for that window
        // must not update the next Activity or prolong the old one's lifetime.
        let weak = Arc::downgrade(self);
        self.app.run_on_java_main_thread(Box::new(move || {
            let Some(host) = weak.upgrade() else { return };
            let updates =
                std::mem::take(&mut *host.pending.lock().unwrap_or_else(|e| e.into_inner()));
            if let Err(error) = apply(&host.app, updates) {
                eprintln!("Fission Android text: view update failed: {error}");
            }
        }));
    }
}

fn apply(app: &AndroidApp, updates: Pending) -> Result<()> {
    // SAFETY: AndroidApp owns access to the process VM. android-activity
    // dispatches this callback on its already attached Java main thread.
    let vm = unsafe { JavaVM::from_raw(app.vm_as_ptr().cast()) }?;
    let mut env = vm.get_env()?;
    if env.exception_check()? {
        // Leave an earlier, unrelated exception to the callback dispatcher.
        return Err(Error::JavaException);
    }
    let result = env.with_local_frame(32, |env| {
        let activity = local_activity(env, app)?;
        let view = env
            .call_method(&activity, "getCurrentFocus", "()Landroid/view/View;", &[])?
            .l()?;
        // GameActivity's decor contains a wrapper layout, not the editor.
        // Leave other focused native controls and detached surfaces alone.
        if view.is_null()
            || !env.is_instance_of(&view, "android/view/SurfaceView")?
            || !env
                .call_method(&view, "isAttachedToWindow", "()Z", &[])?
                .z()?
        {
            return Ok(());
        }
        let sdk = env
            .get_static_field("android/os/Build$VERSION", "SDK_INT", "I")?
            .i()?;
        if sdk >= 26 {
            if let Some(hints) = updates.hints {
                configure_autofill(env, &view, &hints)?;
            }
        }
        if let Some(marker) = updates.marker {
            publish_marker(env, &activity, &view, sdk, marker)?;
        }
        Ok(())
    });
    // jni 0.21 returns JavaException *without* consuming the throwable.
    // Leaving it pending makes the next otherwise valid CheckJNI call fatal.
    if env.exception_check()? {
        env.exception_clear()?;
        return Err(Error::JavaException);
    }
    result
}

fn local_activity<'local>(env: &JNIEnv<'local>, app: &AndroidApp) -> Result<JObject<'local>> {
    let raw = env.get_raw();
    // SAFETY: the Activity is an unowned global valid for the lifetime of app.
    // JObject::from_raw requires a unique *local* reference. Borrow the global
    // only for NewLocalRef and release the copy with the enclosing local frame.
    unsafe {
        let copy = (**raw)
            .NewLocalRef
            .ok_or(Error::JNIEnvMethodNotFound("NewLocalRef"))?;
        let local = copy(raw, app.activity_as_ptr().cast());
        if local.is_null() {
            return Err(Error::NullPtr("Android Activity"));
        }
        Ok(JObject::from_raw(local))
    }
}

fn configure_autofill(env: &mut JNIEnv<'_>, view: &JObject<'_>, hints: &[String]) -> Result<()> {
    let array = if hints.is_empty() {
        JObject::null()
    } else {
        let array =
            env.new_object_array(hints.len() as i32, "java/lang/String", JObject::null())?;
        for (index, hint) in hints.iter().enumerate() {
            let item = env.auto_local(env.new_string(hint)?);
            env.set_object_array_element(&array, index as i32, &item)?;
        }
        array.into()
    };
    env.call_method(
        view,
        "setAutofillHints",
        "([Ljava/lang/String;)V",
        &[JValue::Object(&array)],
    )?;
    // IMPORTANT_FOR_AUTOFILL_YES for an active hint, AUTO when cleared.
    let importance = if hints.is_empty() { 0 } else { 1 };
    env.call_method(
        view,
        "setImportantForAutofill",
        "(I)V",
        &[JValue::Int(importance)],
    )?;
    Ok(())
}

fn screen_matrix<'local>(
    env: &mut JNIEnv<'local>,
    view: &JObject<'_>,
    sdk: i32,
) -> Result<JObject<'local>> {
    let matrix = env.new_object("android/graphics/Matrix", "()V", &[])?;
    if sdk >= 29 {
        env.call_method(
            view,
            "transformMatrixToGlobal",
            "(Landroid/graphics/Matrix;)V",
            &[JValue::Object(&matrix)],
        )?;
    } else {
        // Before API 29 the public API exposes the surface's screen offset.
        let location = env.new_int_array(2)?;
        env.call_method(
            view,
            "getLocationOnScreen",
            "([I)V",
            &[JValue::Object(&location)],
        )?;
        let mut origin = [0; 2];
        env.get_int_array_region(&location, 0, &mut origin)?;
        env.call_method(
            &matrix,
            "setTranslate",
            "(FF)V",
            &[
                JValue::Float(origin[0] as f32),
                JValue::Float(origin[1] as f32),
            ],
        )?;
    }
    Ok(matrix)
}

fn publish_marker(
    env: &mut JNIEnv<'_>,
    activity: &JObject<'_>,
    view: &JObject<'_>,
    sdk: i32,
    marker: Marker,
) -> Result<()> {
    let service = env.new_string("input_method")?;
    let manager = env
        .call_method(
            activity,
            "getSystemService",
            "(Ljava/lang/String;)Ljava/lang/Object;",
            &[JValue::Object(&service)],
        )?
        .l()?;
    if manager.is_null() {
        return Ok(());
    }

    // Builder.build() throws if any positional data is supplied without a matrix.
    let matrix = screen_matrix(env, view, sdk)?;
    let builder = env.new_object(
        "android/view/inputmethod/CursorAnchorInfo$Builder",
        "()V",
        &[],
    )?;
    env.call_method(
        &builder,
        "setMatrix",
        "(Landroid/graphics/Matrix;)Landroid/view/inputmethod/CursorAnchorInfo$Builder;",
        &[JValue::Object(&matrix)],
    )?;
    env.call_method(
        &builder,
        "setInsertionMarkerLocation",
        "(FFFFI)Landroid/view/inputmethod/CursorAnchorInfo$Builder;",
        &[
            JValue::Float(marker.horizontal),
            JValue::Float(marker.top),
            // The caret rect has no separate font baseline. Use its lower edge.
            JValue::Float(marker.bottom),
            JValue::Float(marker.bottom),
            JValue::Int(1), // CursorAnchorInfo.FLAG_HAS_VISIBLE_REGION
        ],
    )?;
    let anchor = env
        .call_method(
            builder,
            "build",
            "()Landroid/view/inputmethod/CursorAnchorInfo;",
            &[],
        )?
        .l()?;
    env.call_method(
        manager,
        "updateCursorAnchorInfo",
        "(Landroid/view/View;Landroid/view/inputmethod/CursorAnchorInfo;)V",
        &[JValue::Object(view), JValue::Object(&anchor)],
    )?;
    #[cfg(debug_assertions)]
    {
        static FIRST_MARKER: std::sync::Once = std::sync::Once::new();
        FIRST_MARKER.call_once(|| eprintln!("Fission Android text: cursor anchor published"));
    }
    Ok(())
}
