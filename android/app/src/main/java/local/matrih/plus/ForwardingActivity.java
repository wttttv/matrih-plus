package local.matrih.plus;

import android.app.Activity;
import android.content.*;
import android.net.Uri;
import android.os.Bundle;
import android.widget.Toast;
import androidx.core.content.FileProvider;
import java.io.File;
import java.util.ArrayList;

public final class ForwardingActivity extends Activity {
    @Override public void onCreate(Bundle state) {
        super.onCreate(state);
        try {
            Intent source = getIntent();
            if (!Intent.ACTION_SEND_MULTIPLE.equals(source.getAction())) return;
            String target = "com.zhiliaoapp.musically";
            ArrayList<Uri> uris = new ArrayList<>();
            Object streams = source.getExtras() == null ? null : source.getExtras().get(Intent.EXTRA_STREAM);
            if (streams instanceof String && source.getComponent() != null && source.getComponent().getClassName().equals(getPackageName()+".AdbForwardingActivity")) {
                // Input paths are accepted only under the provider's media roots.
                for (String token : ((String)streams).split(",")) {
                    String part = token.trim();
                    if (part.startsWith("com.") && part.matches("[A-Za-z0-9_.]+")) { target = part; continue; }
                    File file = new File(part);
                    Uri readable = mediaUri(file);
                    if (readable != null) uris.add(readable);
                }
            } else if (streams instanceof ArrayList) {
                for (Object entry : (ArrayList<?>)streams) if (entry instanceof Uri) {
                    Uri uri = (Uri)entry;
                    if ("content".equals(uri.getScheme()) && !getPackageName().concat(".provider").equals(uri.getAuthority())
                            && checkCallingOrSelfUriPermission(uri,Intent.FLAG_GRANT_READ_URI_PERMISSION) == android.content.pm.PackageManager.PERMISSION_GRANTED)
                        uris.add(uri);
                }
            }
            if (uris.isEmpty()) { Toast.makeText(this,"No readable media",Toast.LENGTH_SHORT).show(); return; }
            Intent share = new Intent(Intent.ACTION_SEND_MULTIPLE).setType("image/*").setPackage(target);
            share.putParcelableArrayListExtra(Intent.EXTRA_STREAM,uris);
            ClipData clip = ClipData.newUri(getContentResolver(),"Media",uris.get(0));
            for (int i=1;i<uris.size();i++) clip.addItem(new ClipData.Item(uris.get(i)));
            share.setClipData(clip); share.addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION);
            startActivity(share);
        } catch (RuntimeException e) { Toast.makeText(this,"Cannot open the receiving app",Toast.LENGTH_SHORT).show(); }
        finally { finish(); }
    }
    private Uri mediaUri(File file) {
        if (!file.isAbsolute()) return null;
        try {
            File canonical = file.getCanonicalFile();
            File external = android.os.Environment.getExternalStorageDirectory().getCanonicalFile();
            String root = external.getPath() + File.separator;
            if (!canonical.getPath().startsWith(root)) return null;
            String relative = canonical.getPath().substring(root.length());
            if (android.os.Build.VERSION.SDK_INT >= 29 && !relative.startsWith("Android/")) {
                int slash = relative.lastIndexOf('/');
                if (slash < 0) return null;
                String directory = relative.substring(0, slash + 1);
                for (Uri collection : new Uri[]{android.provider.MediaStore.Images.Media.EXTERNAL_CONTENT_URI,
                        android.provider.MediaStore.Video.Media.EXTERNAL_CONTENT_URI}) {
                    try (android.database.Cursor rows = getContentResolver().query(collection,
                            new String[]{"_id"}, "relative_path=? AND _display_name=?",
                            new String[]{directory, canonical.getName()}, null)) {
                        if (rows != null && rows.moveToFirst())
                            return ContentUris.withAppendedId(collection, rows.getLong(0));
                    }
                }
            }
            if (canonical.isFile() && canonical.canRead())
                return FileProvider.getUriForFile(this, getPackageName()+".provider", canonical);
        } catch (java.io.IOException | IllegalArgumentException | SecurityException unreadable) {
            return null;
        }
        return null;
    }

}
