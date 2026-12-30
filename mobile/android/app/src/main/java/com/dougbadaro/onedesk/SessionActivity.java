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
import android.net.Uri;
import android.view.Gravity;
import android.view.KeyEvent;
import android.view.View;
import android.view.WindowManager;
import android.widget.Button;
import android.widget.FrameLayout;
import android.widget.LinearLayout;
import android.widget.PopupMenu;
import android.widget.TextView;
import android.widget.Toast;

import androidx.core.graphics.Insets;
import androidx.core.view.ViewCompat;
import androidx.core.view.WindowCompat;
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
    private RemoteKeyboard keyboard;
    private Button keyboardButton;
    private boolean keyboardShown, inForeground;
    private long clipboardSeen = System.currentTimeMillis();
    private boolean pasteRequested;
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

        LinearLayout toolbar = new LinearLayout(this);
        toolbar.setGravity(Gravity.CENTER);
        toolbar.setBackgroundColor(0xffb63830);
        toolbar.setPadding(dp(10), dp(4), dp(10), dp(4));
        sessionStatus = new TextView(this);
        sessionStatus.setText("Conectando ao PC…");
        sessionStatus.setTextColor(0xfff5f1f8);
        sessionStatus.setTextSize(13);
        sessionStatus.setGravity(Gravity.CENTER);
        sessionStatus.setAccessibilityLiveRegion(View.ACCESSIBILITY_LIVE_REGION_POLITE);
        LinearLayout sessionInfo = new LinearLayout(this);
        sessionInfo.setOrientation(LinearLayout.VERTICAL);
        sessionInfo.addView(sessionStatus);
        latency = new TextView(this);
        latency.setTextColor(0xfffdf3f1);
        latency.setTextSize(12);
        latency.setText("Dados da sessão");
        latency.setGravity(Gravity.CENTER);
        latency.setTooltipText("Toque para ver os tempos e os testes da sessão.");
        latency.setOnClickListener(ignored -> showLatencyDetails());
        sessionInfo.addView(latency);
        toolbar.addView(sessionInfo, new LinearLayout.LayoutParams(0, -2, 1f));
        Button menu = sessionButton("⌘", "Menu da sessão");
        menu.setOnClickListener(this::showSessionMenu);
        keyboardButton = sessionButton("⌨", keyboardAction());
        keyboardButton.setEnabled(false);
        keyboardButton.setOnClickListener(ignored -> toggleKeyboard());
        root.addView(toolbar, new LinearLayout.LayoutParams(-1, -2));

        screen = new ScreenView(this);
        FrameLayout viewport = new FrameLayout(this);
        viewport.addView(screen, new FrameLayout.LayoutParams(-1, -1));
        viewport.addView(screen.cursorOverlay(), new FrameLayout.LayoutParams(-1, -1));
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
        button.setTextSize(20);
        button.setPadding(0, 0, 0, 0);
        button.setMinWidth(0);
        button.setMinimumWidth(0);
        button.setStateListAnimator(null);
        GradientDrawable pill = new GradientDrawable();
        pill.setColor(0xee161616);
        pill.setCornerRadius(dp(11));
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
            if (pasteRequested || (description != null && description.getTimestamp() > clipboardSeen)) {
                boolean paste = pasteRequested;
                pasteRequested = false;
                if (description != null) clipboardSeen = Math.max(clipboardSeen, description.getTimestamp());
                PersistableBundle extras = description == null ? null : description.getExtras();
                boolean received = extras != null && extras.getBoolean(RECEIVED_CLIP);
                if (paste || !received) {
                    ClipData clip = description != null && description.hasMimeType("text/*")
                            ? manager.getPrimaryClip() : null;
                    CharSequence local = clip != null && clip.getItemCount() > 0
                            ? clip.getItemAt(0).getText() : null;
                    if (local != null && nativeSendClipboard(active, local.toString(), paste)) {
                        // A pending remote copy must not replace the latest local copy.
                        nativeTakeClipboard(active);
                        return;
                    }
                    if (paste) Toast.makeText(this, "Sem texto para colar no PC.", Toast.LENGTH_SHORT).show();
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
        PopupMenu popup = new PopupMenu(this, anchor, Gravity.END);
        popup.getMenu().add(0, 1, 0, keyboardAction()).setEnabled(keyboardButton.isEnabled());
        popup.getMenu().add(0, 2, 0, viewOnly ? "Ativar controle" : "Só visualizar").setEnabled(controlStatus > 0);
        popup.getMenu().add(0, 3, 0, "Qualidade e tamanho da imagem");
        popup.getMenu().add(0, 4, 0, "Dados da sessão");
        popup.getMenu().add(0, 5, 0, "Modo teste");
        popup.getMenu().add(0, 7, 0, "Copiar seleção do PC").setEnabled(touchEnabled);
        popup.getMenu().add(0, 8, 0, "Colar do tablet no PC")
                .setEnabled(touchEnabled && nativeCanSendClipboard(handle()));
        popup.getMenu().add(0, 6, 0, "Encerrar sessão");
        popup.setOnMenuItemClickListener(item -> {
            switch (item.getItemId()) {
                case 1: toggleKeyboard(); return true;
                case 2:
                    viewOnly = !viewOnly;
                    refreshControl();
                    return true;
                case 3: chooseProfile(); return true;
                case 4: showLatencyDetails(); return true;
                case 5: diagnosticOptions(); return true;
                case 8:
                    pasteRequested = true;
                    anchor.post(() -> syncClipboard(handle()));
                    return true;
                case 7:
                    long active = handle();
                    nativeKey(active, 29, false, true);
                    nativeKey(active, 46, false, true);
                    nativeKey(active, 46, false, false);
                    nativeKey(active, 29, false, false);
                    return true;
                case 6:
                    if (report == null) complete(null);
                    else new AlertDialog.Builder(this).setTitle("Encerrar sessão")
                            .setMessage("Salve o relatório do teste antes de sair.")
                            .setNeutralButton("Relatório", (dialog, which) -> diagnosticOptions())
                            .setPositiveButton("Encerrar", (dialog, which) -> complete(null))
                            .setNegativeButton("Voltar", null).show();
                    return true;
                default: return false;
            }
        });
        popup.show();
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
        if (latency != null && viewer != null) latency.post(refreshLatency);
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
        if (latency != null) latency.removeCallbacks(refreshLatency);
        if (isFinishing()) stopViewer();
        else if (!exporting && viewer != null) {
            sessionHandler.postDelayed(expireBackgroundSession, BACKGROUND_TIMEOUT_MS);
        }
        super.onStop();
    }

    @Override protected void onDestroy() {
        sessionHandler.removeCallbacks(expireBackgroundSession);
        if (latency != null) latency.removeCallbacks(refreshLatency);
        stopViewer();
        super.onDestroy();
    }

    private final Runnable expireBackgroundSession = () -> {
        if (!inForeground && !exporting && viewer != null) {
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

    private final Runnable refreshLatency = new Runnable() {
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
            boolean measured = nativeLatency(active.nativeHandle, latencyReading);
            SessionReport activeReport = report;
            if (measured && activeReport != null) {
                activeReport.window(latencyReading, videoProfile + 1, active.lastRoute);
            }
            if (measured) {
                int format = latencyReading[1] >= 0 ? R.string.session_mean_latency : R.string.session_latency;
                String value = getString(format, latencyReading[0]) + " · " + controlLabel();
                if (!value.contentEquals(latency.getText())) latency.setText(value);
            } else {
                latency.setText(controlLabel());
            }
            latency.postDelayed(this, 750);
        }
    };

    private String controlLabel() {
        if (viewOnly) return "Só visualização";
        if (controlStatus == 2) return "Mouse ativo · atualize o PC para digitar";
        if (controlStatus == -2) return "Controle indisponível · confira a versão no PC";
        return controlStatus > 0 ? "Controle ativo" :
                controlStatus < 0 ? "Reconectando o controle…" : "Preparando controle…";
    }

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
                if (!cancelled && !savedPc.save(text)) {
                    runOnUiThread(() -> Toast.makeText(SessionActivity.this,
                                "Não foi possível salvar este computador.", Toast.LENGTH_SHORT).show());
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
