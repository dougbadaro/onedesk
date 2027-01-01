package com.dougbadaro.onedesk;

import android.app.Activity;
import android.app.AlertDialog;
import android.content.ClipData;
import android.content.ClipDescription;
import android.content.ClipboardManager;
import android.content.Intent;
import android.content.res.ColorStateList;
import android.graphics.drawable.GradientDrawable;
import android.graphics.drawable.RippleDrawable;
import android.os.Bundle;
import android.os.Handler;
import android.os.Looper;
import android.os.PersistableBundle;
import android.os.SystemClock;
import android.view.Gravity;
import android.view.KeyEvent;
import android.view.View;
import android.view.WindowManager;
import android.widget.Button;
import android.widget.FrameLayout;
import android.widget.LinearLayout;
import android.widget.PopupWindow;
import android.widget.ScrollView;
import android.widget.TextView;
import android.widget.Toast;

import androidx.core.graphics.Insets;
import androidx.core.view.ViewCompat;
import androidx.core.view.WindowCompat;
import androidx.core.view.WindowInsetsCompat;

import java.io.IOException;

public final class SessionActivity extends Activity {
    static {
        System.loadLibrary("onedesk_android");
    }

    private static native long nativeOpen(String invitation, boolean saved) throws IOException;
    private static native void nativeReceive(long handle, Viewer viewer) throws IOException;
    private static native void nativeProfile(long handle, int profile);
    private static native void nativeInterrupt(long handle);
    private static native void nativeClose(long handle);
    private static native int nativeControlStatus(long handle);
    private static native void nativePoint(long handle, int x, int y, int button, boolean down, int wheel);
    private static native void nativeKey(long handle, int scan, boolean extended, boolean down);
    private static native void nativeText(long handle, String value);
    private static native void nativeRelease(long handle);
    private static native String nativeTakeClipboard(long handle);
    private static native boolean nativeCanSendClipboard(long handle);
    private static native boolean nativeSendClipboard(long handle, String value, boolean paste);
    private static final String RECEIVED_CLIP = "com.dougbadaro.onedesk.received_clip";
    private static final long BACKGROUND_TIMEOUT_MS = 90_000;

    private TextView sessionStatus;
    private static final String[] VIDEO_PROFILES = {"Resposta rápida", "Equilibrado", "Mais nítido", "Nativo sem perdas", "Alternar zoom 1:1"};
    private volatile int videoProfile;
    private long lastProfileSent = -3000;
    private ScreenView screen;
    private Viewer viewer;
    private SavedPc savedPc;
    private RemoteKeyboard keyboard;
    private Button keyboardButton;
    private boolean keyboardShown, inForeground;
    private long clipboardSeen = System.currentTimeMillis();
    private final Handler sessionHandler = new Handler(Looper.getMainLooper());
    private int controlStatus;
    private boolean viewOnly;
    private boolean touchEnabled;

