package com.dougbadaro.onedesk;

import android.content.Context;
import android.graphics.Bitmap;
import android.graphics.Canvas;
import android.graphics.Color;
import android.graphics.Paint;
import android.graphics.Rect;
import android.view.SurfaceHolder;
import android.view.SurfaceView;

final class ScreenView extends SurfaceView implements SurfaceHolder.Callback {
    private final Paint paint = new Paint(Paint.FILTER_BITMAP_FLAG);
    private Bitmap image;
    private boolean surfaceReady;

    ScreenView(Context context) {
        super(context);
        setContentDescription("Tela do computador");
        getHolder().addCallback(this);
    }

    synchronized void drawFrame(int[] pixels, int width, int height) {
        if (image == null || image.getWidth() != width || image.getHeight() != height) {
            if (image != null) image.recycle();
            image = Bitmap.createBitmap(width, height, Bitmap.Config.ARGB_8888);
        }
        image.setPixels(pixels, 0, width, 0, 0, width, height);
        render();
    }

    synchronized void clear() {
        if (image != null) {
            image.recycle();
            image = null;
        }
        render();
    }

    private void render() {
        if (!surfaceReady) return;
        Canvas canvas = getHolder().lockCanvas();
        if (canvas == null) return;
        try {
            canvas.drawColor(Color.BLACK);
            if (image != null) {
                double scale = Math.min((double) canvas.getWidth() / image.getWidth(),
                        (double) canvas.getHeight() / image.getHeight());
                int width = (int) (image.getWidth() * scale);
                int height = (int) (image.getHeight() * scale);
                int left = (canvas.getWidth() - width) / 2;
                int top = (canvas.getHeight() - height) / 2;
                canvas.drawBitmap(image, null, new Rect(left, top, left + width, top + height), paint);
            }
        } finally {
            getHolder().unlockCanvasAndPost(canvas);
        }
    }

    @Override
    public synchronized void surfaceCreated(SurfaceHolder holder) {
        surfaceReady = true;
        render();
    }

    @Override
    public synchronized void surfaceChanged(SurfaceHolder holder, int format, int width, int height) {
        render();
    }

    @Override
    public synchronized void surfaceDestroyed(SurfaceHolder holder) {
        surfaceReady = false;
    }
}
