package com.dougbadaro.onedesk;

import android.content.Context;
import android.content.SharedPreferences;
import android.security.keystore.KeyGenParameterSpec;
import android.security.keystore.KeyProperties;
import android.util.Base64;

import org.json.JSONException;

import java.io.IOException;
import java.nio.charset.StandardCharsets;
import java.security.GeneralSecurityException;
import java.security.KeyStore;
import java.util.Arrays;
import java.util.List;

import javax.crypto.Cipher;
import javax.crypto.KeyGenerator;
import javax.crypto.SecretKey;
import javax.crypto.spec.GCMParameterSpec;

final class SavedPc {
    private static final String ALIAS = "onedesk.saved-pc";
    private static final String STORE = "AndroidKeyStore";
    private static final String INVITE = "invite";
    private static final String COMPUTERS = "computers";
    private static final Object LOCK = new Object();
    private static final int IV_SIZE = 12;
    private final SharedPreferences preferences;

    SavedPc(Context context) {
        preferences = context.getSharedPreferences("saved_pc", Context.MODE_PRIVATE);
    }

    private static SecretKey key(boolean create) throws GeneralSecurityException, IOException {
        KeyStore store = KeyStore.getInstance(STORE);
        store.load(null);
        SecretKey key = (SecretKey) store.getKey(ALIAS, null);
        if (key != null || !create) return key;
        KeyGenerator generator = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, STORE);
        generator.init(new KeyGenParameterSpec.Builder(ALIAS,
                KeyProperties.PURPOSE_ENCRYPT | KeyProperties.PURPOSE_DECRYPT)
                .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
                .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
                .build());
        return generator.generateKey();
    }

    private String decrypt(String value) throws GeneralSecurityException, IOException {
        if (value == null) return null;
        byte[] bytes = Base64.decode(value, Base64.NO_WRAP);
        SecretKey key = key(false);
        if (key == null || bytes.length <= IV_SIZE) throw new IOException("Histórico indisponível");
        Cipher cipher = Cipher.getInstance("AES/GCM/NoPadding");
        cipher.init(Cipher.DECRYPT_MODE, key, new GCMParameterSpec(128, bytes, 0, IV_SIZE));
        return new String(cipher.doFinal(bytes, IV_SIZE, bytes.length - IV_SIZE), StandardCharsets.UTF_8);
    }

    private RecentComputers read() throws GeneralSecurityException, JSONException, IOException {
        String records = preferences.getString(COMPUTERS, null);
        return RecentComputers.read(decrypt(records),
                records == null ? decrypt(preferences.getString(INVITE, null)) : null);
    }

    private boolean persist(RecentComputers recent) throws GeneralSecurityException, JSONException, IOException {
        Cipher cipher = Cipher.getInstance("AES/GCM/NoPadding");
        cipher.init(Cipher.ENCRYPT_MODE, key(true));
        byte[] iv = cipher.getIV();
        if (iv.length != IV_SIZE) return false;
        byte[] encrypted = cipher.doFinal(recent.write().getBytes(StandardCharsets.UTF_8));
        byte[] bytes = Arrays.copyOf(iv, IV_SIZE + encrypted.length);
        System.arraycopy(encrypted, 0, bytes, IV_SIZE, encrypted.length);
        return preferences.edit()
                .putString(COMPUTERS, Base64.encodeToString(bytes, Base64.NO_WRAP))
                .remove(INVITE)
                .commit();
    }

    List<RecentComputers.Computer> list() throws GeneralSecurityException, JSONException, IOException {
        synchronized (LOCK) {
            return read().list();
        }
    }

    String load(String id) {
        synchronized (LOCK) {
            try {
                RecentComputers.Computer device = read().find(id);
                return device == null ? null : device.invite;
            } catch (GeneralSecurityException | JSONException | IOException | IllegalArgumentException error) {
                return null;
            }
        }
    }

    boolean save(String invite) {
        return update(recent -> {
            recent.remember(invite);
            return true;
        });
    }

    boolean rename(String id, String name) {
        return update(recent -> recent.rename(id, name));
    }

    boolean forget(String id) {
        return update(recent -> recent.forget(id));
    }

    private interface Change {
        boolean apply(RecentComputers recent) throws JSONException;
    }

    private boolean update(Change change) {
        synchronized (LOCK) {
            try {
                RecentComputers recent = read();
                return change.apply(recent) && persist(recent);
            } catch (GeneralSecurityException | JSONException | IOException | IllegalArgumentException error) {
                return false;
            }
        }
    }
}
