//! What Android only offers through Java. The calls run on the Java UI thread,
//! which `android_main` is not. A Java exception ends the call and is cleared.

use std::sync::{Arc, Mutex};

use jni::objects::{JClass, JObject, JString, JValue};
use jni::refs::Global;
use jni::{Env, JavaVM, jni_sig, jni_str};
use winit::platform::android::activity::AndroidApp;

/// Left, top, right and bottom, in pixels.
pub(crate) type Edges = [i32; 4];

/// Runs `f` with the activity on the calling thread, borrowing its Global ref.
fn with_activity<T>(f: impl FnOnce(&mut Env, &JObject) -> jni::errors::Result<T>) -> Option<T> {
    let app = crate::app::android_app()?;
    // SAFETY: android-activity owns the VM and the global activity reference for the process lifetime.
    let vm = unsafe { JavaVM::from_raw(app.vm_as_ptr().cast()) };
    let raw = app.activity_as_ptr() as jni::sys::jobject;
    if raw.is_null() {
        return None;
    }
    vm.attach_current_thread(|env| {
        let activity = unsafe { env.as_cast_raw::<Global<JObject>>(&raw)? };
        f(env, activity.as_ref())
    })
    .ok()
}

/// Opens `url` using an Android `ACTION_VIEW` intent on the UI thread.
pub(crate) fn open_url(app: &AndroidApp, url: &str) {
    let url = url.to_owned();
    on_ui_thread(app, move |env, activity| {
        let text = env.new_string(&url)?;
        let uri_class = env.find_class(jni_str!("android/net/Uri"))?;
        let uri = env
            .call_static_method(
                &uri_class,
                jni_str!("parse"),
                jni_sig!("(Ljava/lang/String;)Landroid/net/Uri;"),
                &[JValue::Object(&text)],
            )?
            .l()?;
        let action = env.new_string("android.intent.action.VIEW")?;
        let intent_class = env.find_class(jni_str!("android/content/Intent"))?;
        let intent = env.new_object(
            &intent_class,
            jni_sig!("(Ljava/lang/String;Landroid/net/Uri;)V"),
            &[JValue::Object(&action), JValue::Object(&uri)],
        )?;
        env.call_method(
            activity,
            jni_str!("startActivity"),
            jni_sig!("(Landroid/content/Intent;)V"),
            &[JValue::Object(&intent)],
        )?
        .v()
    });
}

fn clipboard_manager<'l>(env: &mut Env<'l>, activity: &JObject) -> jni::errors::Result<JObject<'l>> {
    let service = env.new_string("clipboard")?;
    env.call_method(
        activity,
        jni_str!("getSystemService"),
        jni_sig!("(Ljava/lang/String;)Ljava/lang/Object;"),
        &[JValue::Object(&service)],
    )?
    .l()
}

/// Puts `text` on the Android system clipboard.
pub(crate) fn clipboard_set(text: &str) {
    with_activity(|env, activity| {
        let manager = clipboard_manager(env, activity)?;
        let label = env.new_string("Rustify")?;
        let value = env.new_string(text)?;
        let clip_class = env.find_class(jni_str!("android/content/ClipData"))?;
        let clip = env
            .call_static_method(
                &clip_class,
                jni_str!("newPlainText"),
                jni_sig!("(Ljava/lang/CharSequence;Ljava/lang/CharSequence;)Landroid/content/ClipData;"),
                &[JValue::Object(&label), JValue::Object(&value)],
            )?
            .l()?;
        env.call_method(
            &manager,
            jni_str!("setPrimaryClip"),
            jni_sig!("(Landroid/content/ClipData;)V"),
            &[JValue::Object(&clip)],
        )?
        .v()
    });
}

