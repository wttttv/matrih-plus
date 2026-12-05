package local.matrih.plus.test;

import android.util.Xml;
import androidx.test.uiautomator.UiDevice;
import java.io.ByteArrayInputStream;
import java.io.ByteArrayOutputStream;
import java.io.IOException;
import org.xmlpull.v1.XmlPullParser;
import org.xmlpull.v1.XmlPullParserException;

/** A local snapshot is shared by the checks for one Reel. The reserve path reads afresh. */
final class WarmupHierarchy {
    private static final String[][] HOME_LABELS = {
        {"Home", "Search and explore", "Reels", "Profile", "Your story", "Add to story", "Message", "More actions for this post", "Instagram Home Feed"},
        {"首页", "搜索和探索", "Reels", "主页", "你的快拍", "发布快拍", "消息", "可对这篇帖子采取的更多操作", "Instagram 首页动态"},
        {"Дом", "Поиск и интересное", "Reels", "Профиль", "Ваша история", "Дополнить историю", "Сообщение", "Больше действий для этой публикации", "Главная лента Instagram"},
        {"Beranda", "Cara dan Jelajahi", "Reels", "Profil", "Cerita Anda", "Tambahkan ke cerita", "Pesan", "Tindakan lain untuk postingan ini", "Kabar Beranda Instagram"},
        {"Головна", "Пошук та огляд", "Reels", "Профіль", "Ваша розповідь", "Додати в розповідь", "Повідомлення", "Інші дії для цього допису", "Головна стрічка Instagram"}
    };
    private static final String[] SPONSORED = {"Sponsored","赞助","Реклама","Bersponsor","Реклама"};
    private static final String[] FOLLOWING = {"Following","正在关注","Подписки","Mengikuti","Відстежуються"};
    private static final String[] LANGUAGES = {"en", "zh", "ru", "id", "uk"};
    String language = "en";
    String following = FOLLOWING[0];
    String targetPackage = "com.instagram.android";
    boolean setLanguage(String language) {
        int i = java.util.Arrays.asList(LANGUAGES).indexOf(language);
        if (i < 0) return false;
        this.language = language;
        sponsored = SPONSORED[i];
        following = FOLLOWING[i];
        return true;
    }
    private String sponsored = "Sponsored";
    private byte[] snapshot;

    private static final java.util.regex.Pattern WHITESPACE =
            java.util.regex.Pattern.compile("[\\p{Z}\\u0009-\\u000d\\u0085]+");

    static String normalize(String text) {
        return text == null ? "" : WHITESPACE.matcher(text.toLowerCase(java.util.Locale.ROOT)).replaceAll(" ").trim();
    }

    static java.util.HashSet<String> labelsOnScreen(UiDevice device,String pkg) throws IOException, XmlPullParserException {
        java.util.HashSet<String> labels = new java.util.HashSet<>();
        XmlPullParser parser = Xml.newPullParser();
        parser.setInput(new ByteArrayInputStream(read(device)), "UTF-8");
        for (int event = parser.getEventType(); event != XmlPullParser.END_DOCUMENT; event = parser.next()) {
            if (event != XmlPullParser.START_TAG || !pkg.equals(parser.getAttributeValue(null,"package"))) continue;
            labels.add(normalize(parser.getAttributeValue(null,"text")));
            labels.add(normalize(parser.getAttributeValue(null,"content-desc")));
        }
        return labels;
    }

    boolean detectLanguage(UiDevice device, String pkg) throws IOException, XmlPullParserException {
        java.util.HashSet<String> labels=labelsOnScreen(device,pkg);
        int best = 0;
        int winner = -1;
        for (int i=0; i<HOME_LABELS.length; i++) {
            int score = 0;
            for (String label : HOME_LABELS[i]) if (labels.contains(normalize(label))) score++;
            if (score > best) { best = score; winner = i; }
            else if (score == best) winner = -1;
        }
        if (best < 3 || winner < 0) return false;
        return setLanguage(LANGUAGES[winner]);
    }

    boolean refresh(UiDevice device) throws IOException {
        snapshot = null;
        snapshot = read(device);
        return snapshot.length != 0;
    }

    private static byte[] read(UiDevice device) throws IOException {
        ByteArrayOutputStream out = new ByteArrayOutputStream();
        device.setCompressedLayoutHeirarchy(false);
        device.dumpWindowHierarchy(out);
        return out.toByteArray();
    }

