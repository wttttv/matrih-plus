package local.matrih.plus.test;

import android.content.Context;
import android.os.SystemClock;
import android.graphics.Rect;
import androidx.test.uiautomator.UiDevice;
import androidx.test.uiautomator.UiObject;
import androidx.test.uiautomator.UiObjectNotFoundException;
import androidx.test.uiautomator.UiSelector;
import java.io.ByteArrayInputStream;
import java.io.ByteArrayOutputStream;
import java.io.IOException;
import java.io.InputStream;
import java.nio.charset.StandardCharsets;
import java.util.ArrayList;
import java.util.List;
import java.util.LinkedHashSet;
import java.util.Set;
import javax.xml.parsers.DocumentBuilderFactory;
import javax.xml.xpath.XPathConstants;
import javax.xml.xpath.XPathFactory;
import org.w3c.dom.Document;
import org.w3c.dom.Element;
import org.w3c.dom.NodeList;
import java.util.regex.Matcher;
import java.util.regex.Pattern;

import org.json.JSONObject;

final class InstagramProfileEditor {
    private static final Pattern BOUNDS = Pattern.compile("\\[([0-9]+),([0-9]+)\\]\\[([0-9]+),([0-9]+)\\]");
    interface Screen {
        boolean click(UiSelector selector, int millis) throws Exception;
        boolean exists(UiSelector selector, int millis) throws Exception;
        String text(UiSelector selector) throws Exception;
        void pause(long millis);
        Document snapshot() throws Exception;
        boolean tap(Rect bounds);
        boolean back();
    }

    private final Screen screen;
    private final String pkg;
    private final String language;
    private final JSONObject labels;

    InstagramProfileEditor(Screen screen, String pkg, String language, JSONObject labels) {
        this.screen = screen;
        this.pkg = pkg;
        this.language = language;
        this.labels = labels;
    }

    static InstagramProfileEditor from(Context context, UiDevice device, String pkg, String language) throws Exception {
        JSONObject translations;
        try (InputStream input = context.getAssets().open("instagram_profile_labels.json");
             ByteArrayOutputStream output = new ByteArrayOutputStream()) {
            byte[] buffer = new byte[4096];
            for (int size; (size = input.read(buffer)) != -1;) output.write(buffer, 0, size);
            translations = new JSONObject(new String(output.toByteArray(), StandardCharsets.UTF_8)).getJSONObject("labels");
        }
        return new InstagramProfileEditor(new Screen() {
            @Override public boolean click(UiSelector selector, int millis) throws Exception {
                UiObject item = device.findObject(selector);
                if (!item.waitForExists(millis)) return false;
                try {
                    return item.click();
                } catch (UiObjectNotFoundException stale) {
                    return false;
                }
            }

            @Override public boolean exists(UiSelector selector, int millis) {
                return device.findObject(selector).waitForExists(millis);
            }

            @Override public String text(UiSelector selector) throws Exception {
                return device.findObject(selector).getText();
            }

            @Override public Document snapshot() throws Exception {
                ByteArrayOutputStream dump = new ByteArrayOutputStream();
                device.dumpWindowHierarchy(dump);
                return DocumentBuilderFactory.newInstance().newDocumentBuilder()
                    .parse(new ByteArrayInputStream(dump.toByteArray()));
            }

            @Override public boolean tap(Rect bounds) {
                return device.click(bounds.centerX(), bounds.centerY());
            }

            @Override public void pause(long millis) { SystemClock.sleep(millis); }
            @Override public boolean back() { return device.pressBack(); }
        }, pkg, language, translations);
    }

    private UiSelector id(String name) {
        return new UiSelector().resourceId(pkg + ":id/" + name);
    }

    private void require(boolean clicked, String message) throws IOException {
        if (!clicked) throw new IOException(message);
    }

    private void open() throws Exception {
        require(screen.click(id("profile_tab"), 10000), "Profile tab not found");
        screen.pause(5000);
        String edit = label("Edit profile");
        for (int attempt = 0; attempt < 3; attempt++) {
            if (screen.click(new UiSelector().text(edit), 5000)) {
                screen.pause(500);
                boolean opened;
                try {
                    opened = screen.exists(id("action_bar_title").text(edit), 5000);
                } catch (Exception unavailable) {
                    opened = false;
                }
                if (opened) {
                    screen.pause(5000);
                    screen.click(new UiSelector().text(label("Not now")), 5000);
                    return;
                }
            }
            if (attempt < 2) screen.pause(700);
        }
        throw new IOException("Failed to enter Edit profile screen after 3 attempts");
    }

