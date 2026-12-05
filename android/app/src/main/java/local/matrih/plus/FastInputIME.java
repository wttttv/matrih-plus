package local.matrih.plus;

import android.Manifest;
import android.content.BroadcastReceiver;
import android.content.Context;
import android.content.Intent;
import android.content.IntentFilter;
import android.inputmethodservice.InputMethodService;
import android.os.Build;
import android.util.Base64;
import android.view.inputmethod.InputConnection;
import java.nio.charset.StandardCharsets;

public final class FastInputIME extends InputMethodService {
    static final String SET_TEXT = "ADB_SET_TEXT";
    private final java.util.concurrent.ExecutorService typing = java.util.concurrent.Executors.newSingleThreadExecutor();
    private final android.os.Handler inputHandler = new android.os.Handler(android.os.Looper.getMainLooper());
    private void queueText(String value) {
        typing.execute(() -> {
            inputHandler.post(() -> {
                InputConnection current=getCurrentInputConnection();
                if(current==null)return;
                android.view.inputmethod.ExtractedText extracted=current.getExtractedText(new android.view.inputmethod.ExtractedTextRequest(),0);
                if(extracted==null || extracted.text==null)return;
                int length=extracted.text.length();
                CharSequence before=current.getTextBeforeCursor(length,0);
                CharSequence after=current.getTextAfterCursor(length,0);
                current.deleteSurroundingText(before==null?0:before.length(),after==null?0:after.length());
            });
            android.os.SystemClock.sleep(100);
            java.util.regex.Matcher tokens=java.util.regex.Pattern.compile("[^ \n\r\t]+|[ \n\r\t]").matcher(value);
            while(tokens.find() && !Thread.currentThread().isInterrupted()) {
                String part=tokens.group();
                inputHandler.post(() -> {
                    InputConnection current=getCurrentInputConnection();
                    if(current!=null)current.commitText(part,1);
                });
                if(" ".equals(part))android.os.SystemClock.sleep(java.util.concurrent.ThreadLocalRandom.current().nextInt(200,500));
                else if("\n".equals(part) || "\r".equals(part) || "\t".equals(part))android.os.SystemClock.sleep(java.util.concurrent.ThreadLocalRandom.current().nextInt(50,100));
                else if(tokens.end()<value.length())android.os.SystemClock.sleep(150);
            }
        });
    }
    private final BroadcastReceiver receiver = new BroadcastReceiver() {
        @Override public void onReceive(Context context, Intent intent) {
            String action = intent.getAction();
            if (action == null) return;
            if ("MATRIH_TYPING_VERSION".equals(action)) {setResultData("fast_input_v2");setResultCode(-1);return;}
            InputConnection connection = getCurrentInputConnection();
            if ("ADB_HIDE_KEYBOARD".equals(action)) { requestHideSelf(0); return; }
            if ("ADB_GET_CLIPBOARD".equals(action)) {
                android.content.ClipboardManager cm = (android.content.ClipboardManager)getSystemService(CLIPBOARD_SERVICE);
                android.content.ClipData data = cm.getPrimaryClip();
                CharSequence clip = data != null && data.getItemCount() > 0 ? data.getItemAt(0).coerceToText(context) : "";
                setResultData(Base64.encodeToString(clip.toString().getBytes(StandardCharsets.UTF_8),Base64.NO_WRAP));
                setResultCode(-1); return;
            }
            if (connection == null) return;
            if ("ADB_EDITOR_CODE".equals(action)) {
                if (connection.performEditorAction(intent.getIntExtra("code",0))) setResultCode(-1);
                return;
            }
            if ("ADB_INPUT_KEYCODE".equals(action)) {
                sendDownUpKeyEvents(intent.getIntExtra("code",0)); setResultCode(-1); return;
            }
            String encoded = intent.getStringExtra("text");
            String value;
            try {
                value = "ADB_CLEAR_TEXT".equals(action) ? "" : new String(Base64.decode(encoded, Base64.DEFAULT), StandardCharsets.UTF_8);
            } catch (IllegalArgumentException | NullPointerException invalid) { return; }
            if ("MATRIH_SIMULATE_TYPING".equals(action)) { queueText(value); return; }
            connection.beginBatchEdit();
            try {
                connection.finishComposingText();
                if (SET_TEXT.equals(action) || "ADB_CLEAR_TEXT".equals(action))
                    connection.performContextMenuAction(android.R.id.selectAll);
                if (connection.commitText(value, 1)) setResultCode(-1);
            } finally { connection.endBatchEdit(); }
        }
    };

    @Override public void onCreate() {
        super.onCreate();
        IntentFilter filter = new IntentFilter(SET_TEXT);
        for (String action : new String[]{"MATRIH_TYPING_VERSION","MATRIH_SIMULATE_TYPING","ADB_CLEAR_TEXT","ADB_INPUT_TEXT","ADB_HIDE_KEYBOARD","ADB_GET_CLIPBOARD","ADB_EDITOR_CODE","ADB_INPUT_KEYCODE"}) filter.addAction(action);
        if (Build.VERSION.SDK_INT >= 33)
            registerReceiver(receiver, filter, Manifest.permission.DUMP, null, Context.RECEIVER_EXPORTED);
        else registerReceiver(receiver, filter, Manifest.permission.DUMP, null);
    }

    @Override public android.view.View onCreateInputView() {
        android.inputmethodservice.KeyboardView view = (android.inputmethodservice.KeyboardView)
                getLayoutInflater().inflate(R.layout.keyboard, null);
        view.setKeyboard(new android.inputmethodservice.Keyboard(this, R.xml.keyboard));
        view.setPreviewEnabled(false);
        view.setOnKeyboardActionListener(new android.inputmethodservice.KeyboardView.OnKeyboardActionListener() {
            @Override public void onKey(int code, int[] ignored) {
                InputConnection input = getCurrentInputConnection();
                if (code == -5) {
                    ((android.view.inputmethod.InputMethodManager)getSystemService(INPUT_METHOD_SERVICE)).showInputMethodPicker();
                } else if (input != null && code == -7) {
                    String alphabet = "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789";
                    int index = java.util.concurrent.ThreadLocalRandom.current().nextInt(alphabet.length());
                    input.commitText(alphabet.substring(index,index + 1),1);
                } else if (input != null && code == -10) {
                    input.beginBatchEdit();
                    try {
                        input.finishComposingText();
                        input.performContextMenuAction(android.R.id.selectAll);
                        input.commitText("",1);
                    } finally { input.endBatchEdit(); }
                }
            }
            public void onPress(int code) {}
            public void onRelease(int code) {}
            public void onText(CharSequence value) {}
            public void swipeLeft() {}
            public void swipeRight() {}
            public void swipeUp() {}
            public void swipeDown() {}
        });
        return view;
    }

    @Override public boolean onEvaluateFullscreenMode() { return false; }

    @Override public void onDestroy() {
        unregisterReceiver(receiver);
        typing.shutdownNow();
        inputHandler.removeCallbacksAndMessages(null);
        super.onDestroy();
    }
}
