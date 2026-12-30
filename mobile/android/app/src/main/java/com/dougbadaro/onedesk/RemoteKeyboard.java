package com.dougbadaro.onedesk;

import android.content.Context;
import android.text.InputType;
import android.view.KeyEvent;
import android.view.inputmethod.BaseInputConnection;
import android.view.inputmethod.EditorInfo;
import android.view.inputmethod.InputConnection;
import android.view.inputmethod.InputMethodManager;
import android.widget.EditText;

final class RemoteKeyboard extends EditText {
    interface Input {
        void text(String value);
        void key(int scan, boolean extended, boolean down);
    }

    private final Input input;

    RemoteKeyboard(Context context, Input input) {
        super(context);
        this.input = input;
        setSingleLine(true);
        setInputType(InputType.TYPE_CLASS_TEXT | InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS);
        setAlpha(0);
        setImportantForAccessibility(IMPORTANT_FOR_ACCESSIBILITY_NO);
    }

    void open() {
        requestFocus();
        post(() -> {
            if (hasFocus()) getContext().getSystemService(InputMethodManager.class)
                    .showSoftInput(this, InputMethodManager.SHOW_IMPLICIT);
        });
    }

    void close() {
        getContext().getSystemService(InputMethodManager.class)
                .hideSoftInputFromWindow(getWindowToken(), 0);
        clearFocus();
    }

    @Override public InputConnection onCreateInputConnection(EditorInfo info) {
        info.inputType = getInputType();
        info.imeOptions = EditorInfo.IME_ACTION_NONE | EditorInfo.IME_FLAG_NO_EXTRACT_UI;
        return new BaseInputConnection(this, true) {
            @Override public boolean commitText(CharSequence text, int position) {
                if (text != null) input.text(text.toString());
                super.finishComposingText();
                return true;
            }

            @Override public boolean deleteSurroundingText(int before, int after) {
                for (int count = 0; count < Math.min(before, 32); count++) tap(14, false);
                for (int count = 0; count < Math.min(after, 32); count++) tap(83, true);
                return true;
            }

            @Override public boolean deleteSurroundingTextInCodePoints(int before, int after) {
                return deleteSurroundingText(before, after);
            }

            @Override public boolean sendKeyEvent(KeyEvent event) {
                return forward(event) || super.sendKeyEvent(event);
            }
        };
    }

    boolean forward(KeyEvent event) {
        int code = event.getKeyCode();
        if (event.getAction() != KeyEvent.ACTION_DOWN && event.getAction() != KeyEvent.ACTION_UP)
            return false;
        boolean down = event.getAction() == KeyEvent.ACTION_DOWN;
        int scan = 0;
        boolean extended = false;
        switch (code) {
            case KeyEvent.KEYCODE_DEL: scan = 14; break;
            case KeyEvent.KEYCODE_FORWARD_DEL: scan = 83; extended = true; break;
            case KeyEvent.KEYCODE_ENTER: scan = 28; break;
            case KeyEvent.KEYCODE_TAB: scan = 15; break;
            case KeyEvent.KEYCODE_ESCAPE: scan = 1; break;
            case KeyEvent.KEYCODE_DPAD_UP: scan = 72; extended = true; break;
            case KeyEvent.KEYCODE_DPAD_DOWN: scan = 80; extended = true; break;
            case KeyEvent.KEYCODE_DPAD_LEFT: scan = 75; extended = true; break;
            case KeyEvent.KEYCODE_DPAD_RIGHT: scan = 77; extended = true; break;
            case KeyEvent.KEYCODE_CTRL_LEFT: scan = 29; break;
            case KeyEvent.KEYCODE_CTRL_RIGHT: scan = 29; extended = true; break;
            default: break;
        }
        if (scan != 0) {
            input.key(scan, extended, down);
            return true;
        }
        if (event.isCtrlPressed() && code >= KeyEvent.KEYCODE_A && code <= KeyEvent.KEYCODE_Z) {
            int[] letters = {30,48,46,32,18,33,34,35,23,36,37,38,50,49,24,25,16,19,31,20,22,47,17,45,21,44};
            input.key(letters[code - KeyEvent.KEYCODE_A], false, down);
            return true;
        }
        int character = event.getUnicodeChar();
        if (character >= 32 && Character.isValidCodePoint(character)) {
            if (down) input.text(new String(Character.toChars(character)));
            return true;
        }
        return false;
    }

    private void tap(int scan, boolean extended) {
        input.key(scan, extended, true);
        input.key(scan, extended, false);
    }
}
