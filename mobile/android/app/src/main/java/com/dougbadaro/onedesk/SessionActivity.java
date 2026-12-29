package com.dougbadaro.onedesk;

import android.app.Activity;
import android.app.AlertDialog;
import android.content.Intent;
import android.content.res.ColorStateList;
import android.graphics.drawable.GradientDrawable;
import android.graphics.drawable.RippleDrawable;
import android.os.Bundle;
import android.os.SystemClock;
import android.net.Uri;
import android.view.Gravity;
import android.view.View;
import android.view.WindowManager;
import android.widget.Button;
import android.widget.LinearLayout;
import android.widget.TextView;
import android.widget.Toast;

import androidx.core.graphics.Insets;
import androidx.core.view.ViewCompat;
import androidx.core.view.WindowInsetsCompat;

import java.io.IOException;
import java.io.OutputStream;
import java.nio.charset.StandardCharsets;

public final class SessionActivity extends Activity {
    static {
        System.loadLibrary("onedesk_android");
    }

    private static native long nativeOpen(String invitation, boolean saved) throws IOException;
    private static native void nativeReceive(long handle, Viewer viewer, boolean reporting) throws IOException;
    private static native boolean nativeLatency(long handle, int[] output);
    private static native void nativeProfile(long handle, int profile);
    private static native void nativeInterrupt(long handle);
    private static native void nativeClose(long handle);

    private TextView sessionStatus;
    private TextView latency;
    private final int[] latencyReading = new int[7];
    private static final String[] VIDEO_PROFILES = {"Resposta rápida", "Equilibrado", "Mais nítido", "Nativo sem perdas", "Alternar zoom 1:1"};
    private static final int SAVE_REPORT = 242;
    private volatile int videoProfile;
    private volatile boolean actualSize;
    private volatile SessionReport report;
    private boolean exporting;
    private long lastProfileSent = -3000;
    private ScreenView screen;
    private Viewer viewer;
    private SavedPc savedPc;

