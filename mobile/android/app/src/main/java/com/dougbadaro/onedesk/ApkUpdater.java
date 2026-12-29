package com.dougbadaro.onedesk;

import android.app.Activity;
import android.content.ActivityNotFoundException;
import android.content.Intent;
import android.content.Context;
import android.content.pm.PackageInfo;
import android.content.pm.PackageManager;
import android.content.pm.Signature;
import android.net.Uri;
import android.os.Build;
import android.os.SystemClock;
import android.os.Handler;
import android.os.Looper;
import android.provider.Settings;

import org.json.JSONObject;

import java.io.ByteArrayOutputStream;
import java.io.File;
import java.io.FileOutputStream;
import java.io.IOException;
import java.io.InputStream;
import java.net.HttpURLConnection;
import java.net.URL;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.StandardCopyOption;
import java.util.Arrays;
import java.util.function.Consumer;
import java.util.regex.Matcher;
import java.util.regex.Pattern;

final class ApkUpdater {
    private static final String API = "https://api.github.com/repos/dougbadaro/onedesk/releases/latest";
    private static final String DOWNLOAD = "https://github.com/dougbadaro/onedesk/releases/download/";
    private static final Pattern VERSION = Pattern.compile("v(\\d{1,3})\\.(\\d{1,3})\\.(\\d{1,3})");
    private static final long MAX_APK = 100L * 1024 * 1024;
    private static final long CHECK_INTERVAL = 10 * 60 * 1000;

    enum Stage { AVAILABLE, DOWNLOADING, READY }

    static final class Offer {
        final int version;
        final Stage stage;
        final int progress;
        final String error;

        Offer(int version, Stage stage, int progress, String error) {
            this.version = version;
            this.stage = stage;
            this.progress = progress;
            this.error = error;
        }

        String versionName() {
            return version / 1000000 + "." + version / 1000 % 1000 + "." + version % 1000;
        }
    }

    private final Context context;
    private final Handler main = new Handler(Looper.getMainLooper());
    private final Consumer<Offer> notify;
    private Offer offer;
    private boolean awaitingPermission;
    private boolean checking;
    private long lastCheck = -CHECK_INTERVAL;

    ApkUpdater(Context context, Consumer<Offer> notify) {
        this.context = context.getApplicationContext();
        this.notify = notify;
    }

    Offer current() {
        return offer;
    }

    void check() {
        if (checking || (offer != null && offer.stage != Stage.AVAILABLE)) return;
        long now = SystemClock.elapsedRealtime();
        if (now - lastCheck < CHECK_INTERVAL) return;
        lastCheck = now;
        checking = true;
        Offer previous = offer;
        new Thread(() -> {
            Offer result;
            try {
                int cachedVersion = verifiedDownload();
                result = cachedVersion > 0
                        ? new Offer(cachedVersion, Stage.READY, 100, null) : availableUpdate();
            } catch (Exception ignored) {
                main.post(() -> checking = false);
                return;
            }
            Offer latest = result;
            main.post(() -> {
                checking = false;
                if (offer == previous) publish(latest);
            });
        }, "onedesk-update-check").start();
    }

    private Offer availableUpdate() throws Exception {
        JSONObject release = new JSONObject(readRelease());
        int version = versionCode(release.getString("tag_name"));
        if (version <= installedVersion()) return null;
        org.json.JSONArray assets = release.getJSONArray("assets");
        for (int i = 0; i < assets.length(); i++) {
            JSONObject asset = assets.getJSONObject(i);
            if (UpdateFileProvider.APK_NAME.equals(asset.optString("name"))
                    && "uploaded".equals(asset.optString("state"))) {
                return new Offer(version, Stage.AVAILABLE, 0, null);
            }
        }
        return null;
    }

    void act(Activity activity) {
        if (offer == null) return;
        if (offer.stage == Stage.AVAILABLE) download(offer);
        else if (offer.stage == Stage.READY) install(activity);
    }

    private void publish(Offer next) {
        offer = next;
        notify.accept(next);
    }

    private static int versionCode(String tag) throws IOException {
        Matcher parts = VERSION.matcher(tag);
        if (!parts.matches()) throw new IOException("Versão de atualização inválida.");
        return Integer.parseInt(parts.group(1)) * 1000000
                + Integer.parseInt(parts.group(2)) * 1000 + Integer.parseInt(parts.group(3));
    }

    private static HttpURLConnection request(String url) throws IOException {
        HttpURLConnection connection = (HttpURLConnection) new URL(url).openConnection();
        connection.setConnectTimeout(10000);
        connection.setReadTimeout(20000);
        connection.setRequestProperty("User-Agent", "OneDesk-Android");
        return connection;
    }

    private static String readRelease() throws IOException {
        HttpURLConnection connection = request(API);
        connection.setRequestProperty("Accept", "application/vnd.github+json");
        try (InputStream input = connection.getInputStream();
             ByteArrayOutputStream data = new ByteArrayOutputStream()) {
            byte[] chunk = new byte[8192];
            int count;
            while ((count = input.read(chunk)) != -1) {
                if (data.size() + count > 256 * 1024) throw new IOException("Resposta muito grande.");
                data.write(chunk, 0, count);
            }
            return new String(data.toByteArray(), StandardCharsets.UTF_8);
        } finally {
            connection.disconnect();
        }
    }

