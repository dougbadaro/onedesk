package com.dougbadaro.onedesk;

import android.content.Context;
import android.graphics.Bitmap;
import android.graphics.Canvas;
import android.graphics.Paint;
import android.graphics.Path;
import android.graphics.Rect;
import android.view.InputDevice;
import android.view.MotionEvent;
import android.view.SurfaceHolder;
import android.view.SurfaceView;
import android.view.View;
import android.view.ViewConfiguration;

final class ScreenView extends SurfaceView implements SurfaceHolder.Callback {
    interface Pointer {
        void send(int x, int y, int button, boolean down, int wheel);
    }
    private final Paint paint = new Paint(Paint.FILTER_BITMAP_FLAG);
    private final Rect destination = new Rect();
    private final Touchpad touchpad;
    private final CursorOverlay cursor;
    private Bitmap image;
    private boolean surfaceReady;
    private boolean useHardwareCanvas = true;
    private boolean hardwareCanvasStarted;
    private boolean actualSize;
    private float panX, panY, lastX, lastY;
    private float cursorX = .5f, cursorY = .5f;
    private int renderWidth, renderHeight;
    private boolean mouseDown;
    private int extraMouseButtons;
    private Pointer pointer;

    ScreenView(Context context) {
        super(context);
        cursor = new CursorOverlay(context);
        ViewConfiguration config = ViewConfiguration.get(context);
        touchpad = new Touchpad(new Touchpad.Output() {
            @Override public void move(float dx, float dy) { moveCursor(dx, dy); }
            @Override public void button(int button, boolean down) { sendCursor(button, down, 0); }
            @Override public void wheel(int ticks) { sendCursor(0, false, ticks * 120); }
        }, config.getScaledTouchSlop(), config.getScaledDoubleTapSlop(),
                22 * getResources().getDisplayMetrics().density,
                ViewConfiguration.getLongPressTimeout(), ViewConfiguration.getDoubleTapTimeout());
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
        cancelPointerGesture();
        if (image != null) {
            image.recycle();
            image = null;
        }
        destination.setEmpty();
        updateCursor();
        render();
    }

    synchronized boolean toggleActualSize() {
        actualSize = !actualSize;
        panX = panY = 0;
        render();
        return actualSize;
    }

    synchronized void setPointer(Pointer pointer) {
        cancelPointerGesture();
        this.pointer = pointer;
        updateCursor();
    }

    View cursorOverlay() {
        return cursor;
    }

    synchronized void cancelPointerGesture() {
        touchpad.cancel();
        if (mouseDown) sendCursor(1, false, 0);
        for (int button = 2; button <= 3; button++) {
            if ((extraMouseButtons & (1 << button)) != 0) sendCursor(button, false, 0);
        }
        mouseDown = false;
        extraMouseButtons = 0;
    }

    private void sendCursor(int button, boolean down, int wheel) {
        if (pointer != null && !destination.isEmpty()) {
            pointer.send(Math.round(cursorX * 65535), Math.round(cursorY * 65535), button, down, wheel);
        }
    }

    private void moveCursor(float dx, float dy) {
        if (destination.isEmpty() || (dx == 0 && dy == 0)) return;
        float x = clamp(cursorX + dx / destination.width(), 0, 1);
        float y = clamp(cursorY + dy / destination.height(), 0, 1);
        if (x == cursorX && y == cursorY) return;
        cursorX = x;
        cursorY = y;
        if (actualSize) {
            float oldPanX = panX, oldPanY = panY;
            panX += keepVisible(cursorPixelX(), renderWidth);
            panY += keepVisible(cursorPixelY(), renderHeight);
            if (panX != oldPanX || panY != oldPanY) render();
        }
        updateCursor();
        sendCursor(0, false, 0);
    }

    private void point(float x, float y, int button, boolean down, int wheel) {
        if (destination.isEmpty()) return;
        cursorX = clamp((x - destination.left) / Math.max(1, destination.width() - 1), 0, 1);
        cursorY = clamp((y - destination.top) / Math.max(1, destination.height() - 1), 0, 1);
        updateCursor();
        sendCursor(button, down, wheel);
    }

    private static float keepVisible(float position, int extent) {
        return clamp(position, 0, Math.max(0, extent - 1)) - position;
    }

    private static float clamp(float value, float low, float high) {
        return Math.max(low, Math.min(high, value));
    }

    private float cursorPixelX() { return destination.left + cursorX * (destination.width() - 1); }
    private float cursorPixelY() { return destination.top + cursorY * (destination.height() - 1); }

    private void updateCursor() {
        cursor.place(
                Math.round(cursorPixelX()), Math.round(cursorPixelY()),
                pointer != null && surfaceReady && !destination.isEmpty());
    }