    @Override
    protected void onCreate(Bundle state) {
        super.onCreate(state);
        videoProfile = Math.max(0, Math.min(3,
                getPreferences(MODE_PRIVATE).getInt("native_video_profile", 3)));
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
        latency.setText("Dados da sessão");
        latency.setTooltipText("Toque para ver os tempos e os testes da sessão.");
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
        end.setOnClickListener(ignored -> {
            if (report == null) {
                complete(null);
            } else {
                new AlertDialog.Builder(this).setTitle("Encerrar sessão")
                        .setMessage("O teste desta sessão fica disponível enquanto esta tela estiver aberta.")
                        .setNeutralButton("Relatório", (dialog, which) -> diagnosticOptions())
                        .setPositiveButton("Encerrar", (dialog, which) -> complete(null))
                        .setNegativeButton("Voltar", null).show();
            }
        });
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
        if (exporting) {
            super.onStop();
            return;
        }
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
            SessionReport activeReport = report;
            if (measured && activeReport != null) {
                activeReport.window(latencyReading, videoProfile + 1, active.lastRoute);
            }
            if (measured) {
                int format = latencyReading[1] >= 0 ? R.string.session_mean_latency : R.string.session_latency;
                String value = getString(format, latencyReading[0]);
                if (!value.contentEquals(latency.getText())) latency.setText(value);
            } else {
                latency.setText("Dados da sessão");
            }
            latency.postDelayed(this, 750);
        }
    };

    private void showLatencyDetails() {
        Viewer active = viewer;
        if (active == null) return;
        if (!nativeLatency(active.nativeHandle, latencyReading)) {
            new AlertDialog.Builder(this).setTitle("Dados da sessão")
                    .setMessage("Aguardando uma nova medição.")
                    .setNeutralButton("Modo teste", (ignored, which) -> diagnosticOptions())
                    .setPositiveButton("Imagem", (ignored, which) -> chooseProfile())
                    .setNegativeButton("Fechar", null).show();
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
                .setNegativeButton("Fechar", null)
                .setNeutralButton("Modo teste", (ignored, which) -> diagnosticOptions())
                .setPositiveButton("Imagem", (ignored, which) -> chooseProfile());
        details.append("\n\nImagem solicitada  ").append(VIDEO_PROFILES[videoProfile]);
        dialog.setMessage(details);
        dialog.show();
    }

    private void chooseProfile() {
        new AlertDialog.Builder(this)
                .setTitle("Qualidade de imagem")
                .setSingleChoiceItems(VIDEO_PROFILES, videoProfile, (dialog, choice) -> {
                    if (choice == 4) {
                        actualSize = screen.toggleActualSize();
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

    private void diagnosticOptions() {
        SessionReport current = report;
        new AlertDialog.Builder(this)
                .setTitle("Teste de transmissão")
                .setMessage(current == null ? "Grava até 60 segundos de medições. O relatório não contém imagens, convites ou endereços de rede."
                        : current.active() ? "Gravação em andamento. Salvar encerra a coleta." : "Coleta encerrada. Salve o relatório para anexar na conversa.")
                .setNegativeButton("Fechar", null)
                .setPositiveButton(current == null ? "Iniciar teste" : "Salvar CSV", (ignored, which) -> {
                    if (current == null) {
                        report = new SessionReport();
                        Toast.makeText(this, "Teste iniciado. Use a tela normalmente por até 60 s.", Toast.LENGTH_SHORT).show();
                    } else {
                        Intent output = new Intent(Intent.ACTION_CREATE_DOCUMENT)
                                .addCategory(Intent.CATEGORY_OPENABLE).setType("text/csv")
                                .putExtra(Intent.EXTRA_TITLE, "OneDesk-diagnostico.csv");
                        try {
                            exporting = true;
                            startActivityForResult(output, SAVE_REPORT);
                        } catch (android.content.ActivityNotFoundException error) {
                            exporting = false;
                            Toast.makeText(this, "O Android não abriu o seletor de arquivos.", Toast.LENGTH_SHORT).show();
                        }
                    }
                }).show();
    }

    @Override
    protected void onActivityResult(int request, int result, Intent data) {
        super.onActivityResult(request, result, data);
        if (request != SAVE_REPORT) return;
        exporting = false;
        SessionReport current = report;
        Uri destination = data == null ? null : data.getData();
        if (result != RESULT_OK || destination == null || current == null) return;
        new Thread(() -> {
            try (OutputStream output = getContentResolver().openOutputStream(destination)) {
                if (output == null) throw new IOException("Destino indisponível");
                output.write(current.snapshot().getBytes(StandardCharsets.UTF_8));
                runOnUiThread(() -> Toast.makeText(this, "Relatório salvo. Anexe o CSV na conversa.", Toast.LENGTH_LONG).show());
            } catch (IOException | SecurityException error) {
                runOnUiThread(() -> Toast.makeText(this, "Não foi possível salvar o relatório.", Toast.LENGTH_LONG).show());
            }
        }, "onedesk-export").start();
    }

    private final class Viewer implements Runnable {
        private final String text;
        private final boolean saved;
        private volatile boolean cancelled;
        private volatile long nativeHandle;
        private volatile long renderNanos;
        private volatile int lastRoute = -1;
        private boolean lastNative;
        private int lastWidth, lastHeight;
        private long lastSubmitNanos;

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

        public synchronized void drawFrame(int[] pixels, int width, int height, int route, int kind) {
            if (cancelled) return;
            long started = System.nanoTime();
            screen.drawFrame(pixels, width, height);
            long elapsed = System.nanoTime() - started;
            lastSubmitNanos = elapsed;
            renderNanos = renderNanos == 0 ? elapsed : (renderNanos * 7 + elapsed) / 8;
            boolean isNative = kind != 0;
            if (route == lastRoute && isNative == lastNative && width == lastWidth && height == lastHeight) return;
            lastRoute = route;
            lastNative = isNative;
            lastWidth = width;
            lastHeight = height;
            runOnUiThread(() -> {
                if (viewer != this) return;
                String label = route == 1 ? "Conexão direta" : route == 2 ? "Via relay" : "Visualizando o PC";
                sessionStatus.setText(isNative ? label + " · " + width + " × " + height + " sem perdas" : label);
            });
        }

        public void recordFrame(int sequence, int width, int height, int route, int kind,
                                int bytes, int tiles, int read, int decode) {
            SessionReport current = report;
            if (current != null) current.frame(sequence, videoProfile + 1, kind, route, width,
                    height, bytes, tiles, read, decode, lastSubmitNanos / 1000, actualSize);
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
                nativeReceive(handle, this, isReporting());
                if (!saved) {
                    synchronized (this) {
                        if (!cancelled) savedPc.save(text);
                    }
                }
                while (!cancelled) nativeReceive(handle, this, isReporting());
            } catch (IOException | RuntimeException error) {
                String detail = error.getMessage();
                runOnUiThread(() -> {
                    if (viewer == this) {
                        String message = detail == null ? "A conexão foi encerrada." : detail;
                        SessionReport current = report;
                        if (current == null) {
                            complete(message);
                        } else {
                            current.stop();
                            sessionStatus.setText(message);
                            diagnosticOptions();
                        }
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

    private boolean isReporting() {
        SessionReport current = report;
        return current != null && current.active();
    }
}
