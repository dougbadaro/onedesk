package com.dougbadaro.onedesk;

import android.app.Activity;
import android.content.Intent;
import android.content.res.ColorStateList;
import android.graphics.drawable.GradientDrawable;
import android.graphics.drawable.RippleDrawable;
import android.os.Bundle;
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
    private static native int nativeLatency(long handle);
    private static native void nativeInterrupt(long handle);
    private static native void nativeClose(long handle);

    private TextView sessionStatus;
    private TextView latency;
    private ScreenView screen;
    private Viewer viewer;
    private SavedPc savedPc;

    @Override
    protected void onCreate(Bundle state) {
        super.onCreate(state);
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
        latency.setTooltipText("Tempo da captura até a confirmação, incluindo a volta da confirmação ao PC.");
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
            int millis = nativeLatency(active.nativeHandle);
            latency.setVisibility(millis < 0 ? View.GONE : View.VISIBLE);
            if (millis >= 0) {
                String value = getString(R.string.session_latency, millis);
                if (!value.contentEquals(latency.getText())) latency.setText(value);
            }
            latency.postDelayed(this, 750);
        }
    };

    private final class Viewer implements Runnable {
        private final String text;
        private final boolean saved;
        private volatile boolean cancelled;
        private volatile long nativeHandle;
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
            screen.drawFrame(pixels, width, height);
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