    @Override
    public synchronized boolean onTouchEvent(MotionEvent event) {
        if (pointer != null && image != null && !destination.isEmpty()) {
            if (event.isFromSource(InputDevice.SOURCE_MOUSE)) return mouseTouch(event);
            return remoteTouch(event);
        }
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
                touchpad.down(x, y, event.getEventTime());
                break;
            case MotionEvent.ACTION_POINTER_DOWN:
                if (event.getPointerCount() == 2) touchpad.startScroll((y + event.getY(1)) / 2);
                break;
            case MotionEvent.ACTION_MOVE:
                if (event.getPointerCount() >= 2) touchpad.scroll((y + event.getY(1)) / 2);
                else touchpad.move(x, y);
                break;
            case MotionEvent.ACTION_UP:
                if (touchpad.up(x, y, event.getEventTime())) performClick();
                break;
            case MotionEvent.ACTION_CANCEL:
                touchpad.cancel();
                break;
            default: break;
        }
        return true;
    }

    private boolean mouseTouch(MotionEvent event) {
        float x = event.getX(), y = event.getY();
        switch (event.getActionMasked()) {
            case MotionEvent.ACTION_DOWN:
                mouseDown = destination.contains((int) x, (int) y)
                        && (event.getButtonState() & MotionEvent.BUTTON_PRIMARY) != 0;
                if (mouseDown) point(x, y, 1, true, 0);
                break;
            case MotionEvent.ACTION_MOVE:
                if (mouseDown) point(x, y, 0, false, 0);
                break;
            case MotionEvent.ACTION_UP:
                if (mouseDown) point(x, y, 1, false, 0);
                mouseDown = false;
                break;
            case MotionEvent.ACTION_CANCEL:
                cancelPointerGesture();
                break;
            default: break;
        }
        return true;
    }

    @Override public boolean performClick() {
        super.performClick();
        return true;
    }

    @Override public synchronized boolean onGenericMotionEvent(MotionEvent event) {
        if (pointer != null && (event.getActionMasked() == MotionEvent.ACTION_BUTTON_PRESS
                || event.getActionMasked() == MotionEvent.ACTION_BUTTON_RELEASE)) {
            int button = event.getActionButton() == MotionEvent.BUTTON_SECONDARY ? 2
                    : event.getActionButton() == MotionEvent.BUTTON_TERTIARY ? 3 : 0;
            boolean down = event.getActionMasked() == MotionEvent.ACTION_BUTTON_PRESS;
            if (button != 0 && (down ? destination.contains((int) event.getX(), (int) event.getY())
                    : (extraMouseButtons & (1 << button)) != 0)) {
                point(event.getX(), event.getY(), button, down, 0);
                if (down) extraMouseButtons |= 1 << button;
                else extraMouseButtons &= ~(1 << button);
                return true;
            }
        }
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
            renderWidth = canvas.getWidth();
            renderHeight = canvas.getHeight();
            if (image != null) {
                double scale = actualSize ? 1 : Math.min((double) canvas.getWidth() / image.getWidth(),
                        (double) canvas.getHeight() / image.getHeight());
                int width = (int) (image.getWidth() * scale);
                int height = (int) (image.getHeight() * scale);
                float maxX = Math.max(0, width - canvas.getWidth()) / 2f;
                float maxY = Math.max(0, height - canvas.getHeight()) / 2f;
                if (actualSize && pointer != null) {
                    panX += keepVisible((renderWidth - width) / 2f + panX
                            + cursorX * (width - 1), renderWidth);
                    panY += keepVisible((renderHeight - height) / 2f + panY
                            + cursorY * (height - 1), renderHeight);
                }
                panX = clamp(panX, -maxX, maxX);
                panY = clamp(panY, -maxY, maxY);
                int left = (canvas.getWidth() - width) / 2 + Math.round(panX);
                int top = (canvas.getHeight() - height) / 2 + Math.round(panY);
                destination.set(left, top, left + width, top + height);
                canvas.drawBitmap(image, null, destination, paint);
            }
            updateCursor();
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
        cancelPointerGesture();
        surfaceReady = false;
        updateCursor();
    }

    private static final class CursorOverlay extends View {
        private static final long HIDDEN = Long.MIN_VALUE;
        private final Paint ink = new Paint(Paint.ANTI_ALIAS_FLAG);
        private final Path arrow = new Path();
        private volatile long position = HIDDEN;

        CursorOverlay(Context context) {
            super(context);
            setImportantForAccessibility(IMPORTANT_FOR_ACCESSIBILITY_NO);
            float scale = getResources().getDisplayMetrics().density;
            arrow.moveTo(0, 0);
            arrow.lineTo(0, 20 * scale);
            arrow.lineTo(5 * scale, 15 * scale);
            arrow.lineTo(9 * scale, 22 * scale);
            arrow.lineTo(12 * scale, 20 * scale);
            arrow.lineTo(8 * scale, 13 * scale);
            arrow.lineTo(16 * scale, 13 * scale);
            arrow.close();
            ink.setStrokeWidth(1.5f * scale);
            ink.setStrokeJoin(Paint.Join.ROUND);
        }

        void place(int x, int y, boolean visible) {
            long next = visible ? ((long) x << 32) | (y & 0xffffffffL) : HIDDEN;
            if (next != position) {
                position = next;
                postInvalidateOnAnimation();
            }
        }

        @Override protected void onDraw(Canvas canvas) {
            long current = position;
            if (current == HIDDEN) return;
            int saved = canvas.save();
            canvas.translate((int) (current >> 32), (int) current);
            ink.setStyle(Paint.Style.FILL);
            ink.setColor(0xfffafafa);
            canvas.drawPath(arrow, ink);
            ink.setStyle(Paint.Style.STROKE);
            ink.setColor(0xff161616);
            canvas.drawPath(arrow, ink);
            canvas.restoreToCount(saved);
        }
    }
}
