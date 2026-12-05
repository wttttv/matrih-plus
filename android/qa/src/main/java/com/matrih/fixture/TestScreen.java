package com.matrih.fixture;

import android.app.Activity;
import android.content.Intent;
import android.os.Bundle;
import android.widget.*;
import android.net.Uri;
import java.io.*;
import java.security.MessageDigest;
import java.util.*;

public final class TestScreen extends Activity {
    TextView status;
    EditText field;
    @Override public void onCreate(Bundle state) {
        super.onCreate(state);
        LinearLayout layout = new LinearLayout(this); layout.setOrientation(LinearLayout.VERTICAL);
        field = new EditText(this); field.setSingleLine(true); field.setText("Initial"); layout.addView(field);
        Button button = new Button(this); button.setText("Change state"); layout.addView(button);
        status = new TextView(this); status.setText("Before"); layout.addView(status);
        button.setOnClickListener(v -> status.setText("After"));
        setContentView(layout); accept(getIntent());
    }
    @Override protected void onNewIntent(Intent intent) { super.onNewIntent(intent); accept(intent); }
    private void accept(Intent intent) {
        if (!Intent.ACTION_SEND_MULTIPLE.equals(intent.getAction())) return;
        ArrayList<Uri> items = intent.getParcelableArrayListExtra(Intent.EXTRA_STREAM);
        StringBuilder s = new StringBuilder();
        try {
            for (Uri uri : items) try (InputStream in = getContentResolver().openInputStream(uri)) {
                MessageDigest digest = MessageDigest.getInstance("SHA-256");
                byte[] buf = new byte[4096]; int n;
                while ((n = in.read(buf)) != -1) digest.update(buf,0,n);
                for (byte b : digest.digest()) s.append(String.format(Locale.ROOT,"%02x",b));
                s.append(" ");
            }
        } catch (Exception e) { s.append(e); }
        status.setText(s.toString().trim());
    }
}
