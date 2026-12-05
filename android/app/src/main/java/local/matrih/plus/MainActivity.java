package local.matrih.plus;

import android.Manifest;
import android.app.*;
import android.content.*;
import android.content.pm.PackageManager;
import android.graphics.Typeface;
import android.net.*;
import android.os.*;
import android.provider.Settings;
import android.text.format.Formatter;
import android.view.*;
import android.view.inputmethod.*;
import android.widget.*;
import java.io.*;
import java.net.*;
import java.text.SimpleDateFormat;
import java.util.*;
import java.util.concurrent.*;

public final class MainActivity extends Activity {
    private static final int BLUE = 0xff386889, WHITE = 0xffffffff;
    private final Handler handler = new Handler(Looper.getMainLooper());
    private final ExecutorService network = Executors.newSingleThreadExecutor();
    private final Map<String,TextView> values = new LinkedHashMap<>();
    private LinearLayout page, section;
    private TextView clock, zone, status;
    private boolean lookupPending;
    private final Runnable tick = new Runnable() {
        @Override public void run() {
            clock.setText(new SimpleDateFormat("HH:mm:ss", Locale.getDefault()).format(new Date()));
            zone.setText(TimeZone.getDefault().getDisplayName());
            status.setText(PhoneAgent.online ? "Agent running" : "Agent not started!");
            handler.postDelayed(this, 1000);
        }
    };

    @Override public void onCreate(Bundle state) {
        super.onCreate(state);
        ScrollView scroll = new ScrollView(this);
        page = new LinearLayout(this);
        page.setOrientation(LinearLayout.VERTICAL);
        page.setBackgroundColor(0xffeef2f5);
        scroll.addView(page);
        setContentView(scroll);
        getWindow().setStatusBarColor(BLUE);
        header("Matrih+ v" + version());
        LinearLayout top = horizontal(page);
        LinearLayout time = new LinearLayout(this);
        time.setOrientation(LinearLayout.VERTICAL);
        top.addView(time, new LinearLayout.LayoutParams(0, -2, 1));
        clock = text(time, "", 24);
        zone = text(time, "", 12);
        status = text(top, "", 13);
        button(top, "↻", "Refresh", this::refresh);
        group("Hardware Info");
        for (String name : new String[]{"Model","Version","CPU","Memory","Storage","Language"}) row(name);
        rowAction("IME", "Switch", () -> ((InputMethodManager)getSystemService(INPUT_METHOD_SERVICE)).showInputMethodPicker());
        group("Network Info");
        row("IP"); row("WAN IP");
        group("Permissions");
        rowAction("Photos / videos", "Access", this::requestMedia);
        rowAction("Notifications", "Settings", this::notifications);
        rowAction("Overlay", "Settings", () -> {
            if (Build.VERSION.SDK_INT >= 23) startActivity(new Intent(Settings.ACTION_MANAGE_OVERLAY_PERMISSION, Uri.parse("package:" + getPackageName())));
        });
        if (state == null) requestMedia();
    }

