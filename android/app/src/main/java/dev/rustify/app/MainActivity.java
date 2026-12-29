package dev.rustify.app;

import android.app.Activity;
import android.app.NativeActivity;
import android.content.Context;
import android.os.Bundle;
import android.view.KeyEvent;
import android.view.View;
import android.view.inputmethod.InputMethodManager;

/**
 * Main activity for Rustify on Android. Extends {@link NativeActivity} to load {@code librustify_app.so},
 * forward soft-keyboard Unicode text committed via {@code ACTION_MULTIPLE}, and expose IME visibility
 * control on the UI thread.
 */
public final class MainActivity extends NativeActivity {
    static {
        System.loadLibrary("rustify_app");
    }

    /** Implemented in Rust ({@code crates/rustify/src/lib.rs}). */
    private static native void nativeCommitCodePoint(int codePoint);

    @Override
    protected void onCreate(Bundle savedInstanceState) {
        super.onCreate(savedInstanceState);
        View decor = getWindow().getDecorView();
        decor.setFocusable(true);
        decor.setFocusableInTouchMode(true);
    }

    @Override
    public boolean dispatchKeyEvent(KeyEvent event) {
        if (event.getAction() == KeyEvent.ACTION_MULTIPLE
                && event.getKeyCode() == KeyEvent.KEYCODE_UNKNOWN) {
            String chars = event.getCharacters();
            if (chars != null && !chars.isEmpty()) {
                chars.codePoints().forEach(MainActivity::nativeCommitCodePoint);
                return true;
            }
        }
        return super.dispatchKeyEvent(event);
    }

    /** Shows or hides the soft keyboard safely on the Java UI thread. */
    public static void setImeVisible(final Activity activity, final boolean visible) {
        if (activity == null) {
            return;
        }
        activity.runOnUiThread(() -> {
            InputMethodManager imm =
                    (InputMethodManager) activity.getSystemService(Context.INPUT_METHOD_SERVICE);
            if (imm == null) {
                return;
            }
            View decor = activity.getWindow().getDecorView();
            if (visible) {
                decor.setFocusableInTouchMode(true);
                decor.requestFocus();
                imm.showSoftInput(decor, InputMethodManager.SHOW_IMPLICIT);
            } else {
                imm.hideSoftInputFromWindow(decor.getWindowToken(), 0);
            }
        });
    }
}
