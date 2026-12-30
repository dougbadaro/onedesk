package com.dougbadaro.onedesk;

/** Interprets finger gestures independently of where the remote image is placed. */
final class Touchpad {
    interface Output {
        void move(float dx, float dy);
        void button(int button, boolean down);
        void wheel(int ticks);
    }

    private final Output output;
    private final float slop, doubleTapSlop, scrollStep;
    private final long longPress, doubleTap;
    private float firstX, firstY, lastX, lastY, scroll;
    private float tapX, tapY;
    private long downAt, lastTapAt = -1;
    private boolean tracking, moved, secondTap, dragging, scrolling;

    Touchpad(Output output, float slop, float doubleTapSlop, float scrollStep,
             long longPress, long doubleTap) {
        this.output = output;
        this.slop = slop;
        this.doubleTapSlop = doubleTapSlop;
        this.scrollStep = scrollStep;
        this.longPress = longPress;
        this.doubleTap = doubleTap;
    }

    void down(float x, float y, long at) {
        if (tracking) cancel();
        secondTap = lastTapAt >= 0 && at - lastTapAt <= doubleTap
                && distance(x - tapX, y - tapY) <= doubleTapSlop;
        lastTapAt = -1;
        firstX = lastX = x;
        firstY = lastY = y;
        downAt = at;
        tracking = true;
    }

    void move(float x, float y) {
        if (!tracking || scrolling) return;
        if (!moved) {
            if (distance(x - firstX, y - firstY) < slop) return;
            moved = true;
            if (secondTap) {
                dragging = true;
                output.button(1, true);
            }
        }
        output.move(x - lastX, y - lastY);
        lastX = x;
        lastY = y;
    }

    void startScroll(float averageY) {
        if (!tracking || scrolling) return;
        releaseDrag();
        scrolling = true;
        scroll = 0;
        lastY = averageY;
    }

    void scroll(float averageY) {
        if (!scrolling) return;
        scroll += averageY - lastY;
        lastY = averageY;
        int ticks = Math.max(-8, Math.min(8, (int) (scroll / scrollStep)));
        if (ticks != 0) {
            output.wheel(ticks);
            scroll -= ticks * scrollStep;
        }
    }

    boolean up(float x, float y, long at) {
        if (!tracking) return false;
        boolean clicked = !scrolling && !moved && distance(x - firstX, y - firstY) < slop;
        if (clicked) {
            int button = at - downAt >= longPress ? 2 : 1;
            output.button(button, true);
            output.button(button, false);
            if (button == 1 && !secondTap) {
                lastTapAt = at;
                tapX = x;
                tapY = y;
            }
        } else if (!scrolling) {
            move(x, y);
        }
        resetGesture();
        return clicked;
    }

    void cancel() {
        lastTapAt = -1;
        resetGesture();
    }

    private void resetGesture() {
        releaseDrag();
        tracking = moved = secondTap = scrolling = false;
    }

    private void releaseDrag() {
        if (dragging) {
            output.button(1, false);
            dragging = false;
        }
    }

    private static double distance(float x, float y) {
        return Math.hypot(x, y);
    }
}
