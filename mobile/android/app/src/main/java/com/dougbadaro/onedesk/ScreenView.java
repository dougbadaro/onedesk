package com.dougbadaro.onedesk;

import android.content.Context;
import android.graphics.Bitmap;
import android.graphics.Canvas;
import android.graphics.Paint;
import android.graphics.Rect;
import android.view.MotionEvent;
import android.view.SurfaceHolder;
import android.view.SurfaceView;
import android.view.ViewConfiguration;

final class ScreenView extends SurfaceView implements SurfaceHolder.Callback {
    interface Pointer {
        void send(int x, int y, int button, boolean down, int wheel);
    }
    private final Paint paint = new Paint(Paint.FILTER_BITMAP_FLAG);
    private final Rect destination = new Rect();
    private Bitmap image;
    private boolean surfaceReady;
    private boolean useHardwareCanvas = true;
    private boolean hardwareCanvasStarted;
    private boolean actualSize;
    private float panX, panY, lastX, lastY;
    private float startX, startY, scroll;
    private boolean dragging, scrolling, activeTouch;
    private Pointer pointer;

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

    synchronized void setPointer(Pointer pointer) {
        this.pointer = pointer;
        activeTouch = dragging = scrolling = false;
    }

    private void point(float x, float y, int button, boolean down, int wheel) {
        int width = destination.width(), height = destination.height();
        if (pointer == null || width <= 0 || height <= 0) return;
        int nx = Math.max(0, Math.min(65535, (int) ((x - destination.left + .5f) * 65536 / width)));
        int ny = Math.max(0, Math.min(65535, (int) ((y - destination.top + .5f) * 65536 / height)));
        pointer.send(nx, ny, button, down, wheel);
    }

    @Override
    public synchronized boolean onTouchEvent(MotionEvent event) {
        if (pointer != null && image != null) return remoteTouch(event);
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

    private boolean remoteTouch(MotionEvent event) {
        float x = event.getX(), y = event.getY();
        switch (event.getActionMasked()) {
            case MotionEvent.ACTION_DOWN:
                activeTouch = destination.contains((int) x, (int) y);
                dragging = scrolling = false;
                startX = lastX = x;
                startY = lastY = y;
                return true;
            case MotionEvent.ACTION_POINTER_DOWN:
                if (!activeTouch || event.getPointerCount() != 2) return true;
                if (dragging) point(lastX, lastY, 1, false, 0);
                dragging = false;
                scrolling = true;
                scroll = 0;
                lastY = (y + event.getY(1)) / 2;
                return true;
            case MotionEvent.ACTION_MOVE:
                if (!activeTouch) return true;
                if (scrolling) {
                    if (event.getPointerCount() < 2) return true;
                    float average = (y + event.getY(1)) / 2;
                    scroll += average - lastY;
                    lastY = average;
                    int steps = (int) (scroll / (22 * getResources().getDisplayMetrics().density));
                    if (steps != 0) {
                        point(startX, startY, 0, false, Math.max(-960, Math.min(960, steps * 120)));
                        scroll = 0;
                    }
                    return true;
                }
                if (!dragging && Math.hypot(x - startX, y - startY)
                        >= ViewConfiguration.get(getContext()).getScaledTouchSlop()) {
                    dragging = true;
                    point(startX, startY, 1, true, 0);
                }
                lastX = x;
                lastY = y;
                if (dragging) point(x, y, 0, false, 0);
                return true;
            case MotionEvent.ACTION_UP:
                if (activeTouch && !scrolling) {
                    if (dragging) {
                        point(x, y, 1, false, 0);
                    } else {
                        int button = event.getEventTime() - event.getDownTime()
                                >= ViewConfiguration.getLongPressTimeout() ? 2 : 1;
                        point(x, y, button, true, 0);
                        point(x, y, button, false, 0);
                        performClick();
                    }
                }
                activeTouch = dragging = scrolling = false;
                return true;
            case MotionEvent.ACTION_CANCEL:
                if (dragging) point(lastX, lastY, 1, false, 0);
                activeTouch = dragging = scrolling = false;
                return true;
            default:
                return true;
        }
    }

    @Override public boolean performClick() {
        super.performClick();
        return true;
    }

    @Override public synchronized boolean onGenericMotionEvent(MotionEvent event) {
        if (pointer != null && destination.contains((int) event.getX(), (int) event.getY())) {
            if (event.getActionMasked() == MotionEvent.ACTION_SCROLL) {
                int wheel = Math.round(event.getAxisValue(MotionEvent.AXIS_VSCROLL) * 120);
                point(event.getX(), event.getY(), 0, false, Math.max(-960, Math.min(960, wheel)));
                return true;
            }
            if (event.getActionMasked() == MotionEvent.ACTION_HOVER_MOVE) {
                point(event.getX(), event.getY(), 0, false, 0);
                return true;
            }
        }
        return super.onGenericMotionEvent(event);
    }

    private void render() {
        if (!surfaceReady) return;
        SurfaceHolder holder = getHolder();
        Canvas canvas = lockCanvas(holder);
        if (canvas == null) return;
        try {
            canvas.drawColor(0xff1b1b1b);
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
