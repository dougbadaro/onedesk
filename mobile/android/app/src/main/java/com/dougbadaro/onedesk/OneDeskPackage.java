package com.dougbadaro.onedesk;

import android.app.Activity;
import android.content.ClipData;
import android.content.ClipboardManager;
import android.content.Intent;

import com.facebook.react.ReactPackage;
import com.facebook.react.bridge.BaseActivityEventListener;
import com.facebook.react.bridge.Arguments;
import com.facebook.react.bridge.WritableArray;
import com.facebook.react.bridge.WritableMap;
import com.facebook.react.modules.core.DeviceEventManagerModule;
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
        private final ApkUpdater updater;

        OneDeskPlatform(ReactApplicationContext context) {
            super(context);
            savedPc = new SavedPc(context);
            updater = new ApkUpdater(context, this::emitUpdate);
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
        public void computers(Promise promise) {
            try {
                WritableArray result = Arguments.createArray();
                for (RecentComputers.Computer device : savedPc.list()) {
                    WritableMap summary = Arguments.createMap();
                    summary.putString("id", device.id);
                    summary.putString("name", device.name);
                    result.pushMap(summary);
                }
                promise.resolve(result);
            } catch (Exception error) {
                promise.reject("history", "Não foi possível ler os computadores salvos.");
            }
        }

        @ReactMethod
        public void forget(String id, Promise promise) {
            promise.resolve(savedPc.forget(id));
        }

        @ReactMethod
        public void rename(String id, String name, Promise promise) {
            promise.resolve(savedPc.rename(id, name));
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
        public void open(String invite, String computer, Promise promise) {
            withActivity(promise, activity -> {
                if (pending != null) {
                    promise.reject("session", "Uma sessão já está aberta.");
                    return;
                }
                Intent intent = new Intent(activity, SessionActivity.class);
                if (computer == null) intent.putExtra("invite", invite);
                else intent.putExtra("computer", computer);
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
        public void checkUpdate(Promise promise) {
            withActivity(promise, activity -> {
                updater.check();
                promise.resolve(updateMap(updater.current()));
            });
        }

        @ReactMethod
        public void actOnUpdate(Promise promise) {
            withActivity(promise, activity -> {
                updater.act(activity);
                promise.resolve(null);
            });
        }

        private void emitUpdate(ApkUpdater.Offer offer) {
            ReactApplicationContext context = getReactApplicationContext();
            if (context.hasActiveReactInstance()) {
                context.getJSModule(DeviceEventManagerModule.RCTDeviceEventEmitter.class)
                        .emit("OneDeskUpdate", updateMap(offer));
            }
        }

        private static WritableMap updateMap(ApkUpdater.Offer offer) {
            if (offer == null) return null;
            WritableMap result = Arguments.createMap();
            result.putString("version", offer.versionName());
            result.putString("stage", offer.stage.name());
            result.putInt("progress", offer.progress);
            if (offer.error != null) result.putString("error", offer.error);
            return result;
        }

        @Override
        public void onHostResume() {
            Activity activity = getReactApplicationContext().getCurrentActivity();
            if (activity != null) updater.resumeInstall(activity);
            updater.check();
        }

        @Override
        public void onHostPause() {}

        @Override
        public void onHostDestroy() {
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