    android.graphics.Rect bounds(UiDevice device, String id) throws IOException, XmlPullParserException {
        return bounds(device,id,true);
    }
    android.graphics.Rect bounds(UiDevice device, String id, boolean fresh) throws IOException, XmlPullParserException {
        return attributeBounds(fresh ? read(device) : snapshot, "resource-id",
                java.util.regex.Pattern.compile(java.util.regex.Pattern.quote(id)),false);
    }

    static android.graphics.Rect lookup(UiDevice device, String attribute, java.util.regex.Pattern expected, boolean firstOnly) throws IOException, XmlPullParserException {
        return attributeBounds(read(device),attribute,expected,firstOnly);
    }

    private static android.graphics.Rect attributeBounds(byte[] xml, String attribute, java.util.regex.Pattern expected, boolean firstOnly) throws IOException, XmlPullParserException {
        XmlPullParser parser = Xml.newPullParser();
        parser.setInput(new ByteArrayInputStream(xml), "UTF-8");
        for (int event = parser.getEventType(); event != XmlPullParser.END_DOCUMENT; event = parser.next()) {
            if (event != XmlPullParser.START_TAG) continue;
            String label = parser.getAttributeValue(null,attribute);
            if (label==null || !expected.matcher(label).matches()) continue;
            android.graphics.Rect bounds=parseBounds(parser.getAttributeValue(null,"bounds"));
            if (bounds!=null) return bounds;
            if (firstOnly) return null;
        }
        return null;
    }
    private static final java.util.regex.Pattern BOUNDS = java.util.regex.Pattern.compile("\\[(\\d+),(\\d+)\\]\\[(\\d+),(\\d+)\\]");
    static android.graphics.Rect parseBounds(String value) {
        if (value==null) return null;
        java.util.regex.Matcher m=BOUNDS.matcher(value);
        if (!m.find()) return null;
        try {
            return new android.graphics.Rect(Integer.parseInt(m.group(1)),Integer.parseInt(m.group(2)),
                    Integer.parseInt(m.group(3)),Integer.parseInt(m.group(4)));
        } catch (NumberFormatException invalid) {
            return null;
        }
    }

    static android.graphics.Rect permissionButton(UiDevice device) throws IOException, XmlPullParserException {
        byte[] xml=read(device);
        android.graphics.Rect preferred=attributeBounds(xml,"resource-id",java.util.regex.Pattern.compile("^.*:id/permission_allow(_all|_foreground_only)?_button$"),false);
        return preferred!=null ? preferred : attributeBounds(xml,"resource-id",java.util.regex.Pattern.compile("^.*:id/permission_allow_one_time_button$"),false);
    }

    static android.graphics.Rect xpath(UiDevice device,String expression) throws IOException {
        try {
            javax.xml.xpath.XPath xpath=javax.xml.xpath.XPathFactory.newInstance().newXPath();
            org.xml.sax.InputSource source=new org.xml.sax.InputSource(new ByteArrayInputStream(read(device)));
            org.w3c.dom.NodeList nodes=(org.w3c.dom.NodeList)xpath.evaluate(expression,source,javax.xml.xpath.XPathConstants.NODESET);
            for (int i=0;i<nodes.getLength();i++) {
                org.w3c.dom.Element node=(org.w3c.dom.Element)nodes.item(i);
                android.graphics.Rect rect=parseBounds(node.getAttribute("bounds"));
                if (rect!=null) return rect;
            }
            return null;
        } catch (javax.xml.xpath.XPathExpressionException malformed) {
            return null;
        }
    }

    static android.graphics.Rect threadsFollow(UiDevice device, String label) throws IOException, XmlPullParserException {
        XmlPullParser parser=Xml.newPullParser();
        parser.setInput(new ByteArrayInputStream(read(device)),"UTF-8");
        int parent=-1;
        for (int event=parser.getEventType();event!=XmlPullParser.END_DOCUMENT;event=parser.next()) {
            if (event==XmlPullParser.END_TAG && parser.getDepth()==parent) break;
            if (event!=XmlPullParser.START_TAG) continue;
            if (parent<0 && "feed_post_header".equals(parser.getAttributeValue(null,"resource-id")))
                parent=parser.getDepth();
            else if (parent>=0 && label.equals(parser.getAttributeValue(null,"content-desc"))) {
                android.graphics.Rect bounds=parseBounds(parser.getAttributeValue(null,"bounds"));
                if (bounds!=null) return bounds;
            }
        }
        return null;
    }

