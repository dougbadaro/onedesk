package com.dougbadaro.onedesk;

import android.content.Context;
import android.graphics.Matrix;
import android.graphics.SurfaceTexture;
import android.media.MediaCodec;
import android.media.MediaFormat;
import android.os.Build;
import android.view.Surface;
import android.view.TextureView;
import java.io.IOException;
import java.nio.ByteBuffer;

// Decode on the viewer thread. Only the transform and visibility run on the UI thread.
final class MotionVideo extends TextureView implements TextureView.SurfaceTextureListener {
    private volatile SurfaceTexture texture;
    private SurfaceTexture bound;
    private Surface surface;
    private MediaCodec decoder;
    private final MediaCodec.BufferInfo info = new MediaCodec.BufferInfo();
    private volatile int width, height;
    private volatile boolean showing;
    private boolean failed;
    private long timestamp;

    MotionVideo(Context context) {
        super(context);
        setOpaque(false);
        setAlpha(0);
        setSurfaceTextureListener(this);
    }

    private void fit() {
        if (width == 0 || height == 0 || getWidth() == 0 || getHeight() == 0) return;
        float ratio = (float) width / height * getHeight() / getWidth();
        Matrix matrix = new Matrix();
        matrix.setScale(Math.min(1f, ratio), Math.min(1f, 1f / ratio),
                getWidth() / 2f, getHeight() / 2f);
        setTransform(matrix);
    }

    void hideFrame() {
        if (showing) {
            showing = false;
            post(() -> { if (!showing) setAlpha(0); });
        }
    }

    boolean decode(ByteBuffer packet, int w, int h) {
        SurfaceTexture target = texture;
        if (failed || target == null || packet.remaining() < 2) return false;
        boolean key = packet.get() != 0;
        try {
            if (bound != target || width != w || height != h) {
                closeDecoder();
                if (!key) return false;
                MediaFormat format = MediaFormat.createVideoFormat("video/avc", w, h);
                if (Build.VERSION.SDK_INT >= 30) format.setInteger(MediaFormat.KEY_LOW_LATENCY, 1);
                format.setInteger(MediaFormat.KEY_MAX_INPUT_SIZE, 1024 * 1024);
                decoder = MediaCodec.createDecoderByType("video/avc");
                surface = new Surface(target);
                decoder.configure(format, surface, null, 0);
                decoder.start();
                bound = target;
                width = w;
                height = h;
                post(this::fit);
            }
            int index = decoder.dequeueInputBuffer(8000);
            if (index < 0) throw new IllegalStateException();
            ByteBuffer input = decoder.getInputBuffer(index);
            int length = packet.remaining();
            if (input == null || input.capacity() < length) throw new IllegalStateException();
            input.clear();
            input.put(packet);
            decoder.queueInputBuffer(index, 0, length, timestamp,
                    key ? MediaCodec.BUFFER_FLAG_KEY_FRAME : 0);
            timestamp += 16667;
            int out;
            do {
                out = decoder.dequeueOutputBuffer(info, key ? 80000 : 24000);
            } while (out == MediaCodec.INFO_OUTPUT_FORMAT_CHANGED ||
                     out == MediaCodec.INFO_OUTPUT_BUFFERS_CHANGED);
            if (out < 0) throw new IllegalStateException();
            showing = true;
            decoder.releaseOutputBuffer(out, true);
            return true;
        } catch (IOException | RuntimeException error) {
            failed = true;
            closeDecoder();
            return false;
        }
    }

    void closeDecoder() {
        hideFrame();
        if (decoder != null) {
            try { decoder.release(); } catch (RuntimeException ignored) {}
            decoder = null;
        }
        if (surface != null) surface.release();
        surface = null;
        bound = null;
    }

    @Override public void onSurfaceTextureAvailable(SurfaceTexture t, int w, int h) {
        texture = t;
        fit();
    }
    @Override public void onSurfaceTextureSizeChanged(SurfaceTexture t, int w, int h) { fit(); }
    @Override public boolean onSurfaceTextureDestroyed(SurfaceTexture t) {
        texture = null;
        setAlpha(0);
        return true;
    }
    @Override public void onSurfaceTextureUpdated(SurfaceTexture t) {
        if (showing && getAlpha() == 0) setAlpha(1);
    }
}
