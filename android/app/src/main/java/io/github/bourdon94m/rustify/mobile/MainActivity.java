package io.github.bourdon94m.rustify.mobile;

import android.Manifest;
import android.app.Activity;
import android.app.NativeActivity;
import android.content.Context;
import android.content.SharedPreferences;
import android.content.pm.PackageManager;
import android.os.Build;
import android.os.Bundle;
import android.view.KeyEvent;
import android.view.View;
import android.view.inputmethod.InputMethodManager;

/** The window of the app. Everything in it is drawn by the native code. */
public final class MainActivity extends NativeActivity {
    static {
        System.loadLibrary("rustify_mobile");
    }

    /** Tells the native code to let go of this activity. */
    private static native void nativeDestroyed();

    /** Forwards Unicode text committed via soft-keyboard ACTION_MULTIPLE events. */
    private static native void nativeCommitCodePoint(int codePoint);

    private static MainActivity front;

    @Override
    protected void onCreate(Bundle state) {
        // Before the native code starts, which may want the service at once.
        PlayerService.attach(getApplicationContext());
        super.onCreate(state);
        View decor = getWindow().getDecorView();
        decor.setFocusable(true);
        decor.setFocusableInTouchMode(true);
    }

    @Override
    protected void onResume() {
        super.onResume();
        front = this;
    }

    @Override
    protected void onPause() {
        if (front == this) {
            front = null;
        }
        super.onPause();
    }

    @Override
    protected void onDestroy() {
        nativeDestroyed();
        super.onDestroy();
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

    /** Asks once for the right to notify, if the app is in front. Playback does not need it. */
    static void askToNotify() {
        if (front == null || Build.VERSION.SDK_INT < 33
                || front.checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS)
                        == PackageManager.PERMISSION_GRANTED) {
            return;
        }
        SharedPreferences asked = front.getSharedPreferences("asked", Context.MODE_PRIVATE);
        if (!asked.getBoolean("notifications", false)) {
            asked.edit().putBoolean("notifications", true).apply();
            front.requestPermissions(new String[] {Manifest.permission.POST_NOTIFICATIONS}, 2);
        }
    }

    /** Asks once for Bluetooth Connect, needed to list paired devices on Android 12+. */
    static void askBluetoothConnect() {
        if (front == null || Build.VERSION.SDK_INT < 31
                || front.checkSelfPermission(Manifest.permission.BLUETOOTH_CONNECT)
                        == PackageManager.PERMISSION_GRANTED) {
            return;
        }
        front.requestPermissions(new String[] {Manifest.permission.BLUETOOTH_CONNECT}, 3);
    }

    /** Whether Bluetooth Connect permission is granted. */
    static boolean hasBluetoothConnect() {
        if (front == null) return false;
        if (Build.VERSION.SDK_INT < 31) return true;
        return front.checkSelfPermission(Manifest.permission.BLUETOOTH_CONNECT)
                == PackageManager.PERMISSION_GRANTED;
    }
}
