//! Android: platform calls done through JNI using the activity's borrowed global reference.
//! View / Window / Activity UI operations run on the Java UI thread via `run_on_java_main_thread`.

use std::sync::Mutex;
use std::sync::atomic::{AtomicI32, Ordering};

use jni::objects::{JClass, JObject, JString, JValue};
use jni::refs::Global;
use jni::{jni_sig, jni_str, Env, JavaVM};
use winit::platform::android::activity::AndroidApp;

/// Runs `f` on the current thread with the activity borrowed as a Global reference
/// (never deleted as a LocalRef). `None` when the app has not started yet or the call fails.
fn with_activity<T>(f: impl FnOnce(&mut Env, &JObject) -> jni::errors::Result<T>) -> Option<T> {
    let app = crate::app::android_app()?;
    run_with_app(app, f)
}

fn run_with_app<T>(
    app: &AndroidApp,
    f: impl FnOnce(&mut Env, &JObject) -> jni::errors::Result<T>,
) -> Option<T> {
    // SAFETY: android-activity owns the VM and the global activity reference for the life of the process.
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

/// Runs `f` on the Java UI thread with the activity borrowed as a Global reference.
fn on_ui_thread(
    f: impl FnOnce(&mut Env, &JObject) -> jni::errors::Result<()> + Send + 'static,
) {
    let Some(app) = crate::app::android_app() else { return };
    let held = app.clone();
    app.run_on_java_main_thread(Box::new(move || {
        let _ = run_with_app(&held, f);
    }));
}

/// Opens `url` in the browser the device has set. Returns whether Android took it.
pub fn open_url(url: &str) -> bool {
    with_activity(|env, activity| {
        let text = env.new_string(url)?;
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
    })
    .is_some()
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

/// Puts `text` on the clipboard.
pub fn clipboard_set(text: &str) -> bool {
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
    })
    .is_some()
}

/// The text on the clipboard, if it has any.
pub fn clipboard_get() -> Option<String> {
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
        if clip.as_raw().is_null() {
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
        if text.as_raw().is_null() {
            return Ok(None);
        }
        let string = env
            .call_method(&text, jni_str!("toString"), jni_sig!("()Ljava/lang/String;"), &[])?
            .l()?;
        let string = env.cast_local::<JString>(string)?;
        Ok(Some(string.try_to_string(env)?))
    })
    .flatten()
}

/// Commands from the media session (the lock screen and the notification buttons), waiting for the
/// player: 0 play or pause, 1 play, 2 pause, 3 next, 4 previous.
static MEDIA_COMMANDS: Mutex<Vec<i32>> = Mutex::new(Vec::new());

/// Called by `PlaybackService` through JNI, from a Java thread.
pub fn push_media_command(action: i32) {
    if let Ok(mut queue) = MEDIA_COMMANDS.lock() {
        queue.push(action);
    }
}

/// The commands that came in since the last call, in order.
pub fn take_media_commands() -> Vec<i32> {
    MEDIA_COMMANDS.lock().map(|mut queue| std::mem::take(&mut *queue)).unwrap_or_default()
}

/// Shows the playback notification and media session while something is loaded, and removes them
/// when nothing is. `PlaybackService` is loaded through the activity's class loader, because a
/// thread attached from native code does not see the app's classes.
pub fn media_update(active: bool, playing: bool, title: &str, artist: &str, duration_ms: u64, position_ms: u64) -> bool {
    with_activity(|env, activity| {
        let class = app_class(env, activity, "dev.rustify.app.PlaybackService")?;
        let title = env.new_string(title)?;
        let artist = env.new_string(artist)?;
        env.call_static_method(
            &class,
            jni_str!("update"),
            jni_sig!("(Landroid/content/Context;ZZLjava/lang/String;Ljava/lang/String;JJ)V"),
            &[
                JValue::Object(activity),
                JValue::Bool(active),
                JValue::Bool(playing),
                JValue::Object(&title),
                JValue::Object(&artist),
                JValue::Long(duration_ms as i64),
                JValue::Long(position_ms as i64),
            ],
        )?
        .v()
    })
    .is_some()
}

/// A class of the app, through the activity's class loader.
fn app_class<'l>(env: &mut Env<'l>, activity: &JObject, name: &str) -> jni::errors::Result<JClass<'l>> {
    let loader = env
        .call_method(activity, jni_str!("getClassLoader"), jni_sig!("()Ljava/lang/ClassLoader;"), &[])?
        .l()?;
    let name = env.new_string(name)?;
    let class_object = env
        .call_method(
            &loader,
            jni_str!("loadClass"),
            jni_sig!("(Ljava/lang/String;)Ljava/lang/Class;"),
            &[JValue::Object(&name)],
        )?
        .l()?;
    env.cast_local::<JClass>(class_object)
}

/// Whether the app may read the shared music files now.
pub fn audio_access_granted() -> bool {
    with_activity(|env, activity| {
        let class = app_class(env, activity, "dev.rustify.app.Storage")?;
        env.call_static_method(
            &class,
            jni_str!("granted"),
            jni_sig!("(Landroid/content/Context;)Z"),
            &[JValue::Object(activity)],
        )?
        .z()
    })
    .unwrap_or(false)
}

