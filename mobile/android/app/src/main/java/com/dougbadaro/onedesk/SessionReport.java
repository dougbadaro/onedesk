package com.dougbadaro.onedesk;

import android.os.Build;
import android.os.SystemClock;

final class SessionReport {
    private static final long DURATION_MS = 60_000;
    private static final int MAX_ROWS = 9000;
    private final long started = SystemClock.elapsedRealtime();
    private final StringBuilder rows = new StringBuilder(
            "type,elapsed_ms,sequence,requested_profile,codec,route,width,height,bytes,tiles,"
            + "read_decode_us,decode_us,submit_us,ack_mean_ms,ack_p50_ms,ack_p95_ms,prepare_ms,"
            + "rtt_ms,window_frames,zoom_1to1,integrity,android_sdk\n");
    private int count;
    private long lastWindow = -1;
    private boolean stopped;

    synchronized boolean active() {
        return !stopped && count < MAX_ROWS && elapsed() < DURATION_MS;
    }

    synchronized void frame(int sequence, int profile, int kind, int route,
                            int width, int height, int bytes, int tiles, int read, int decode,
                            long submit, boolean actualSize) {
        if (!active()) return;
        String codec = kind == 1 ? "native_full" : kind == 2 ? "native_delta" : "legacy";
        rows.append("frame,").append(elapsed()).append(',').append(Integer.toUnsignedLong(sequence))
                .append(',').append(profile).append(',').append(codec).append(',').append(route)
                .append(',').append(width).append(',').append(height).append(',').append(bytes)
                .append(',').append(tiles).append(',').append(read).append(',').append(decode)
                .append(',').append(submit).append(",,,,,,,").append(actualSize ? 1 : 0)
                .append(',').append(kind == 0 ? "n/a" : "crc32_ok").append(',').append(Build.VERSION.SDK_INT).append('\n');
        count++;
    }

    synchronized void window(int[] reading, int profile, int route) {
        if (!active() || reading[6] == 0) return;
        long sequence = Integer.toUnsignedLong(reading[3]);
        if (sequence == lastWindow || (sequence == 1 && reading[6] == 1)) return;
        lastWindow = sequence;
        rows.append("window,").append(elapsed()).append(',').append(sequence).append(',').append(profile)
                .append(",,").append(route).append(",,,,,,,,").append(reading[0])
                .append(',').append(reading[4]).append(',').append(reading[5]).append(',').append(reading[1])
                .append(',').append(reading[2]).append(',').append(reading[6]).append(",,,").append(Build.VERSION.SDK_INT).append('\n');
        count++;
    }

    synchronized String snapshot() {
        stop();
        return rows.toString();
    }

    synchronized void stop() {
        stopped = true;
    }

    private long elapsed() {
        return SystemClock.elapsedRealtime() - started;
    }
}