    private String[] mediaPermissions() {
        return Build.VERSION.SDK_INT >= 33
                ? new String[]{Manifest.permission.READ_MEDIA_IMAGES,Manifest.permission.READ_MEDIA_VIDEO}
                : new String[]{Manifest.permission.READ_EXTERNAL_STORAGE};
    }
    private boolean hasMediaAccess() {
        for (String permission : mediaPermissions())
            if (androidx.core.content.ContextCompat.checkSelfPermission(this,permission) != PackageManager.PERMISSION_GRANTED)
                return false;
        return true;
    }
    private void requestMedia() {
        if (Build.VERSION.SDK_INT >= 23 && !hasMediaAccess()) requestPermissions(mediaPermissions(),4);
    }
    private String version() {
        try { return getPackageManager().getPackageInfo(getPackageName(), 0).versionName; }
        catch (PackageManager.NameNotFoundException e) { throw new IllegalStateException(e); }
    }
    private int dp(int value) { return Math.round(value * getResources().getDisplayMetrics().density); }
    private TextView text(LinearLayout parent, String label, int size) {
        TextView view = new TextView(this); view.setText(label); view.setTextSize(size);
        view.setTextColor(0xff203340); parent.addView(view); return view;
    }
    private void header(String label) {
        TextView h = text(page, label, 19); h.setTypeface(Typeface.DEFAULT_BOLD);
        h.setBackgroundColor(BLUE); h.setTextColor(WHITE); h.setPadding(dp(16),dp(12),dp(16),dp(12));
    }
    private void group(String name) {
        header(name); section = new LinearLayout(this); section.setBackgroundColor(WHITE);
        section.setOrientation(LinearLayout.VERTICAL); page.addView(section);
    }
    private LinearLayout horizontal(LinearLayout parent) {
        LinearLayout line = new LinearLayout(this); line.setGravity(Gravity.CENTER_VERTICAL);
        line.setPadding(dp(12),dp(6),dp(12),dp(6)); line.setMinimumHeight(dp(43)); parent.addView(line); return line;
    }
    private void row(String label) { rowAction(label, null, null); }
    private void rowAction(String label, String action, Runnable run) {
        LinearLayout line = horizontal(section);
        TextView key = text(line,label,14); key.setWidth(dp(99)); key.setTypeface(Typeface.DEFAULT_BOLD);
        TextView value = text(line,"",14);
        value.setLayoutParams(new LinearLayout.LayoutParams(0,-2,1)); values.put(label,value);
        if (action != null) button(line,action,action,run);
    }
    private void button(LinearLayout line, String label, String description, Runnable run) {
        Button btn = new Button(this); btn.setText(label); btn.setContentDescription(description);
        btn.setOnClickListener(v -> run.run()); line.addView(btn);
    }
    private void set(String key, String value) { values.get(key).setText(value); }
    private void refresh() {
        set("Model",Build.MANUFACTURER + " " + Build.MODEL);
        set("Version","Android " + Build.VERSION.RELEASE + " SDK " + Build.VERSION.SDK_INT);
        set("CPU",Build.HARDWARE + ", " + Runtime.getRuntime().availableProcessors() + " cores");
        ActivityManager.MemoryInfo mem = new ActivityManager.MemoryInfo();
        ((ActivityManager)getSystemService(ACTIVITY_SERVICE)).getMemoryInfo(mem);
        set("Memory", sizes(mem.availMem, mem.totalMem));
        StatFs fs = new StatFs(Environment.getDataDirectory().getPath());
        set("Storage", sizes(fs.getAvailableBytes(),fs.getTotalBytes()));
        set("Language",Locale.getDefault().toLanguageTag());
        String ime = Settings.Secure.getString(getContentResolver(),Settings.Secure.DEFAULT_INPUT_METHOD);
        set("IME",ime);
        for (InputMethodInfo method : ((InputMethodManager)getSystemService(INPUT_METHOD_SERVICE)).getEnabledInputMethodList())
            if (method.getId().equals(ime)) set("IME",method.loadLabel(getPackageManager()).toString());
        String ip = "Unavailable";
        try {
            for (NetworkInterface nic : Collections.list(NetworkInterface.getNetworkInterfaces()))
                if (nic.isUp() && !nic.isLoopback())
                    for (InetAddress address : Collections.list(nic.getInetAddresses()))
                        if (address instanceof Inet4Address && "Unavailable".equals(ip)) ip = address.getHostAddress();
        } catch (SocketException ignored) { }
        set("IP",ip);
        set("Photos / videos", hasMediaAccess() ? "Allowed" : "Limited");
        set("Notifications",androidx.core.app.NotificationManagerCompat.from(this).areNotificationsEnabled() ? "Allowed" : "Off");
        set("Overlay",Build.VERSION.SDK_INT < 23 || Settings.canDrawOverlays(this) ? "Allowed" : "Off");
        if (BuildConfig.PUBLIC_IP_ENDPOINT.isEmpty()) {
            set("WAN IP", "Not configured");
        } else if (!lookupPending) {
            lookupPending = true; set("WAN IP","Loading…");
            network.execute(() -> {
                String result = externalIp();
                runOnUiThread(() -> { lookupPending = false; if (!isDestroyed()) set("WAN IP",result); });
            });
        }
    }
    private String sizes(long available, long total) {
        return Formatter.formatFileSize(this,available) + " / " + Formatter.formatFileSize(this,total);
    }
    private static String externalIp() {
        HttpURLConnection conn = null;
        try {
            URL endpoint = new URL(BuildConfig.PUBLIC_IP_ENDPOINT);
            if (!"https".equals(endpoint.getProtocol())) return "Unavailable";
            conn = (HttpURLConnection)endpoint.openConnection();
            conn.setInstanceFollowRedirects(false);
            conn.setConnectTimeout(5000); conn.setReadTimeout(5000);
            try (BufferedReader reader = new BufferedReader(new InputStreamReader(conn.getInputStream()))) {
                String result = reader.readLine();
                return result == null ? "Unavailable" : result.trim();
            }
        } catch (IOException e) { return "Unavailable"; }
        finally { if (conn != null) conn.disconnect(); }
    }
    private void notifications() {
        if (Build.VERSION.SDK_INT >= 33 && checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED) {
            requestPermissions(new String[]{Manifest.permission.POST_NOTIFICATIONS}, 3); return;
        }
        startActivity(new Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS,Uri.parse("package:" + getPackageName())));
    }
    @Override protected void onResume() { super.onResume(); refresh(); tick.run(); }
    @Override protected void onPause() { super.onPause(); handler.removeCallbacks(tick); }
    @Override protected void onDestroy() { network.shutdownNow(); super.onDestroy(); }
}