/// Asks for read access to the shared music files.
pub fn request_audio_access() {
    on_ui_thread(|env, activity| {
        let class = app_class(env, activity, "dev.rustify.app.Storage")?;
        env.call_static_method(
            &class,
            jni_str!("request"),
            jni_sig!("(Landroid/content/Context;)V"),
            &[JValue::Object(activity)],
        )?
        .v()
    });
}

/// Moves the app task behind others (Android Back when there is nowhere left to go back).
pub fn move_to_background() {
    on_ui_thread(|env, activity| {
        let _ = env.call_method(
            activity,
            jni_str!("moveTaskToBack"),
            jni_sig!("(Z)Z"),
            &[JValue::Bool(true)],
        )?;
        Ok(())
    });
}

/// Shows or hides the Android soft keyboard through `MainActivity.setImeVisible` on the UI thread.
pub fn set_ime_visible(visible: bool) {
    on_ui_thread(move |env, activity| {
        let class = app_class(env, activity, "dev.rustify.app.MainActivity")?;
        env.call_static_method(
            &class,
            jni_str!("setImeVisible"),
            jni_sig!("(Landroid/app/Activity;Z)V"),
            &[JValue::Object(activity), JValue::Bool(visible)],
        )?
        .v()
    });
}

/// Committed Unicode text strings sent from `MainActivity.dispatchKeyEvent`.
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
pub fn take_committed_text() -> Vec<String> {
    COMMITTED_TEXT.lock().map(|mut q| std::mem::take(&mut *q)).unwrap_or_default()
}

/// Cached root WindowInsets (left, top, right, bottom) in physical pixels, updated on the UI thread.
static INSETS_PX: [AtomicI32; 4] = [
    AtomicI32::new(0),
    AtomicI32::new(0),
    AtomicI32::new(0),
    AtomicI32::new(0),
];
static LAST_LAYOUT: Mutex<[i32; 6]> = Mutex::new([0; 6]);

/// Returns cached `[left, top, right, bottom]` insets in physical pixels, and refreshes them on the
/// Java UI thread whenever `layout` (`[content.left, content.top, content.right, content.bottom, w, h]`)
/// changes.
pub fn window_insets_px(layout: [i32; 6]) -> [i32; 4] {
    let changed = LAST_LAYOUT
        .lock()
        .map(|mut prev| {
            if *prev != layout {
                *prev = layout;
                true
            } else {
                false
            }
        })
        .unwrap_or(false);
    if changed {
        on_ui_thread(|env, activity| {
            if let Some(edges) = read_insets_on_ui_thread(env, activity)? {
                for (slot, value) in INSETS_PX.iter().zip(edges) {
                    slot.store(value.max(0), Ordering::Relaxed);
                }
            }
            Ok(())
        });
    }
    INSETS_PX.each_ref().map(|a| a.load(Ordering::Relaxed))
}

fn read_insets_on_ui_thread(env: &mut Env, activity: &JObject) -> jni::errors::Result<Option<[i32; 4]>> {
    let window = env
        .call_method(activity, jni_str!("getWindow"), jni_sig!("()Landroid/view/Window;"), &[])?
        .l()?;
    if window.as_raw().is_null() {
        return Ok(None);
    }
    let decor = env
        .call_method(&window, jni_str!("getDecorView"), jni_sig!("()Landroid/view/View;"), &[])?
        .l()?;
    if decor.as_raw().is_null() {
        return Ok(None);
    }
    let insets = env
        .call_method(&decor, jni_str!("getRootWindowInsets"), jni_sig!("()Landroid/view/WindowInsets;"), &[])?
        .l()?;
    if insets.as_raw().is_null() {
        return Ok(None);
    }
    let version_class = env.find_class(jni_str!("android/os/Build$VERSION"))?;
    let sdk = env.get_static_field(&version_class, jni_str!("SDK_INT"), jni_sig!("I"))?.i()?;
    let mut edges = [0i32; 4];
    if sdk >= 30 {
        let type_class = env.find_class(jni_str!("android/view/WindowInsets$Type"))?;
        let system_bars = env.call_static_method(&type_class, jni_str!("systemBars"), jni_sig!("()I"), &[])?.i()?;
        let cutout = env.call_static_method(&type_class, jni_str!("displayCutout"), jni_sig!("()I"), &[])?.i()?;
        let rect = env
            .call_method(
                &insets,
                jni_str!("getInsets"),
                jni_sig!("(I)Landroid/graphics/Insets;"),
                &[JValue::Int(system_bars | cutout)],
            )?
            .l()?;
        if !rect.as_raw().is_null() {
            edges[0] = env.get_field(&rect, jni_str!("left"), jni_sig!("I"))?.i()?;
            edges[1] = env.get_field(&rect, jni_str!("top"), jni_sig!("I"))?.i()?;
            edges[2] = env.get_field(&rect, jni_str!("right"), jni_sig!("I"))?.i()?;
            edges[3] = env.get_field(&rect, jni_str!("bottom"), jni_sig!("I"))?.i()?;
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
        if !cutout.as_raw().is_null() {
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
