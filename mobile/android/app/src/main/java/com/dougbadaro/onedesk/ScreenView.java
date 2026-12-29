package com.dougbadaro.onedesk;

import android.content.Context;
import android.graphics.Bitmap;
import android.graphics.Canvas;
import android.graphics.Color;
import android.graphics.Paint;
import android.graphics.Rect;
import android.view.MotionEvent;
import android.view.SurfaceHolder;
import android.view.SurfaceView;

final class ScreenView extends SurfaceView implements SurfaceHolder.Callback {
    private final Paint paint = new Paint(Paint.FILTER_BITMAP_FLAG);
    private final Rect destination = new Rect();
    private Bitmap image;
    private boolean surfaceReady;
    private boolean useHardwareCanvas = true;
    private boolean hardwareCanvasStarted;
    private boolean actualSize;
    private float panX, panY, lastX, lastY;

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

    synchronized boolean toggleActualSize() {
        actualSize = !actualSize;
        panX = panY = 0;
        render();
        return actualSize;
    }

    @Override
    public synchronized boolean onTouchEvent(MotionEvent event) {
        if (!actualSize || image == null) return super.onTouchEvent(event);
        if (event.getActionMasked() == MotionEvent.ACTION_DOWN) {
            lastX = event.getX();
            lastY = event.getY();
        } else if (event.getActionMasked() == MotionEvent.ACTION_MOVE) {
            panX += event.getX() - lastX;
            panY += event.getY() - lastY;
            lastX = event.getX();
            lastY = event.getY();
            render();
        }
        return true;
    }

    private void render() {
        if (!surfaceReady) return;
        SurfaceHolder holder = getHolder();
        Canvas canvas = lockCanvas(holder);
        if (canvas == null) return;
        try {
            canvas.drawColor(Color.BLACK);
            if (image != null) {
                double scale = actualSize ? 1 : Math.min((double) canvas.getWidth() / image.getWidth(),
                        (double) canvas.getHeight() / image.getHeight());
                int width = (int) (image.getWidth() * scale);
                int height = (int) (image.getHeight() * scale);
                float maxX = Math.max(0, width - canvas.getWidth()) / 2f;
                float maxY = Math.max(0, height - canvas.getHeight()) / 2f;
                panX = Math.max(-maxX, Math.min(maxX, panX));
                panY = Math.max(-maxY, Math.min(maxY, panY));
                int left = (canvas.getWidth() - width) / 2 + Math.round(panX);
                int top = (canvas.getHeight() - height) / 2 + Math.round(panY);
                destination.set(left, top, left + width, top + height);
                canvas.drawBitmap(image, null, destination, paint);
            }
        } finally {
            holder.unlockCanvasAndPost(canvas);
        }
    }

    private Canvas lockCanvas(SurfaceHolder holder) {
        if (useHardwareCanvas) {
            try {
                Canvas canvas = holder.lockHardwareCanvas();
                if (canvas != null) {
                    hardwareCanvasStarted = true;
                    return canvas;
                }
            } catch (IllegalStateException unavailable) {
                // Some devices throw instead of returning null.
            }
            // Once a producer is attached, use it until the surface is recreated.
            if (hardwareCanvasStarted || !holder.getSurface().isValid()) return null;
            useHardwareCanvas = false;
        }
        return holder.lockCanvas();
    }

    @Override
    public synchronized void surfaceCreated(SurfaceHolder holder) {
        surfaceReady = true;
        useHardwareCanvas = true;
        hardwareCanvasStarted = false;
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
