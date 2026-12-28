package com.dougbadaro.onedesk;

import android.app.Activity;
import android.os.Bundle;
import android.text.InputFilter;
import android.text.InputType;
import android.view.KeyEvent;
import android.view.View;
import android.view.WindowManager;
import android.view.inputmethod.EditorInfo;
import android.view.inputmethod.InputMethodManager;
import android.widget.Button;
import android.widget.EditText;
import android.widget.LinearLayout;
import android.widget.TextView;

import java.io.IOException;

public final class MainActivity extends Activity {
    static {
        System.loadLibrary("onedesk_android");
    }

    private static native long nativeOpen(String invitation, boolean saved) throws IOException;
    private static native void nativeReceive(long handle, Viewer viewer) throws IOException;
    private static native void nativeInterrupt(long handle);
    private static native void nativeClose(long handle);

    private EditText invitation;
    private TextView status;
    private Button connect;
    private Button updateButton;
    private ScreenView screen;
    private ApkUpdater updater;
    private Viewer viewer;
    private SavedPc savedPc;
    private String savedInvite;
    private LinearLayout savedActions;

    @Override
    public void onCreate(Bundle savedInstanceState) {
        super.onCreate(savedInstanceState);
        savedPc = new SavedPc(this);
        savedInvite = savedPc.load();
        LinearLayout root = new LinearLayout(this);
        root.setOrientation(LinearLayout.VERTICAL);
        root.setPadding(dp(20), dp(12), dp(20), dp(12));

        TextView title = new TextView(this);
        title.setText("OneDesk");
        title.setTextSize(26);
        root.addView(title);

        invitation = new EditText(this);
        invitation.setHint("Cole o convite do PC");
        invitation.setSingleLine(true);
        invitation.setInputType(InputType.TYPE_CLASS_TEXT | InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS);
        invitation.setFreezesText(false);
        invitation.setSaveEnabled(false);
        invitation.setFilters(new InputFilter[] {new InputFilter.LengthFilter(512)});
        invitation.setImeOptions(EditorInfo.IME_ACTION_GO | EditorInfo.IME_FLAG_NO_PERSONALIZED_LEARNING);
        invitation.setOnEditorActionListener((view, action, event) -> {
            if (action == EditorInfo.IME_ACTION_GO
                    || (event != null && event.getKeyCode() == KeyEvent.KEYCODE_ENTER
                        && event.getAction() == KeyEvent.ACTION_UP)) {
                if (viewer == null) startViewer();
                return true;
            }
            return false;
        });
        root.addView(invitation);

        LinearLayout actions = new LinearLayout(this);
        connect = new Button(this);
        connect.setText("Conectar");
        connect.setOnClickListener(ignored -> {
            if (viewer == null) startViewer();
            else stopViewer("Sessão encerrada.");
        });
        actions.addView(connect);

        updateButton = new Button(this);
        updateButton.setText("Atualizar OneDesk");
        updateButton.setVisibility(View.GONE);
        actions.addView(updateButton);
        root.addView(actions);

        savedActions = new LinearLayout(this);
        Button reconnect = new Button(this);
        reconnect.setText("Reconectar ao PC salvo");
        reconnect.setOnClickListener(ignored -> {
            if (viewer == null && savedInvite != null) startViewer(savedInvite, true);
        });
        savedActions.addView(reconnect);
        Button forget = new Button(this);
        forget.setText("Esquecer PC");
        forget.setOnClickListener(ignored -> {
            savedPc.forget();
            savedInvite = null;
            showSavedActions();
        });
        savedActions.addView(forget);
        root.addView(savedActions);
        showSavedActions();

        status = new TextView(this);
        status.setText("Inicie o compartilhamento no PC e cole aqui o convite.");
        status.setAccessibilityLiveRegion(View.ACCESSIBILITY_LIVE_REGION_POLITE);
        status.setPadding(0, dp(6), 0, dp(8));
        root.addView(status);

        screen = new ScreenView(this);
        root.addView(screen, new LinearLayout.LayoutParams(-1, 0, 1f));
        setContentView(root);

        updater = new ApkUpdater(this, updateButton);
    }

    private int dp(int value) {
        return Math.round(getResources().getDisplayMetrics().density * value);
    }

    private void startViewer() {
        String text = invitation.getText().toString().trim();
        if (text.isEmpty()) {
            invitation.setError("Cole o convite completo do OneDesk.");
            return;
        }
        startViewer(text, false);
    }

    private void startViewer(String text, boolean saved) {
        InputMethodManager keyboard = getSystemService(InputMethodManager.class);
        if (keyboard != null) keyboard.hideSoftInputFromWindow(invitation.getWindowToken(), 0);
        invitation.setEnabled(false);
        connect.setText("Encerrar");
        status.setText("Conectando ao PC…");
        screen.clear();
        getWindow().addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON);
        viewer = new Viewer(text, saved);
        showSavedActions();
        new Thread(viewer, "onedesk-viewer").start();
    }

    private void stopViewer(String message) {
        Viewer previous = viewer;
        viewer = null;
        if (previous != null) previous.cancel();
        getWindow().clearFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON);
        invitation.setEnabled(true);
        connect.setText("Conectar");
        status.setText(message);
        screen.clear();
        showSavedActions();
    }

    private void showSavedActions() {
        savedActions.setVisibility(savedInvite != null && viewer == null ? View.VISIBLE : View.GONE);
    }

    @Override
    protected void onResume() {
        super.onResume();
        if (updater != null) {
            updater.resumeInstall();
            updater.check();
        }
    }

    @Override
    protected void onStop() {
        if (viewer != null) stopViewer("Sessão encerrada.");
        super.onStop();
    }

    private final class Viewer implements Runnable {
        private final String text;
        private final boolean saved;
        private volatile boolean cancelled;
        private long nativeHandle;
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
                    case 1: status.setText("Visualizando via conexão direta."); break;
                    case 2: status.setText("Visualizando via relay."); break;
                    default: status.setText("Visualizando a tela do PC.");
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
                        if (!cancelled && savedPc.save(text)) {
                            runOnUiThread(() -> {
                                if (viewer != this) return;
                                savedInvite = text;
                                invitation.setText("");
                            });
                        }
                    }
                }
                while (!cancelled) nativeReceive(handle, this);
            } catch (IOException | RuntimeException error) {
                String detail = error.getMessage();
                runOnUiThread(() -> {
                    if (viewer == this) {
                        stopViewer(detail == null ? "A conexão foi encerrada." : detail);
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