    static String threadsUsername(UiDevice device) throws IOException, XmlPullParserException {
        return descendantText(device,"Username","resource-id","ig_text",false);
    }

    static String threadsCaption(UiDevice device) throws IOException, XmlPullParserException {
        return descendantText(device,"feed_post_text","class","android.widget.TextView",true);
    }

    private static String descendantText(UiDevice device, String parentId, String attribute, String childValue, boolean firstParent) throws IOException, XmlPullParserException {
        XmlPullParser parser=Xml.newPullParser();
        parser.setInput(new ByteArrayInputStream(read(device)), "UTF-8");
        int parent=-1;
        for (int event=parser.getEventType();event!=XmlPullParser.END_DOCUMENT;event=parser.next()) {
            if (event==XmlPullParser.END_TAG && parser.getDepth()==parent) {
                if (firstParent) break;
                parent=-1;
            }
            if (event!=XmlPullParser.START_TAG) continue;
            if (parent<0 && parentId.equals(parser.getAttributeValue(null,"resource-id"))) {
                parent=parser.getDepth();
            } else if (parent>=0 && childValue.equals(parser.getAttributeValue(null,attribute))) {
                String text=parser.getAttributeValue(null,"text");
                if (text!=null && !text.trim().isEmpty() && parseBounds(parser.getAttributeValue(null,"bounds"))!=null) return text.trim();
            }
        }
        return "";
    }

    static boolean threadsSponsored(UiDevice device, String label) throws IOException, XmlPullParserException {
        byte[] xml=read(device);
        java.util.regex.Pattern exact=java.util.regex.Pattern.compile(java.util.regex.Pattern.quote(label));
        return attributeBounds(xml,"text",exact,false)!=null || attributeBounds(xml,"content-desc",exact,false)!=null;
    }

    String caption(UiDevice device, boolean fresh) throws IOException, XmlPullParserException {
        byte[] xml = fresh ? read(device) : snapshot;
        if (xml == null) throw new IOException("There's no hierarchical picture");
        XmlPullParser parser = Xml.newPullParser();
        parser.setInput(new ByteArrayInputStream(xml), "UTF-8");
        int parent = -1;
        for (int event = parser.getEventType(); event != XmlPullParser.END_DOCUMENT; event = parser.next()) {
            if (event == XmlPullParser.END_TAG && parser.getDepth() == parent) parent = -1;
            if (event != XmlPullParser.START_TAG) continue;
            if ((targetPackage+":id/clips_caption_component").equals(parser.getAttributeValue(null,"resource-id"))) {
                parent = parser.getDepth();
            } else if (parent >= 0 && "android.view.ViewGroup".equals(parser.getAttributeValue(null,"class"))) {
                String description = parser.getAttributeValue(null,"content-desc");
                if (description != null && description.codePointCount(0,description.length()) >= 3) return description;
            }
        }
        return "";
    }
    void clear() { snapshot = null; }

    boolean matches(UiDevice device, String marker, boolean fresh) throws IOException, XmlPullParserException {
        byte[] xml = fresh ? read(device) : snapshot;
        if (xml == null) throw new IOException("There's no hierarchical picture");
        XmlPullParser parser = Xml.newPullParser();
        try {
            parser.setInput(new ByteArrayInputStream(xml), "UTF-8");
            for (int event = parser.getEventType(); event != XmlPullParser.END_DOCUMENT; event = parser.next()) {
                if (event != XmlPullParser.START_TAG || !"node".equals(parser.getName())) continue;
                if ("sponsored".equals(marker)) {
                    String text = parser.getAttributeValue(null, "text");
                    if (sponsored.equals(text)) return true;
                } else if ("liked".equals(marker)) {
                    if ((targetPackage+":id/like_button").equals(parser.getAttributeValue(null, "resource-id"))
                            && "true".equals(parser.getAttributeValue(null, "selected"))) return true;
                } else throw new IOException("Unknown sign of the roller");
            }
            return false;
        } catch (XmlPullParserException invalid) {
            if (fresh) return false;
            throw invalid;
        }
    }
}