    private void download(Offer requested) {
        int version = requested.version;
        publish(new Offer(version, Stage.DOWNLOADING, -1, null));
        new Thread(() -> {
            File partial = null;
            try {
                partial = File.createTempFile("onedesk-update-", ".apk", context.getCacheDir());
                String url = DOWNLOAD + "v" + requested.versionName() + "/" + UpdateFileProvider.APK_NAME;
                HttpURLConnection connection = request(url);
                try (InputStream input = connection.getInputStream();
                     FileOutputStream output = new FileOutputStream(partial)) {
                    byte[] chunk = new byte[65536];
                    long length = connection.getContentLengthLong();
                    long total = 0;
                    int lastProgress = -1;
                    int count;
                    while ((count = input.read(chunk)) != -1) {
                        total += count;
                        if (total > MAX_APK) throw new IOException("O arquivo excede o tamanho esperado.");
                        output.write(chunk, 0, count);
                        if (length > 0) {
                            int percent = (int) Math.min(100, total * 100 / length);
                            if (percent != lastProgress) {
                                lastProgress = percent;
                                main.post(() -> publish(new Offer(version, Stage.DOWNLOADING, percent, null)));
                            }
                        }
                    }
                } finally {
                    connection.disconnect();
                }
                verify(partial, version);
                File apk = new File(context.getCacheDir(), UpdateFileProvider.APK_NAME);
                Files.move(partial.toPath(), apk.toPath(), StandardCopyOption.REPLACE_EXISTING);
                main.post(() -> publish(new Offer(version, Stage.READY, 100, null)));
            } catch (Exception error) {
                main.post(() -> publish(new Offer(version, Stage.AVAILABLE, 0,
                        "Não foi possível baixar. Tente novamente.")));
            } finally {
                if (partial != null) partial.delete();
            }
        }, "onedesk-update-download").start();
    }

    private int verifiedDownload() {
        File apk = new File(context.getCacheDir(), UpdateFileProvider.APK_NAME);
        if (!apk.isFile()) return 0;
        try {
            PackageInfo downloaded = context.getPackageManager().getPackageArchiveInfo(apk.getPath(), 0);
            if (downloaded == null) return 0;
            int version = Math.toIntExact(code(downloaded));
            verify(apk, version);
            return version;
        } catch (PackageManager.NameNotFoundException | IOException | ArithmeticException ignored) {
            return 0;
        }
    }

    @SuppressWarnings("deprecation")
    private void verify(File file, int version) throws PackageManager.NameNotFoundException, IOException {
        PackageManager manager = context.getPackageManager();
        int flags = Build.VERSION.SDK_INT >= 28 ? PackageManager.GET_SIGNING_CERTIFICATES
                : PackageManager.GET_SIGNATURES;
        PackageInfo installed = manager.getPackageInfo(context.getPackageName(), flags);
        PackageInfo update = manager.getPackageArchiveInfo(file.getPath(), flags);
        if (update == null || !installed.packageName.equals(update.packageName)
                || code(update) != version || code(update) <= code(installed)) {
            throw new IOException("APK incompatível com o OneDesk instalado.");
        }
        Signature[] currentSigners = signatures(installed);
        Signature[] updateSigners = signatures(update);
        if (currentSigners == null || currentSigners.length == 0
                || !Arrays.equals(currentSigners, updateSigners)) {
            throw new IOException("Assinatura da atualização inválida.");
        }
    }

    @SuppressWarnings("deprecation")
    private static Signature[] signatures(PackageInfo info) {
        if (Build.VERSION.SDK_INT >= 28) {
            return info.signingInfo == null ? null : info.signingInfo.getApkContentsSigners();
        }
        return info.signatures;
    }

    private long installedVersion() throws PackageManager.NameNotFoundException {
        return code(context.getPackageManager().getPackageInfo(context.getPackageName(), 0));
    }

    @SuppressWarnings("deprecation")
    private static long code(PackageInfo info) {
        return Build.VERSION.SDK_INT >= 28 ? info.getLongVersionCode() : info.versionCode;
    }

    void resumeInstall(Activity activity) {
        if (!awaitingPermission) return;
        awaitingPermission = false;
        if (activity.getPackageManager().canRequestPackageInstalls()) install(activity);
    }

    private void install(Activity activity) {
        if (offer == null || offer.stage != Stage.READY) return;
        int version = offer.version;
        if (!new File(context.getCacheDir(), UpdateFileProvider.APK_NAME).isFile()) {
            publish(new Offer(version, Stage.AVAILABLE, 0, "Baixe novamente para instalar."));
            return;
        }
        try {
            if (!activity.getPackageManager().canRequestPackageInstalls()) {
                Intent permit = new Intent(Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES,
                        Uri.parse("package:" + activity.getPackageName()));
                awaitingPermission = true;
                activity.startActivity(permit);
                return;
            }
            Intent install = new Intent(Intent.ACTION_VIEW);
            install.setDataAndType(UpdateFileProvider.APK_URI, UpdateFileProvider.APK_MIME);
            install.addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION);
            activity.startActivity(install);
        } catch (ActivityNotFoundException | SecurityException error) {
            awaitingPermission = false;
            publish(new Offer(version, Stage.READY, 100, "O Android não abriu o instalador."));
        }
    }
}