    private String label(String key) {
        JSONObject values = labels.optJSONObject(key);
        if (values == null) return key;
        String translated = values.optString(language, "");
        return translated.isEmpty() ? values.optString("en", key) : translated;
    }

    private UiSelector editText() {
        return new UiSelector().className("android.widget.EditText");
    }

    private UiSelector sibling(String key) {
        return new UiSelector().text(label(key)).fromParent(editText());
    }

    private UiSelector done() {
        return new UiSelector().description(label("Done"));
    }

    private void openField(String resource, String title, String failure, String inputFailure) throws Exception {
        if (!screen.click(id(resource), 5000)) {
            require(screen.click(sibling(title), 5000), failure);
        }
        screen.pause(10000);
        require(screen.exists(done(), 5000), "wait for Done button timeout");
        require(screen.click(editText(), 5000), inputFailure);
        screen.pause(2000);
    }

    private UiSelector labelSelector(String key) {
        String[] alternatives = label(key).split("[|]", -1);
        if (alternatives.length == 1) return new UiSelector().text(alternatives[0]);
        return new UiSelector().textMatches(exactRegex(java.util.Arrays.asList(alternatives)));
    }

    private Set<String> allText(String key) {
        Set<String> alternatives = new LinkedHashSet<>();
        JSONObject translations = labels.optJSONObject(key);
        if (translations == null) alternatives.addAll(java.util.Arrays.asList(key.split("[|]", -1)));
        else for (String locale : new String[]{"en","ru","uk","id","zh"}) {
            String value = translations.optString(locale, "");
            if (!value.isEmpty()) alternatives.addAll(java.util.Arrays.asList(value.split("[|]", -1)));
        }
        return alternatives;
    }

    private static String exactRegex(Iterable<String> values) {
        StringBuilder pattern = new StringBuilder();
        for (String value : values) {
            if (pattern.length() > 0) pattern.append('|');
            pattern.append(Pattern.quote(value));
        }
        return pattern.toString();
    }

    private void openAvatar() throws Exception {
        require(screen.click(labelSelector("Change profile picture|Edit picture or avatar"), 5000), "Change profile picture button not found");
        require(screen.click(labelSelector("Choose from library"), 5000), "Choose from library button not found");
    }

    private void openLink() throws Exception {
        require(screen.click(labelSelector("Links|Add link"), 5000), "Links or Add link button not found");
        screen.pause(2000);
        require(screen.click(labelSelector("Add link|Add external link"), 5000), "Add link|Add external link button not found");
        screen.pause(2000);
        require(screen.click(labelSelector("URL"), 5000), "URL option not found");
        screen.pause(2000);
        require(screen.click(editText(), 5000), "URL EditText not found");
    }

    private boolean returnFrom(String title, int wait) throws Exception {
        try {
            if (!screen.exists(labelSelector(title), wait)) return false;
        } catch (Exception unavailable) {
            return false;
        }
        return screen.click(id("action_bar_button_back"), 5000);
    }

    private static String xpathLiteral(String text) {
        if (!text.contains("'")) return "'" + text + "'";
        if (!text.contains("\"")) return "\"" + text + "\"";
        return "concat('" + text.replace("'", "', \"'\", '") + "')";
    }

    private List<String> exactLabels(String key) {
        List<String> result = new ArrayList<>();
        for (String name : allText(key)) {
            String text = xpathLiteral(name);
            result.add("//*[@text=" + text + " or @content-desc=" + text + "]");
        }
        return result;
    }

    private List<String> privacySwitch(boolean state) {
        List<String> result = new ArrayList<>();
        String checked = "@checked='" + state + "'";
        for (String name : allText("Private account")) {
            String text = xpathLiteral(name);
            result.add("//*[@checkable='true' and " + checked +
                " and (starts-with(@content-desc," + text + ") or starts-with(@text," + text + "))]");
            result.add("//*[@text=" + text + " or @content-desc=" + text +
                "]/ancestor::*[count(.//*[@checkable='true'])=1][1]//*[@checkable='true' and " + checked + "]");
        }
        result.add("(//*[@checkable='true'])[1][" + checked + "]");
        return result;
    }