/// Reads plain text from the Android system clipboard.
pub(crate) fn clipboard_get() -> Option<String> {
    with_activity(|env, activity| {
        let manager = clipboard_manager(env, activity)?;
        let clip = env
            .call_method(
                &manager,
                jni_str!("getPrimaryClip"),
                jni_sig!("()Landroid/content/ClipData;"),
                &[],
            )?
            .l()?;
        if clip.is_null() {
            return Ok(None);
        }
        if env.call_method(&clip, jni_str!("getItemCount"), jni_sig!("()I"), &[])?.i()? < 1 {
            return Ok(None);
        }
        let item = env
            .call_method(
                &clip,
                jni_str!("getItemAt"),
                jni_sig!("(I)Landroid/content/ClipData$Item;"),
                &[JValue::Int(0)],
            )?
            .l()?;
        let text = env
            .call_method(
                &item,
                jni_str!("coerceToText"),
                jni_sig!("(Landroid/content/Context;)Ljava/lang/CharSequence;"),
                &[JValue::Object(activity)],
            )?
            .l()?;
        if text.is_null() {
            return Ok(None);
        }
        let s = env
            .call_method(&text, jni_str!("toString"), jni_sig!("()Ljava/lang/String;"), &[])?
            .l()?;
        let s = env.cast_local::<JString>(s)?;
        Ok(Some(s.try_to_string(env)?))
    })
    .flatten()
}

fn app_class<'l>(env: &mut Env<'l>, activity: &JObject, name: &str) -> jni::errors::Result<JClass<'l>> {
    let loader = env
        .call_method(activity, jni_str!("getClassLoader"), jni_sig!("()Ljava/lang/ClassLoader;"), &[])?
        .l()?;
    let name = env.new_string(name)?;
    let obj = env
        .call_method(
            &loader,
            jni_str!("loadClass"),
            jni_sig!("(Ljava/lang/String;)Ljava/lang/Class;"),
            &[JValue::Object(&name)],
        )?
        .l()?;
    env.cast_local::<JClass>(obj)
}

/// Shows or hides the Android soft keyboard on the Java UI thread.
pub(crate) fn set_ime_visible(app: &AndroidApp, visible: bool) {
    on_ui_thread(app, move |env, activity| {
        let class = app_class(env, activity, "io.github.bourdon94m.rustify.mobile.MainActivity")?;
        env.call_static_method(
            &class,
            jni_str!("setImeVisible"),
            jni_sig!("(Landroid/app/Activity;Z)V"),
            &[JValue::Object(activity), JValue::Bool(visible)],
        )?
        .v()
    });
}

static COMMITTED_TEXT: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// Queues a single Unicode code point committed by Android's soft keyboard.
pub fn push_committed_codepoint(code_point: i32) {
    if let Ok(cp) = u32::try_from(code_point)
        && let Some(ch) = char::from_u32(cp)
        && let Ok(mut queue) = COMMITTED_TEXT.lock()
    {
        queue.push(ch.to_string());
    }
}

/// Drains Unicode text committed by Android's soft keyboard since the last frame.
pub(crate) fn take_committed_text() -> Vec<String> {
    COMMITTED_TEXT.lock().map(|mut q| std::mem::take(&mut *q)).unwrap_or_default()
}

/// Runs `f` with the activity on the Java UI thread, without waiting for it.
/// Local references are freed when it returns.
fn on_ui_thread(app: &AndroidApp, f: impl FnOnce(&mut Env, &JObject) -> jni::errors::Result<()> + Send + 'static) {
    let held = app.clone();
    app.run_on_java_main_thread(Box::new(move || {
        // SAFETY: android-activity gives the pointer of the running VM.
        let vm = unsafe { JavaVM::from_raw(held.vm_as_ptr().cast()) };
        let done = vm.attach_current_thread(|env| -> jni::errors::Result<()> {
            let raw = held.activity_as_ptr() as jni::sys::jobject;
            // SAFETY: a global reference that lives as long as `held` and is not ours to delete.
            let activity = unsafe { env.as_cast_raw::<Global<JObject>>(&raw)? };
            f(env, activity.as_ref())
        });
        if let Err(e) = done {
            log::warn!("a call into Android failed: {e}");
        }
    }));
}

