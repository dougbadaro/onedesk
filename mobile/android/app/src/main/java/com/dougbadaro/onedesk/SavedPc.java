package com.dougbadaro.onedesk;

import android.content.Context;
import android.content.SharedPreferences;
import android.security.keystore.KeyGenParameterSpec;
import android.security.keystore.KeyProperties;
import android.util.Base64;

import java.io.IOException;
import java.nio.charset.StandardCharsets;
import java.security.GeneralSecurityException;
import java.security.KeyStore;
import java.util.Arrays;

import javax.crypto.Cipher;
import javax.crypto.KeyGenerator;
import javax.crypto.SecretKey;
import javax.crypto.spec.GCMParameterSpec;

final class SavedPc {
    private static final String ALIAS = "onedesk.saved-pc";
    private static final String STORE = "AndroidKeyStore";
    private static final String INVITE = "invite";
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

    String load() {
        String value = preferences.getString(INVITE, null);
        if (value == null) return null;
        try {
            byte[] bytes = Base64.decode(value, Base64.NO_WRAP);
            SecretKey key = key(false);
            if (key == null || bytes.length <= IV_SIZE) return null;
            Cipher cipher = Cipher.getInstance("AES/GCM/NoPadding");
            cipher.init(Cipher.DECRYPT_MODE, key, new GCMParameterSpec(128, bytes, 0, IV_SIZE));
            return new String(cipher.doFinal(bytes, IV_SIZE, bytes.length - IV_SIZE), StandardCharsets.UTF_8);
        } catch (GeneralSecurityException | IOException | IllegalArgumentException error) {
            return null;
        }
    }

    boolean save(String invite) {
        try {
            Cipher cipher = Cipher.getInstance("AES/GCM/NoPadding");
            cipher.init(Cipher.ENCRYPT_MODE, key(true));
            byte[] iv = cipher.getIV();
            if (iv.length != IV_SIZE) return false;
            byte[] encrypted = cipher.doFinal(invite.getBytes(StandardCharsets.UTF_8));
            byte[] bytes = Arrays.copyOf(iv, IV_SIZE + encrypted.length);
            System.arraycopy(encrypted, 0, bytes, IV_SIZE, encrypted.length);
            preferences.edit().putString(INVITE, Base64.encodeToString(bytes, Base64.NO_WRAP)).apply();
            return true;
        } catch (GeneralSecurityException | IOException error) {
            return false;
        }
    }

    void forget() {
        preferences.edit().remove(INVITE).apply();
    }
}