    private Rect firstBounds(Document tree, List<String> paths) throws Exception {
        javax.xml.xpath.XPath xpath = XPathFactory.newInstance().newXPath();
        for (String path : paths) {
            NodeList nodes = (NodeList) xpath.evaluate(path, tree, XPathConstants.NODESET);
            for (int i = 0; i < nodes.getLength(); i++) {
                Rect bounds = xpathBounds((Element) nodes.item(i));
                if (bounds != null) return bounds;
            }
        }
        return null;
    }

    private static Rect xpathBounds(Element node) {
        Matcher match = BOUNDS.matcher(node.getAttribute("bounds"));
        if (!match.find()) return null;
        try {
            return new Rect(Integer.parseInt(match.group(1)),Integer.parseInt(match.group(2)),
                Integer.parseInt(match.group(3)),Integer.parseInt(match.group(4)));
        } catch (NumberFormatException unsupported) {
            return null;
        }
    }

    private boolean clickXPath(List<String> paths) {
        try {
            Rect bounds = firstBounds(screen.snapshot(), paths);
            return bounds != null && screen.tap(bounds);
        } catch (Exception unavailable) {
            return false;
        }
    }

    private void openSettings() throws Exception {
        require(screen.click(id("profile_tab"), 10000), "Failed to open Settings and activity");
        screen.pause(2000);
        if (!screen.click(new UiSelector().descriptionMatches(exactRegex(allText("Options"))), 5000)) {
            require(screen.click(id("action_bar_button_settings"), 3000), "Failed to open Settings and activity");
        }
        screen.pause(2000);
        screen.click(new UiSelector().textMatches(exactRegex(allText("ig:Settings and activity|Settings and privacy|Settings"))), 3000);
        screen.pause(3000);
    }

    private boolean hasPrivacySwitch(boolean state) {
        try {
            return firstBounds(screen.snapshot(), privacySwitch(state)) != null;
        } catch (Exception unavailable) {
            return false;
        }
    }

    private Object readPrivacy() {
        if (hasPrivacySwitch(true)) return true;
        if (hasPrivacySwitch(false)) return false;
        return JSONObject.NULL;
    }

    Object run(JSONObject request) throws Exception {
        String step = request.getString("step");
        switch (step) {
            case "open": open(); return true;
            case "read_username": return screen.text(id("username").childSelector(editText().childSelector(editText())));
            case "read_username_fallback": return screen.text(sibling("Username"));
            case "open_avatar": openAvatar(); return true;
            case "save_avatar": require(screen.click(labelSelector("Done"), 5000), "Done button not found"); return true;
            case "open_name":
                openField("full_name", "Name", "Name field not found", "Name EditText not found"); return true;
            case "save_name": require(screen.click(done(), 5000), "Done button not found after name input"); return true;
            case "confirm_name": return screen.click(labelSelector("Change name"), 5000);
            case "open_username":
                openField("username", "Username", "Username field not found", "username EditText not found"); return true;
            case "save_username": return screen.click(done().enabled(true), 5000);
            case "open_bio":
                openField("bio", "Bio", "Bio field not found", "Bio EditText not found"); return true;
            case "select_bio_mention": return screen.click(id("row_search_avatar_with_ring").className("android.widget.Button").instance(0), 3000);
            case "save_bio": require(screen.click(done(), 5000), "Done button not found after bio input"); return true;
            case "confirm_discard": return screen.click(labelSelector("Yes"), 5000);
            case "open_link": openLink(); return true;
            case "save_link": require(screen.click(done(), 5000), "Done button not found"); return true;
            case "return_name": return returnFrom("Name", 5000);
            case "return_username": return returnFrom("Username", 5000);
            case "return_bio": return returnFrom("Bio", 5000);
            case "return_link": return returnFrom("Links", 3000);
            case "open_settings": openSettings(); return true;
            case "find_privacy": return clickXPath(exactLabels("Account privacy"));
            case "read_privacy": return readPrivacy();
            case "toggle_privacy":
                require(clickXPath(privacySwitch(request.getBoolean("value"))), "Failed to tap the Private account switch");
                return true;
            case "confirm_privacy":
                return clickXPath(exactLabels(request.getBoolean("value") ? "Switch to private" : "Switch to public"));
            case "back": return screen.back();
            default: throw new IOException("Unknown Instagram profile step: " + step);
        }
    }
}
