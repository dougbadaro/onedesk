package com.dougbadaro.onedesk;

import android.app.Activity;
import android.app.AlertDialog;
import android.content.Intent;
import android.content.res.ColorStateList;
import android.graphics.drawable.GradientDrawable;
import android.graphics.drawable.RippleDrawable;
import android.os.Bundle;
import android.os.SystemClock;
import android.view.Gravity;
import android.view.View;
import android.view.WindowManager;
import android.widget.Button;
import android.widget.LinearLayout;
import android.widget.TextView;

import androidx.core.graphics.Insets;
import androidx.core.view.ViewCompat;
import androidx.core.view.WindowInsetsCompat;

import java.io.IOException;

public final class SessionActivity extends Activity {
    static {
        System.loadLibrary("onedesk_android");
    }

    private static native long nativeOpen(String invitation, boolean saved) throws IOException;
    private static native void nativeReceive(long handle, Viewer viewer) throws IOException;
    private static native boolean nativeLatency(long handle, int[] output);
    private static native void nativeProfile(long handle, int profile);
    private static native void nativeInterrupt(long handle);
    private static native void nativeClose(long handle);

    private TextView sessionStatus;
    private TextView latency;
    private final int[] latencyReading = new int[3];
    private static final String[] VIDEO_PROFILES = {"Resposta rápida", "Equilibrado", "Mais nítido"};
    private int videoProfile;
    private boolean profileAvailable;
    private long lastProfileSent = -3000;
    private ScreenView screen;
    private Viewer viewer;
    private SavedPc savedPc;

