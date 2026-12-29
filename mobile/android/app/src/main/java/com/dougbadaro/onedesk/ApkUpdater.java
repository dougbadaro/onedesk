package com.dougbadaro.onedesk;

import android.app.Activity;
import android.content.ActivityNotFoundException;
import android.content.Intent;
import android.content.pm.PackageInfo;
import android.content.pm.PackageManager;
import android.content.pm.Signature;
import android.net.Uri;
import android.os.Build;
import android.os.SystemClock;
import android.provider.Settings;
import android.widget.Button;
import android.widget.Toast;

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
import java.util.regex.Matcher;
import java.util.regex.Pattern;

final class ApkUpdater {
    private static final String API = "https://api.github.com/repos/dougbadaro/onedesk/releases/latest";
    private static final String DOWNLOAD = "https://github.com/dougbadaro/onedesk/releases/download/";
    private static final Pattern VERSION = Pattern.compile("v(\\d{1,3})\\.(\\d{1,3})\\.(\\d{1,3})");
    private static final long MAX_APK = 100L * 1024 * 1024;
    private static final long CHECK_INTERVAL = 10 * 60 * 1000;

    private final Activity activity;
    private final Button button;
    private boolean awaitingPermission;
    private boolean apkReady;
    private long lastCheck = -CHECK_INTERVAL;

    ApkUpdater(Activity activity, Button button) {
        this.activity = activity;
        this.button = button;
        offerCheck("Verificar atualizações");
    }

    void check() {
        if (SystemClock.elapsedRealtime() - lastCheck >= CHECK_INTERVAL && !apkReady) {
            checkNow();
        }
    }

    private void offerCheck(String label) {
        button.setText(label);
        button.setEnabled(true);
        button.setOnClickListener(ignored -> checkNow());
    }

    private void checkNow() {
        if (!button.isEnabled()) return;
        lastCheck = SystemClock.elapsedRealtime();
        button.setEnabled(false);
        button.setText("Verificando…");
        new Thread(() -> {
            try {
                JSONObject release = new JSONObject(readRelease());
                String tag = release.getString("tag_name");
                int version = versionCode(tag);
                if (version <= installedVersion()) {
                    onUi(() -> offerCheck("Em dia · Verificar de novo"));
                    return;
                }
                for (int i = 0; i < release.getJSONArray("assets").length(); i++) {
                    JSONObject asset = release.getJSONArray("assets").getJSONObject(i);
                    if (!UpdateFileProvider.APK_NAME.equals(asset.optString("name"))
                            || !"uploaded".equals(asset.optString("state"))) continue;
                    boolean ready = hasVerifiedDownload(version);
                    onUi(() -> {
                        apkReady = ready;
                        button.setEnabled(true);
                        button.setText(ready ? "Instalar atualização" : "Baixar versão " + tag.substring(1));
                        button.setOnClickListener(ignored -> {
                            if (apkReady) install();
                            else download(tag, version);
                        });
                    });
                    return;
                }
                onUi(() -> offerCheck("Verificar de novo"));
            } catch (Exception ignored) {
                onUi(() -> offerCheck("Falha na consulta · Tentar de novo"));
            }
        }, "onedesk-update-check").start();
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

    private void download(String tag, int version) {
        button.setEnabled(false);
        button.setText("Baixando…");
        new Thread(() -> {
            File partial = null;
            try {
                partial = File.createTempFile("onedesk-update-", ".apk", activity.getCacheDir());
                HttpURLConnection connection = request(DOWNLOAD + tag + "/" + UpdateFileProvider.APK_NAME);
                try (InputStream input = connection.getInputStream();
                     FileOutputStream output = new FileOutputStream(partial)) {
                    byte[] chunk = new byte[65536];
                    long total = 0;
                    int count;
                    while ((count = input.read(chunk)) != -1) {
                        total += count;
                        if (total > MAX_APK) throw new IOException("O arquivo excede o tamanho esperado.");
                        output.write(chunk, 0, count);
                    }
                } finally {
                    connection.disconnect();
                }
                verify(partial, version);
                File apk = new File(activity.getCacheDir(), UpdateFileProvider.APK_NAME);
                Files.move(partial.toPath(), apk.toPath(), StandardCopyOption.REPLACE_EXISTING);
                onUi(() -> {
                    apkReady = true;
                    button.setEnabled(true);
                    button.setText("Instalar atualização");
                });
            } catch (Exception error) {
                onUi(() -> {
                    button.setEnabled(true);
                    button.setText("Tentar atualizar novamente");
                    Toast.makeText(activity, "Falha ao baixar ou verificar a atualização.", Toast.LENGTH_LONG).show();
                });
            } finally {
                if (partial != null) partial.delete();
            }
        }, "onedesk-update-download").start();
    }

    private boolean hasVerifiedDownload(int version) {
        File apk = new File(activity.getCacheDir(), UpdateFileProvider.APK_NAME);
        if (!apk.isFile()) return false;
        try {
            verify(apk, version);
            return true;
        } catch (PackageManager.NameNotFoundException | IOException ignored) {
            return false;
        }
    }

    @SuppressWarnings("deprecation")
    private void verify(File file, int version) throws PackageManager.NameNotFoundException, IOException {
        PackageManager manager = activity.getPackageManager();
        int flags = Build.VERSION.SDK_INT >= 28 ? PackageManager.GET_SIGNING_CERTIFICATES
                : PackageManager.GET_SIGNATURES;
        PackageInfo installed = manager.getPackageInfo(activity.getPackageName(), flags);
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
        return code(activity.getPackageManager().getPackageInfo(activity.getPackageName(), 0));
    }

    @SuppressWarnings("deprecation")
    private static long code(PackageInfo info) {
        return Build.VERSION.SDK_INT >= 28 ? info.getLongVersionCode() : info.versionCode;
    }

    void resumeInstall() {
        if (!awaitingPermission) return;
        awaitingPermission = false;
        if (activity.getPackageManager().canRequestPackageInstalls()) install();
    }

    private void install() {
        if (!new File(activity.getCacheDir(), UpdateFileProvider.APK_NAME).isFile()) {
            apkReady = false;
            button.setText("Baixar atualização");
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
            Toast.makeText(activity, "O Android não abriu o instalador.", Toast.LENGTH_LONG).show();
        }
    }

    private void onUi(Runnable action) {
        activity.runOnUiThread(() -> {
            if (!activity.isDestroyed() && !activity.isFinishing()) action.run();
        });
    }
}