/// Puts the app behind the others, as the home button does. The activity stays.
pub(crate) fn move_to_background(app: &AndroidApp) {
    on_ui_thread(app, |env, activity| {
        env.call_method(activity, jni_str!("moveTaskToBack"), jni_sig!("(Z)Z"), &[JValue::Bool(true)])?;
        Ok(())
    });
}

/// The space the system bars and the display cutout cover, read when asked to
/// and kept for the frames in between.
pub(crate) struct WindowInsets {
    edges: Arc<Mutex<Edges>>,
    /// Content rectangle and window size at the last reading.
    pub layout: [i32; 6],
}

impl WindowInsets {
    pub fn new() -> Self {
        Self { edges: Arc::default(), layout: [0; 6] }
    }

    pub fn edges(&self) -> Edges {
        self.edges.lock().map_or_else(|_| Default::default(), |e| *e)
    }

    /// Reads them again, and calls `changed` if they differ from before.
    pub fn refresh(&self, app: &AndroidApp, changed: impl FnOnce() + Send + 'static) {
        let edges = self.edges.clone();
        let sdk = app.config().sdk_version();
        on_ui_thread(app, move |env, activity| {
            if let Some(new) = read(env, activity, sdk)?
                && let Ok(mut old) = edges.lock()
                && *old != new
            {
                *old = new;
                changed();
            }
            Ok(())
        });
    }
}

/// `None` while the window is not attached yet.
fn read(env: &mut Env, activity: &JObject, sdk: i32) -> jni::errors::Result<Option<Edges>> {
    let window = env
        .call_method(activity, jni_str!("getWindow"), jni_sig!("()Landroid/view/Window;"), &[])?
        .l()?;
    let decor =
        env.call_method(&window, jni_str!("getDecorView"), jni_sig!("()Landroid/view/View;"), &[])?.l()?;
    let insets = env
        .call_method(&decor, jni_str!("getRootWindowInsets"), jni_sig!("()Landroid/view/WindowInsets;"), &[])?
        .l()?;
    if insets.is_null() {
        return Ok(None);
    }
    let mut edges = Edges::default();
    if sdk >= 30 {
        let types = jni_str!("android/view/WindowInsets$Type");
        let bars = env.call_static_method(types, jni_str!("systemBars"), jni_sig!("()I"), &[])?.i()?;
        let cutout = env.call_static_method(types, jni_str!("displayCutout"), jni_sig!("()I"), &[])?.i()?;
        let both = env
            .call_method(
                &insets,
                jni_str!("getInsets"),
                jni_sig!("(I)Landroid/graphics/Insets;"),
                &[JValue::Int(bars | cutout)],
            )?
            .l()?;
        let names = [jni_str!("left"), jni_str!("top"), jni_str!("right"), jni_str!("bottom")];
        for (edge, name) in edges.iter_mut().zip(names) {
            *edge = env.get_field(&both, name, jni_sig!("I"))?.i()?;
        }
        return Ok(Some(edges));
    }
    let names = [
        jni_str!("getSystemWindowInsetLeft"),
        jni_str!("getSystemWindowInsetTop"),
        jni_str!("getSystemWindowInsetRight"),
        jni_str!("getSystemWindowInsetBottom"),
    ];
    for (edge, name) in edges.iter_mut().zip(names) {
        *edge = env.call_method(&insets, name, jni_sig!("()I"), &[])?.i()?;
    }
    if sdk >= 28 {
        let cutout = env
            .call_method(&insets, jni_str!("getDisplayCutout"), jni_sig!("()Landroid/view/DisplayCutout;"), &[])?
            .l()?;
        if !cutout.is_null() {
            let names = [
                jni_str!("getSafeInsetLeft"),
                jni_str!("getSafeInsetTop"),
                jni_str!("getSafeInsetRight"),
                jni_str!("getSafeInsetBottom"),
            ];
            for (edge, name) in edges.iter_mut().zip(names) {
                *edge = (*edge).max(env.call_method(&cutout, name, jni_sig!("()I"), &[])?.i()?);
            }
        }
    }
    Ok(Some(edges))
}
