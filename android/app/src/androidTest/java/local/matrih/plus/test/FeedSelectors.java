package local.matrih.plus.test;

import android.content.Context;
import android.graphics.Rect;
import androidx.test.uiautomator.UiDevice;
import java.io.ByteArrayInputStream;
import java.io.ByteArrayOutputStream;
import java.io.IOException;
import java.io.InputStream;
import java.util.regex.Matcher;
import java.util.regex.Pattern;
import javax.xml.parsers.DocumentBuilderFactory;
import javax.xml.xpath.XPath;
import javax.xml.xpath.XPathConstants;
import javax.xml.xpath.XPathFactory;
import org.json.JSONObject;
import org.w3c.dom.Document;
import org.w3c.dom.Element;
import org.w3c.dom.NodeList;

final class FeedSelectors {
    private final JSONObject locale;
    private final String pkg;
    private final UiDevice device;
    private static final Pattern BOUNDS = Pattern.compile("-?[0-9]+");

    FeedSelectors(Context context, UiDevice device, String pkg, String language) throws Exception {
        this.pkg = pkg;
        this.device = device;
        try (InputStream stream = context.getAssets().open("feed_selectors.json");
             ByteArrayOutputStream bytes = new ByteArrayOutputStream()) {
            byte[] buffer = new byte[4096];
            int count;
            while ((count = stream.read(buffer)) != -1) bytes.write(buffer, 0, count);
            locale = new JSONObject(bytes.toString("UTF-8")).getJSONObject(language);
        }
    }

    String[] labels(String key) {
        return locale.optJSONObject("labels").optString(key, key).split("[|]");
    }

    Document snapshot() throws Exception {
        ByteArrayOutputStream out = new ByteArrayOutputStream();
        device.dumpWindowHierarchy(out);
        return DocumentBuilderFactory.newInstance().newDocumentBuilder()
                .parse(new ByteArrayInputStream(out.toByteArray()));
    }

    NodeList matches(Document snapshot, String key) throws Exception {
        String selector = locale.getString(key).replace("com.instagram.android", pkg);
        XPath xpath = XPathFactory.newInstance().newXPath();
        return (NodeList) xpath.evaluate(selector, snapshot, XPathConstants.NODESET);
    }

    boolean click(Element node) throws IOException {
        return click(node,pkg);
    }

    boolean click(Element node,String expectedPackage) throws IOException {
        if (!expectedPackage.equals(device.getCurrentPackageName())) throw new IOException("Instagram window has changed");
        return clickBounds(node);
    }

    boolean clickBounds(Element node) {
        Rect bounds=bounds(node);
        return bounds!=null && !bounds.isEmpty() && device.click(bounds.centerX(),bounds.centerY());
    }
    boolean clickXPath(Rect rect){
        int x=(rect.left+rect.right)/2,y=(rect.top+rect.bottom)/2;
        if(x<0 || y<0)return false;
        java.util.concurrent.ThreadLocalRandom random=java.util.concurrent.ThreadLocalRandom.current();
        try{return device.click(Math.max(0,x+random.nextInt(11)-5),Math.max(0,y+random.nextInt(11)-5));}
        catch(RuntimeException unavailable){return false;}
    }
    static Rect bounds(Element node) {
        Matcher values = BOUNDS.matcher(node.getAttribute("bounds"));
        int[] corners = new int[4];
        for (int i = 0; i < corners.length; i++) {
            if (!values.find()) return null;
            corners[i] = Integer.parseInt(values.group());
        }
        return new Rect(corners[0], corners[1], corners[2], corners[3]);
    }
}
