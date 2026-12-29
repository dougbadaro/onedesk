package com.dougbadaro.onedesk;

import android.app.Activity;
import android.app.AlertDialog;
import android.content.ClipData;
import android.content.ClipboardManager;
import android.content.Intent;
import android.widget.Button;

import com.facebook.react.ReactPackage;
import com.facebook.react.bridge.BaseActivityEventListener;
import com.facebook.react.bridge.LifecycleEventListener;
import com.facebook.react.bridge.NativeModule;
import com.facebook.react.bridge.Promise;
import com.facebook.react.bridge.ReactApplicationContext;
import com.facebook.react.bridge.ReactContextBaseJavaModule;
import com.facebook.react.bridge.ReactMethod;
import com.facebook.react.uimanager.ViewManager;

import java.util.Collections;
import java.util.List;

public final class OneDeskPackage implements ReactPackage {
    @Override
    public List<NativeModule> createNativeModules(ReactApplicationContext context) {
        return Collections.singletonList(new OneDeskPlatform(context));
    }

    @Override
    @SuppressWarnings("rawtypes")
    public List<ViewManager> createViewManagers(ReactApplicationContext context) {
        return Collections.emptyList();
    }

    public static final class OneDeskPlatform extends ReactContextBaseJavaModule
            implements LifecycleEventListener {
        private static final int VIEW_SCREEN = 204;
        private final SavedPc savedPc;
        private Promise pending;
        private AlertDialog updateDialog;
        private ApkUpdater updater;

        OneDeskPlatform(ReactApplicationContext context) {
            super(context);
            savedPc = new SavedPc(context);
            context.addLifecycleEventListener(this);
            context.addActivityEventListener(new BaseActivityEventListener() {
                @Override
                public void onActivityResult(Activity activity, int request, int result, Intent data) {
                    if (request != VIEW_SCREEN || pending == null) return;
                    Promise operation = pending;
                    pending = null;
                    operation.resolve(data == null ? null : data.getStringExtra("notice"));
                }
            });
        }

        @Override
        public String getName() {
            return "OneDeskPlatform";
        }

        @ReactMethod
        public void saved(Promise promise) {
            promise.resolve(savedPc.load() != null);
        }

        @ReactMethod
        public void forget(Promise promise) {
            savedPc.forget();
            promise.resolve(savedPc.load() == null);
        }

        @ReactMethod
        public void paste(Promise promise) {
            withActivity(promise, activity -> {
                ClipboardManager clipboard = activity.getSystemService(ClipboardManager.class);
                ClipData clip = clipboard == null ? null : clipboard.getPrimaryClip();
                CharSequence text = clip == null || clip.getItemCount() == 0
                        ? null : clip.getItemAt(0).getText();
                promise.resolve(text == null ? null : text.toString());
            });
        }

        @ReactMethod
        public void open(String invite, boolean saved, Promise promise) {
            withActivity(promise, activity -> {
                if (pending != null) {
                    promise.reject("session", "Uma sessão já está aberta.");
                    return;
                }
                Intent intent = new Intent(activity, SessionActivity.class)
                        .putExtra("saved", saved);
                if (!saved) intent.putExtra("invite", invite);
                pending = promise;
                try {
                    activity.startActivityForResult(intent, VIEW_SCREEN);
                } catch (RuntimeException error) {
                    pending = null;
                    promise.reject("session", error);
                }
            });
        }

        @ReactMethod
        public void updates(Promise promise) {
            withActivity(promise, activity -> {
                if (updateDialog == null) {
                    Button action = new Button(activity);
                    action.setAllCaps(false);
                    updater = new ApkUpdater(activity, action);
                    updateDialog = new AlertDialog.Builder(activity)
                            .setTitle("Atualizações")
                            .setView(action)
                            .setNegativeButton("Fechar", null)
                            .create();
                }
                updateDialog.show();
                updater.check();
                promise.resolve(null);
            });
        }

        @Override
        public void onHostResume() {
            if (updater != null) updater.resumeInstall();
        }

        @Override
        public void onHostPause() {}

        @Override
        public void onHostDestroy() {
            if (updateDialog != null) updateDialog.dismiss();
            updateDialog = null;
            updater = null;
            if (pending != null) {
                pending.resolve(null);
                pending = null;
            }
        }

        private void withActivity(Promise promise, java.util.function.Consumer<Activity> action) {
            Activity activity = getReactApplicationContext().getCurrentActivity();
            if (activity == null) {
                promise.reject("activity", "O OneDesk não está em primeiro plano.");
                return;
            }
            activity.runOnUiThread(() -> {
                if (activity.isFinishing() || activity.isDestroyed()) {
                    promise.reject("activity", "A tela do OneDesk foi fechada.");
                } else {
                    action.accept(activity);
                }
            });
        }
    }
}