    @Override
    protected void onCreate(Bundle state) {
        super.onCreate(state);
        videoProfile = Math.max(0, Math.min(VIDEO_PROFILES.length - 1,
                getPreferences(MODE_PRIVATE).getInt("video_profile", 1)));
        savedPc = new SavedPc(this);
        boolean saved = getIntent().getBooleanExtra("saved", false);
        String invite = saved ? savedPc.load() : getIntent().getStringExtra("invite");
        getIntent().removeExtra("invite");
        if (invite == null) {
            complete("Cole o convite completo do OneDesk.");
            return;
        }

        LinearLayout root = new LinearLayout(this);
        root.setOrientation(LinearLayout.VERTICAL);
        root.setBackgroundColor(0xff100d15);
        ViewCompat.setOnApplyWindowInsetsListener(root, (view, insets) -> {
            Insets bars = insets.getInsets(WindowInsetsCompat.Type.systemBars()
                    | WindowInsetsCompat.Type.displayCutout());
            view.setPadding(bars.left + dp(16), bars.top + dp(8),
                    bars.right + dp(16), bars.bottom + dp(12));
            return insets;
        });

        LinearLayout toolbar = new LinearLayout(this);
        toolbar.setGravity(Gravity.CENTER_VERTICAL);
        sessionStatus = new TextView(this);
        sessionStatus.setText("Conectando ao PC…");
        sessionStatus.setTextColor(0xfff5f1f8);
        sessionStatus.setTextSize(16);
        sessionStatus.setAccessibilityLiveRegion(View.ACCESSIBILITY_LIVE_REGION_POLITE);
        LinearLayout sessionInfo = new LinearLayout(this);
        sessionInfo.setOrientation(LinearLayout.VERTICAL);
        sessionInfo.addView(sessionStatus);
        latency = new TextView(this);
        latency.setTextColor(0xffbcb1cb);
        latency.setTextSize(12);
        latency.setVisibility(View.GONE);
        latency.setTooltipText("Toque para ver os tempos da sessão.");
        latency.setOnClickListener(ignored -> showLatencyDetails());
        sessionInfo.addView(latency);
        toolbar.addView(sessionInfo, new LinearLayout.LayoutParams(0, -2, 1f));
        Button end = new Button(this);
        end.setText("Encerrar");
        end.setAllCaps(false);
        end.setTextColor(0xffd5caff);
        end.setTextSize(15);
        end.setPadding(dp(18), 0, dp(18), 0);
        end.setMinimumHeight(dp(48));
        end.setStateListAnimator(null);
        GradientDrawable pill = new GradientDrawable();
        pill.setColor(0xff241b32);
        pill.setCornerRadius(dp(26));
        end.setBackground(new RippleDrawable(
                ColorStateList.valueOf(0x33d5caff), pill, null));
        end.setOnClickListener(ignored -> complete(null));
        toolbar.addView(end);
        root.addView(toolbar, new LinearLayout.LayoutParams(-1, -2));

        screen = new ScreenView(this);
        LinearLayout.LayoutParams viewport = new LinearLayout.LayoutParams(-1, 0, 1f);
        viewport.topMargin = dp(10);
        root.addView(screen, viewport);
        setContentView(root);
        getWindow().addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON);
        viewer = new Viewer(invite, saved);
        new Thread(viewer, "onedesk-viewer").start();
        latency.postDelayed(refreshLatency, 500);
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
        if (latency != null) latency.removeCallbacks(refreshLatency);
        Viewer previous = viewer;
        viewer = null;
        if (previous != null) {
            previous.cancel();
            screen.clear();
            if (!isFinishing()) complete(null);
        }
        super.onStop();
    }

    private final Runnable refreshLatency = new Runnable() {
        @Override public void run() {
            Viewer active = viewer;
            if (active == null) return;
            long now = SystemClock.elapsedRealtime();
            if (active.nativeHandle != 0 && now - lastProfileSent >= 3000) {
                nativeProfile(active.nativeHandle, videoProfile + 1);
                lastProfileSent = now;
            }
            boolean measured = nativeLatency(active.nativeHandle, latencyReading);
            profileAvailable |= measured && latencyReading[1] >= 0;
            latency.setVisibility(measured || profileAvailable ? View.VISIBLE : View.GONE);
            if (measured) {
                int format = latencyReading[1] >= 0 ? R.string.session_mean_latency : R.string.session_latency;
                String value = getString(format, latencyReading[0]);
                if (!value.contentEquals(latency.getText())) latency.setText(value);
            } else if (profileAvailable && !getString(R.string.session_quality).contentEquals(latency.getText())) {
                latency.setText(R.string.session_quality);
            }
            latency.postDelayed(this, 750);
        }
    };

    private void showLatencyDetails() {
        Viewer active = viewer;
        if (active == null) return;
        if (!nativeLatency(active.nativeHandle, latencyReading)) {
            if (profileAvailable) chooseProfile();
            return;
        }
        boolean hasDetails = latencyReading[1] >= 0;
        StringBuilder details = new StringBuilder(getString(
                hasDetails ? R.string.session_mean_latency : R.string.session_latency, latencyReading[0]));
        details.append("\nDa captura até o PC receber a confirmação do quadro.\n");
        if (hasDetails) {
            details.append("\nPreparação da imagem no PC  ").append(latencyReading[1]).append(" ms");
        }
        if (latencyReading[2] >= 0) {
            details.append("\nRede, ida e volta  ").append(latencyReading[2]).append(" ms");
        }
        long renderNanos = active.renderNanos;
        if (renderNanos > 0) {
            details.append("\nDesenho no tablet ou celular  ")
                    .append((renderNanos + 999999) / 1000000).append(" ms");
        }
        AlertDialog.Builder dialog = new AlertDialog.Builder(this)
                .setTitle("Latência da sessão")
                .setMessage(details)
                .setPositiveButton("Fechar", null);
        if (hasDetails) {
            details.append("\n\nImagem  ").append(VIDEO_PROFILES[videoProfile]);
            dialog.setMessage(details).setNeutralButton("Qualidade", (ignored, which) -> chooseProfile());
        }
        dialog.show();
    }

    private void chooseProfile() {
        new AlertDialog.Builder(this)
                .setTitle("Qualidade de imagem")
                .setSingleChoiceItems(VIDEO_PROFILES, videoProfile, (dialog, choice) -> {
                    videoProfile = choice;
                    getPreferences(MODE_PRIVATE).edit().putInt("video_profile", choice).apply();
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
        private volatile long renderNanos;
        private int lastRoute = -1;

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

        public synchronized void drawFrame(int[] pixels, int width, int height, int route) {
            if (cancelled) return;
            long started = System.nanoTime();
            screen.drawFrame(pixels, width, height);
            long elapsed = System.nanoTime() - started;
            renderNanos = renderNanos == 0 ? elapsed : (renderNanos * 7 + elapsed) / 8;
            if (route == lastRoute) return;
            lastRoute = route;
            runOnUiThread(() -> {
                if (viewer != this) return;
                switch (route) {
                    case 1: sessionStatus.setText("Visualizando via conexão direta."); break;
                    case 2: sessionStatus.setText("Visualizando via relay."); break;
                    default: sessionStatus.setText("Visualizando a tela do PC.");
                }
            });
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
                nativeReceive(handle, this);
                if (!saved) {
                    synchronized (this) {
                        if (!cancelled) savedPc.save(text);
                    }
                }
                while (!cancelled) nativeReceive(handle, this);
            } catch (IOException | RuntimeException error) {
                String detail = error.getMessage();
                runOnUiThread(() -> {
                    if (viewer == this) {
                        complete(detail == null ? "A conexão foi encerrada." : detail);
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