    @Override
    protected void onCreate(Bundle state) {
        super.onCreate(state);
        WindowCompat.setDecorFitsSystemWindows(getWindow(), false);
        videoProfile = Math.max(0, Math.min(3,
                getPreferences(MODE_PRIVATE).getInt("native_video_profile", 3)));
        savedPc = new SavedPc(this);
        String computer = getIntent().getStringExtra("computer");
        boolean saved = computer != null;
        String invite = saved ? savedPc.load(computer) : getIntent().getStringExtra("invite");
        getIntent().removeExtra("invite");
        if (invite == null) {
            complete(saved ? "Não foi possível abrir o convite salvo." : "Cole o convite completo do OneDesk.");
            return;
        }

        LinearLayout root = new LinearLayout(this);
        root.setOrientation(LinearLayout.VERTICAL);
        root.setBackgroundColor(0xff131313);
        ViewCompat.setOnApplyWindowInsetsListener(root, (view, insets) -> {
            Insets bars = insets.getInsets(WindowInsetsCompat.Type.systemBars()
                    | WindowInsetsCompat.Type.displayCutout());
            Insets ime = insets.getInsets(WindowInsetsCompat.Type.ime());
            view.setPadding(bars.left, bars.top, bars.right, Math.max(bars.bottom, ime.bottom));
            keyboardShown = insets.isVisible(WindowInsetsCompat.Type.ime());
            if (keyboardButton != null) keyboardButton.setContentDescription(keyboardAction());
            return insets;
        });

        sessionStatus = new TextView(this);
        sessionStatus.setText("Conectando…");
        sessionStatus.setTextColor(0xfff5f1f8);
        sessionStatus.setTextSize(16);
        sessionStatus.setGravity(Gravity.CENTER);
        sessionStatus.setAccessibilityLiveRegion(View.ACCESSIBILITY_LIVE_REGION_POLITE);
        Button menu = sessionButton("•••", "Menu da sessão");
        menu.setOnClickListener(this::showSessionMenu);
        keyboardButton = sessionButton("⌨", keyboardAction());
        keyboardButton.setEnabled(false);
        keyboardButton.setOnClickListener(ignored -> toggleKeyboard());

        screen = new ScreenView(this);
        FrameLayout viewport = new FrameLayout(this);
        viewport.addView(screen, new FrameLayout.LayoutParams(-1, -1));
        viewport.addView(screen.cursorOverlay(), new FrameLayout.LayoutParams(-1, -1));
        viewport.addView(sessionStatus, new FrameLayout.LayoutParams(-2, -2, Gravity.CENTER));
        LinearLayout controls = new LinearLayout(this);
        controls.setOrientation(LinearLayout.VERTICAL);
        LinearLayout.LayoutParams keyboardSlot = new LinearLayout.LayoutParams(dp(48), dp(48));
        keyboardSlot.bottomMargin = dp(2);
        controls.addView(keyboardButton, keyboardSlot);
        controls.addView(menu, new LinearLayout.LayoutParams(dp(48), dp(48)));
        viewport.addView(controls, new FrameLayout.LayoutParams(dp(48), -2,
                Gravity.END | Gravity.CENTER_VERTICAL));
        keyboard = new RemoteKeyboard(this, new RemoteKeyboard.Input() {
            @Override public void text(String value) { nativeText(handle(), value); }
            @Override public void key(int scan, boolean extended, boolean down) {
                nativeKey(handle(), scan, extended, down);
            }
        });
        viewport.addView(keyboard, new FrameLayout.LayoutParams(1, 1, Gravity.BOTTOM));
        root.addView(viewport, new LinearLayout.LayoutParams(-1, 0, 1f));
        setContentView(root);
        getWindow().addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON);
        viewer = new Viewer(invite, saved);
        new Thread(viewer, "onedesk-viewer").start();
    }

    private Button sessionButton(String symbol, String description) {
        Button button = new Button(this);
        button.setText(symbol);
        button.setContentDescription(description);
        button.setAllCaps(false);
        button.setTextColor(0xfff8f8f8);
        button.setTextSize(16);
        button.setPadding(0, 0, 0, 0);
        button.setMinWidth(0);
        button.setMinimumWidth(0);
        button.setStateListAnimator(null);
        GradientDrawable pill = new GradientDrawable();
        pill.setColor(0xee19191e);
        pill.setCornerRadius(dp(6));
        button.setBackground(new RippleDrawable(ColorStateList.valueOf(0x33ffffff), pill, null));
        return button;
    }

    private String keyboardAction() {
        return keyboardShown ? "Ocultar teclado virtual" : "Abrir teclado virtual";
    }

    private void toggleKeyboard() {
        if (keyboardShown) keyboard.close();
        else if (touchEnabled && controlStatus == 1) keyboard.open();
    }

    private void syncClipboard(long active) {
        if (!inForeground || !hasWindowFocus() || active == 0) return;
        ClipboardManager manager = getSystemService(ClipboardManager.class);
        if (manager == null) return;
        if (touchEnabled && nativeCanSendClipboard(active)) {
            ClipDescription description = manager.getPrimaryClipDescription();
            if (description != null && description.getTimestamp() > clipboardSeen) {
                clipboardSeen = description.getTimestamp();
                PersistableBundle extras = description.getExtras();
                if (description.hasMimeType("text/*")
                        && (extras == null || !extras.getBoolean(RECEIVED_CLIP))) {
                    ClipData clip = manager.getPrimaryClip();
                    CharSequence local = clip != null && clip.getItemCount() > 0
                            ? clip.getItemAt(0).getText() : null;
                    if (local != null && nativeSendClipboard(active, local.toString(), false)) {
                        // A pending remote copy must not replace the latest local copy.
                        nativeTakeClipboard(active);
                        return;
                    }
                }
            }
        }
        String text = nativeTakeClipboard(active);
        if (text == null) return;
        ClipData copied = ClipData.newPlainText("OneDesk", text);
        PersistableBundle extras = new PersistableBundle();
        extras.putBoolean("android.content.extra.IS_SENSITIVE", true);
        extras.putBoolean(RECEIVED_CLIP, true);
        copied.getDescription().setExtras(extras);
        manager.setPrimaryClip(copied);
    }

    private long handle() {
        Viewer active = viewer;
        return active == null ? 0 : active.nativeHandle;
    }

    private void refreshControl() {
        long active = handle();
        controlStatus = active == 0 ? 0 : nativeControlStatus(active);
        boolean enabled = controlStatus > 0 && !viewOnly;
        keyboardButton.setEnabled(keyboardShown || (enabled && controlStatus == 1));
        if (enabled != touchEnabled) {
            if (!enabled) nativeRelease(active);
            touchEnabled = enabled;
            screen.setPointer(enabled ? (x, y, button, down, wheel) ->
                    nativePoint(handle(), x, y, button, down, wheel) : null);
        }
    }

    private void showSessionMenu(View anchor) {
        refreshControl();
        LinearLayout items = new LinearLayout(this);
        items.setOrientation(LinearLayout.VERTICAL);
        items.setPadding(dp(4), dp(4), dp(4), dp(4));
        ScrollView scroll = new ScrollView(this);
        scroll.addView(items);
        int width = Math.min(dp(272), Math.max(1, anchor.getRootView().getWidth() - dp(16)));
        PopupWindow popup = new PopupWindow(scroll, width, -2, true);
        GradientDrawable panel = new GradientDrawable();
        panel.setColor(0xff202025);
        panel.setCornerRadius(dp(8));
        panel.setStroke(dp(1), 0xff45414f);
        popup.setBackgroundDrawable(panel);
        popup.setOutsideTouchable(true);
        popup.setElevation(dp(8));
        addSessionAction(items, popup, keyboardAction(), keyboardButton.isEnabled(), false, this::toggleKeyboard);
        addSessionAction(items, popup, viewOnly ? "Ativar controle" : "Só visualizar", controlStatus > 0, false, () -> {
            viewOnly = !viewOnly;
            refreshControl();
        });
        addSessionAction(items, popup, "Qualidade e tamanho da imagem", true, false, this::chooseProfile);
        addSessionAction(items, popup, "Encerrar sessão", true, true, () -> complete(null));
        popup.showAsDropDown(anchor, -dp(8), 0, Gravity.END);
    }

    private void addSessionAction(LinearLayout items, PopupWindow popup, String label,
                                  boolean enabled, boolean destructive, Runnable action) {
        Button button = new Button(this);
        button.setText(label);
        button.setAllCaps(false);
        button.setTextSize(14);
        button.setGravity(Gravity.START | Gravity.CENTER_VERTICAL);
        button.setMinHeight(dp(48));
        button.setPadding(dp(12), dp(8), dp(12), dp(8));
        button.setTextColor(!enabled ? 0xff908b9d : destructive ? 0xffffa7b4 : 0xfff0edf5);
        button.setEnabled(enabled);
        button.setStateListAnimator(null);
        GradientDrawable mask = new GradientDrawable();
        mask.setColor(0xffffffff);
        mask.setCornerRadius(dp(5));
        button.setBackground(new RippleDrawable(ColorStateList.valueOf(0x30cfb9ff), null, mask));
        button.setOnClickListener(ignored -> {
            popup.dismiss();
            action.run();
        });
        items.addView(button, new LinearLayout.LayoutParams(-1, -2));
    }

    @Override public boolean dispatchKeyEvent(KeyEvent event) {
        if (touchEnabled && event.getAction() == KeyEvent.ACTION_DOWN
                && event.isCtrlPressed() && event.getKeyCode() == KeyEvent.KEYCODE_V) {
            syncClipboard(handle());
        }
        if (touchEnabled && keyboard != null && keyboard.forward(event)) return true;
        return super.dispatchKeyEvent(event);
    }

    @Override protected void onPause() {
        inForeground = false;
        if (screen != null) screen.cancelPointerGesture();
        nativeRelease(handle());
        super.onPause();
    }

    @Override protected void onResume() {
        super.onResume();
        inForeground = true;
        sessionHandler.removeCallbacks(expireBackgroundSession);
        if (viewer != null) sessionHandler.post(refreshSession);
    }

    @Override public void onWindowFocusChanged(boolean focused) {
        super.onWindowFocusChanged(focused);
        if (focused) syncClipboard(handle());
    }

    private int dp(int value) {
        return Math.round(value * getResources().getDisplayMetrics().density);
    }

    private void complete(String message) {
        setResult(RESULT_OK, new Intent().putExtra("notice", message));
        finish();
    }

    @Override
    protected void onStop() {
        sessionHandler.removeCallbacks(refreshSession);
        if (isFinishing()) stopViewer();
        else if (viewer != null) {
            sessionHandler.postDelayed(expireBackgroundSession, BACKGROUND_TIMEOUT_MS);
        }
        super.onStop();
    }

    @Override protected void onDestroy() {
        sessionHandler.removeCallbacks(expireBackgroundSession);
        sessionHandler.removeCallbacks(refreshSession);
        stopViewer();
        super.onDestroy();
    }

    private final Runnable expireBackgroundSession = () -> {
        if (!inForeground && viewer != null) {
            stopViewer();
            complete("A sessão foi encerrada enquanto o OneDesk estava em segundo plano.");
        }
    };

    private void stopViewer() {
        Viewer previous = viewer;
        viewer = null;
        if (previous != null) {
            previous.cancel();
            screen.clear();
        }
    }

    private final Runnable refreshSession = new Runnable() {
        @Override public void run() {
            Viewer active = viewer;
            if (active == null) return;
            refreshControl();
            syncClipboard(active.nativeHandle);
            long now = SystemClock.elapsedRealtime();
            if (active.nativeHandle != 0 && now - lastProfileSent >= 3000) {
                nativeProfile(active.nativeHandle, videoProfile + 1);
                lastProfileSent = now;
            }
            sessionHandler.postDelayed(this, 750);
        }
    };

    private void chooseProfile() {
        new AlertDialog.Builder(this, R.style.SessionDialog)
                .setTitle("Qualidade de imagem")
                .setSingleChoiceItems(VIDEO_PROFILES, videoProfile, (dialog, choice) -> {
                    if (choice == 4) {
                        screen.toggleActualSize();
                        dialog.dismiss();
                        return;
                    }
                    videoProfile = choice;
                    getPreferences(MODE_PRIVATE).edit().putInt("native_video_profile", choice).apply();
                    Viewer active = viewer;
                    if (active != null) nativeProfile(active.nativeHandle, choice + 1);
                    lastProfileSent = SystemClock.elapsedRealtime();
                    dialog.dismiss();
                })
                .setNegativeButton("Fechar", null)
                .show();
    }

    private final class Viewer implements Runnable {
        private final String text;
        private final boolean saved;
        private volatile boolean cancelled;
        private volatile long nativeHandle;
        private boolean firstFrame;

        Viewer(String text, boolean saved) {
            this.text = text;
            this.saved = saved;
        }

        synchronized void cancel() {
            cancelled = true;
            if (nativeHandle != 0) {
                nativeInterrupt(nativeHandle);
            }
        }

        public synchronized void drawFrame(int[] pixels, int width, int height) {
            if (cancelled) return;
            screen.drawFrame(pixels, width, height);
            if (!firstFrame) {
                firstFrame = true;
                runOnUiThread(() -> {
                    if (viewer == this) sessionStatus.setVisibility(View.GONE);
                });
            }
        }

        @Override
        public void run() {
            long handle = 0;
            try {
                handle = nativeOpen(text, saved);
                synchronized (this) {
                    if (cancelled) return;
                    nativeHandle = handle;
                }
                nativeProfile(handle, videoProfile + 1);
                nativeReceive(handle, this);
                if (!cancelled && !savedPc.save(text)) {
                    runOnUiThread(() -> Toast.makeText(SessionActivity.this,
                                "Não foi possível salvar este computador.", Toast.LENGTH_SHORT).show());
                }
                while (!cancelled) nativeReceive(handle, this);
            } catch (IOException | RuntimeException error) {
                String detail = error.getMessage();
                runOnUiThread(() -> {
                    if (viewer == this) {
                        String message = detail == null ? "A conexão foi encerrada." : detail;
                        complete(message);
                    }
                });
            } finally {
                synchronized (this) {
                    nativeHandle = 0;
                }
                // Keep the endpoint alive until its disconnect reaches the host.
                if (handle != 0) nativeClose(handle);
            }
        }
    }
}
