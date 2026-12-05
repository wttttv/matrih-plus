package local.matrih.plus.test;

import android.os.SystemClock;
import androidx.test.uiautomator.By;
import androidx.test.uiautomator.BySelector;
import androidx.test.uiautomator.UiDevice;
import androidx.test.uiautomator.UiObject2;
import androidx.test.uiautomator.Until;
import java.io.IOException;
import java.util.List;
import java.util.regex.Pattern;

final class ThreadsWarmup {
    private final UiDevice device;
    private final String targetPackage;
    private final java.util.function.Predicate<android.graphics.Rect> tapBounds;
    private String language="en";

    private String tr(String key) {
        return ThreadsLabels.get(key,language);
    }

    private static final String[][] HOME_LABELS = {
        {"Feed","Messages","Create","Activity","Profile","More options","What's new?","Photo preview"},
        {"Лента","Сообщения","Создать","Действия","Профиль","Ещё","Что нового?","Предпросмотр фото"},
        {"Стрічка","Повідомлення","Створити","Дії","Профіль","Більше","Що нового?","Передперегляд світлини"},
        {"Beranda","Pesan","Buat","Aktivitas","Profil","Opsi lainnya","Apa yang baru?","Pratinjau foto"},
        {"动态","消息","创建","主页","更多选项","分享新鲜事","照片预览"}
    };

    private boolean detectLanguage(String preferred) throws IOException {
        for (String lang:ThreadsLabels.LANGUAGES) {
            if (lang.equals(preferred)) { language=lang; return true; }
        }
        for (int pass=0;pass<3;pass++) {
            java.util.Set<String> labels;
            try {
                labels=WarmupHierarchy.labelsOnScreen(device,targetPackage);
            } catch (org.xmlpull.v1.XmlPullParserException malformed) {
                labels=java.util.Collections.emptySet();
            }
            String best=null;
            int highest=0;
            for (int i=0;i<HOME_LABELS.length;i++) {
                int score=0;
                for (String phrase:HOME_LABELS[i]) {
                    if (labels.contains(WarmupHierarchy.normalize(phrase))) score++;
                }
                if (score>highest) {best=ThreadsLabels.LANGUAGES[i]; highest=score;}
                else if (score==highest) best=null;
            }
            if (highest>=3 && best!=null) { language=best; return true; }
            if (pass<2) SystemClock.sleep(2000);
        }
        return false;
    }

    private void startupDialogs() throws IOException {
        for (int i=0;i<4;i++) {
            android.graphics.Rect button;
            try {
                button=WarmupHierarchy.permissionButton(device);
            } catch (org.xmlpull.v1.XmlPullParserException malformed) {
                break;
            }
            if (button==null || !device.click(button.centerX(),button.centerY())) break;
            SystemClock.sleep(1000);
        }
        for (int i=0;i<4;i++) {
            if (!currentActivity().contains("com.instagram.modal.ModalActivity") || hasEditor()) break;
            UiObject2 dismiss=device.wait(Until.findObject(By.desc(labels("Not now","暂不","Не сейчас","Nanti saja","Не зараз"))),2000);
            if (!click(dismiss)) break;
            SystemClock.sleep(3000);
        }
        closeSheet();
    }

    private boolean hasEditor() throws IOException {
        try {
            return WarmupHierarchy.lookup(device,"class",labels("android.widget.EditText"),false)!=null;
        } catch (org.xmlpull.v1.XmlPullParserException malformed) {
            return false;
        }
    }

    private String currentActivity() throws IOException {
        String output=device.executeShellCommand("dumpsys activity activities");
        java.util.regex.Matcher resumed=Pattern.compile("(?m)^.*?ResumedActivity:.*?([A-Za-z0-9_.]+/[A-Za-z0-9_.$]+)").matcher(output);
        return resumed.find() ? resumed.group(1) : "";
    }

    private void relaunch() throws IOException {
        device.executeShellCommand("am start -n "+targetPackage+"/com.instagram.barcelona.mainactivity.BarcelonaActivity");
    }

    private boolean prepare(String preferred, boolean alreadyOpen) throws IOException {
        startupDialogs();
        boolean exitedByBack=false;
        for (int attempt=0; attempt<10; attempt++) {
            SystemClock.sleep(3000);
            if (find("tabs_bottom_bar",1000)!=null) {
                if (detectLanguage(preferred)) return true;
                startupDialogs();
                if (detectLanguage(preferred)) return true;
                throw new IOException("Failed to identify Threads language");
            }
            String activity=currentActivity();
            if (activity.contains("com.instagram.modal.ModalActivity")) throw new IOException("The account is not logged into Threads");
            if (activity.contains("com.instagram.barcelona.login.activity.LoginActivity")) {
                if (device.hasObject(id("login_screen_continue_with_ig_button")) || device.hasObject(id("ig_text").clazz("android.widget.Button")))
                    throw new IOException("The account is not logged into Threads");
                continue;
            }
            if (!activity.startsWith(targetPackage+"/")) {
                if (exitedByBack) {relaunch(); exitedByBack=false; alreadyOpen=false;}
                else device.pressBack();
            } else if (!closeSheet() && alreadyOpen) {
                exitedByBack=true;
                device.pressBack();
            }
        }
        throw new IOException("Unable to confirm entry to Threads");
    }

    ThreadsWarmup(UiDevice device, String targetPackage, java.util.function.Predicate<android.graphics.Rect> tapBounds) {
        this.tapBounds = tapBounds;
        this.device = device;
        this.targetPackage = targetPackage;
    }

    private BySelector id(String name) {
        return By.res(name);
    }

    private UiObject2 find(String name, long timeout) {
        return device.wait(Until.findObject(id(name)), timeout);
    }

    private static Pattern labels(String... values) {
        String[] escaped = new String[values.length];
        for (int i=0; i<values.length; ++i) escaped[i] = Pattern.quote(values[i]);
        return Pattern.compile(String.join("|", escaped));
    }

    private static boolean click(UiObject2 node) {
        if (node == null) return false;
        node.click();
        return true;
    }

    private void requireClick(UiObject2 node, String error) throws IOException {
        if (!click(node)) throw new IOException(error);
    }

    private boolean closeSheet() throws IOException {
        if (click(device.wait(Until.findObject(By.desc(sheetPattern())),1000))) {
            SystemClock.sleep(1000);
            return true;
        }
        return false;
    }

    private static Pattern sheetPattern() {
        return labels("Close sheet","Закрыть панель","Закрити панель","Tutup lembaran","关闭菜单");
    }

    private boolean idTarget(String name, int timeout, boolean tap) throws IOException {
        boolean firstOnly=name.equals("feed_post_text") || name.equals("feed_post_ufi_repost_button") || name.equals("feed_post_ufi_like_button") || name.equals("feed_post_ufi_unlike_button");
        return target(id(name),"resource-id",labels(name),timeout,tap,firstOnly);
    }

    private boolean marker(String name) throws IOException {
        return idTarget(name,1000,false);
    }

    private boolean feed() throws IOException {
        if (marker("PermalinkScreen")) return false;
        return marker("MainFeedScreen") || find("tabs_bottom_bar",1000)!=null || marker("feed_post_header");
    }

    private void requireForeground() throws IOException {
        String activity=currentActivity();
        if (!activity.startsWith(targetPackage+"/"))
            throw new IOException("Threads left the foreground while returning to the warmup feed: "+activity);
    }

    private boolean returnFeed() throws IOException {
        for (int attempt=0; attempt<3; attempt++) {
            if (feed()) return true;
            requireForeground();
            boolean permalink=marker("PermalinkScreen");
            boolean composer=find("new_thread_screen_composer",1000)!=null;
            boolean known=permalink || composer || (find("feed_post_ufi_reply_button",1000)!=null
                && !marker("feed_post_header") && find("tabs_bottom_bar",1000)==null);
            if (!known) {
                SystemClock.sleep(10000);
                if (feed()) return true;
                throw new IOException("threads showed an unknown screen while returning to the warmup feed");
            }
            if (!idTarget("navigation_bar_back_button",2000,true)) device.pressBack();
            for (int poll=0; poll<10; poll++) {
                SystemClock.sleep(1000);
                if (feed()) return true;
                requireForeground();
                if (composer && marker("PermalinkScreen")) break;
            }
        }
        return feed();
    }

    private boolean mainFeed() throws IOException {
        for (int attempt=0;attempt<6;attempt++) {
            if (idTarget("MainFeedScreen",2000,false)) return true;
            if (!currentActivity().startsWith(targetPackage+"/")) return false;
            device.pressBack();
            SystemClock.sleep(2000);
        }
        return idTarget("MainFeedScreen",2000,false);
    }

    private boolean selectFeed(boolean following) throws IOException {
        if (!marker("MainFeedScreen")) {
            idTarget("barcelona_tab_main_feed",10000,true);
            SystemClock.sleep(2000);
            if (!marker("MainFeedScreen") && !mainFeed())
                throw new IOException("could not get the threads main feed on screen");
        }
        if (!idTarget("main_feed_menu_button",5000,true)) throw new IOException("threads feed selector button was not on screen");
        SystemClock.sleep(1000);
        Pattern row=following ? labels(tr("Following")) : labels(tr("For You"),"For you");
        if (!target(By.text(tr(following ? "Following" : "For You")),"text",row,5000,true,false)) {
            closeSheet();
            throw new IOException("threads feed row was not found");
        }
        SystemClock.sleep(3000);
        if (!feed()) throw new IOException("threads feed did not finish loading");
        return true;
    }

    private boolean search(String value) throws IOException {
        String query=value.trim();
        if (query.isEmpty()) throw new IOException("threads topic search was empty");
        if (!mainFeed()) throw new IOException("could not get back to the feed, which is the only screen threads search opens from");
        if (!idTarget("main_feed_search_button",5000,true)) throw new IOException("the feed's search button was not on screen");
        SystemClock.sleep(2000);
        if (!idTarget("BdsSearchBarInput",10000,true)) throw new IOException("threads search did not open");
        SystemClock.sleep(1000);
        device.executeShellCommand("am broadcast -a ADB_CLEAR_TEXT -p local.matrih.plus");
        SystemClock.sleep(1000);
        type(query);
        device.pressEnter();
        for (int i=0; i<8; i++) {
            SystemClock.sleep(2000);
            if (marker("feed_post_header")) return true;
        }
        throw new IOException("threads search results did not open");
    }

    private static String normalizedUser(String name) {
        return name == null ? "" : name.replaceAll("^[\\p{Z}\\s\\x85]+|[\\p{Z}\\s\\x85]+$","").replaceFirst("^@+", "").toLowerCase(java.util.Locale.ROOT);
    }

    private String activeUser() throws IOException {
        try {
            return WarmupHierarchy.threadsUsername(device);
        } catch (org.xmlpull.v1.XmlPullParserException malformed) {
            return "";
        }
    }

    private boolean openSwitcher(boolean settings) {
        UiObject2 tab=find("barcelona_tab_profile",10000);
        if (tab==null) return false;
        if (settings) {
            tab.click();
            if (find("ProfileScreen",10000)==null || !click(find("profile_screen_profile_settings",10000)) || find("SettingsScreen",10000)==null) return false;
            for (int i=0;i<=6;i++) {
                UiObject2 accounts=device.wait(Until.findObject(id("ig_text").textContains(tr("th:Switch accounts"))),2000);
                if (click(accounts)) break;
                if (i==6) return false;
                int x=device.getDisplayWidth()/2,h=device.getDisplayHeight();
                device.swipe(x,h*4/5,x,h/5,25);
                SystemClock.sleep(1000);
            }
        } else tab.longClick();
        return device.wait(Until.findObject(By.desc(sheetPattern())),10000)!=null;
    }

    private boolean switchUser(String name, boolean settings) throws IOException {
        name=name.replaceAll("^[\\p{Z}\\s\\x85]+|[\\p{Z}\\s\\x85]+$","").replaceFirst("^@+", "");
        if (!click(find("barcelona_tab_profile",10000)) || find("ProfileScreen",10000)==null) return false;
        String current=activeUser();
        if (current.isEmpty()) throw new IOException("could not read the active Threads username");
        if (normalizedUser(name).equals(normalizedUser(current))) return idTarget("barcelona_tab_main_feed",10000,true);
        if (!openSwitcher(settings) && !openSwitcher(!settings)) return false;
        device.wait(Until.hasObject(id("ig_text").text(name)),5000);
        for (UiObject2 user:device.findObjects(id("ig_text").text(name))) {
            UiObject2 row=user.getParent();
            if (row==null) continue;
            int texts=0;
            boolean first=false;
            for (UiObject2 child:row.getChildren()) {
                String res=child.getResourceName();
                if ("ig_text".equals(res)) {
                    if (texts++==0) first=name.equals(child.getText());
                }
            }
            if (texts==2 && first) {
                user.click();
                for (int i=0;i<6;i++) {
                    SystemClock.sleep(3000);
                    if (click(find("barcelona_tab_profile",10000)) && find("ProfileScreen",10000)!=null && normalizedUser(name).equals(normalizedUser(activeUser())))
                        return idTarget("barcelona_tab_main_feed",10000,true);
                }
                return false;
            }
        }
        closeSheet();
        throw new IOException("The Threads account is missing from the list:" + name);
    }

    private boolean openPost() throws IOException {
        if (!idTarget("feed_post_text",5000,true))
            throw new IOException("no threads post caption was available in the current feed");
        if (!idTarget("PermalinkScreen",10000,false)) throw new IOException("tapping the threads feed post did not open its permalink");
        return true;
    }

    private void closeMenu() throws IOException {
        closeSheet();
    }

    private void type(String value) throws IOException {
        String encoded=android.util.Base64.encodeToString(value.getBytes(java.nio.charset.StandardCharsets.UTF_8),android.util.Base64.NO_WRAP);
        device.executeShellCommand("am broadcast -a MATRIH_SIMULATE_TYPING -p local.matrih.plus --es text "+encoded);
    }

    private static final Pattern FLAGS = Pattern.compile("flags=0x([0-9a-fA-F]+)");

    private boolean uploading() throws IOException {
        String dump=device.executeShellCommand("dumpsys notification");
        for (String record : dump.split("\\r?\\n")) {
            if (!record.contains("NotificationRecord")) continue;
            if (!record.contains("pkg="+targetPackage+" ") || !Pattern.compile("(?:^|[\\s,(])channel=ig_posting_status(?:[\\s,)\\]]|$)").matcher(record).find()) continue;
            java.util.regex.Matcher match=FLAGS.matcher(record);
            if (match.find() && (Long.parseLong(match.group(1),16) & 0x42) != 0) return true;
        }
        return false;
    }

    private void awaitUpload(long finishBudget) {
        long started=SystemClock.elapsedRealtime();
        boolean observed=false;
        try {
            while (true) {
                if (uploading()) observed=true;
                else if (observed) return;
                if (SystemClock.elapsedRealtime()-started >= (observed ? finishBudget : 5000)) return;
                SystemClock.sleep(1000);
            }
        } catch (IOException | NumberFormatException e) { SystemClock.sleep(3000); }
    }

    String publish(org.json.JSONObject request, FeedPost.Host host) throws Exception {
        ThreadsPost.Screen screen = new ThreadsPost.Screen() {
            public boolean resource(String name, int timeout, boolean tap) throws Exception {
                if (tap && name.equals("new_thread_screen_post_button")) {
                    UiObject2 button = device.wait(Until.findObject(By.res(name)),timeout);
                    return FeedPost.submit(host,button);
                }
                if (tap && request.optBoolean("draft") && name.equals(targetPackage+":id/igds_alert_dialog_primary_button")) {
                    UiObject2 button=device.wait(Until.findObject(By.res(name)),timeout);
                    return FeedPost.submit(host,button,"draft_permit");
                }
                if(name.equals(targetPackage+":id/igds_alert_dialog_headline")) {
                    try {return device.wait(Until.hasObject(By.res(name)),timeout);}
                    catch(RuntimeException unreadable){return false;}
                }
                if (timeout==0) {
                    return device.hasObject(By.res(name));
                }
                return idTarget(name,timeout,tap);
            }
            public boolean tile(int index) throws Exception {
                androidx.test.uiautomator.UiObject tile=device.findObject(
                    new androidx.test.uiautomator.UiSelector().resourceId(ThreadsPost.GRID).instance(index));
                if(tile.waitForExists(5000) && tile.click()) return true;
                android.graphics.Rect rect=WarmupHierarchy.xpath(device,
                    "(//*[@resource-id='"+ThreadsPost.GRID+"'])["+(index+1)+"]");
                return rect!=null && tapBounds.test(rect);
            }
            public boolean done() throws IOException {
                String label=language.startsWith("zh") ? "完成" : language.equals("id") ? "Selesai" :
                    language.equals("uk") || language.equals("ru") ? "Готово" : "Done";
                return menuLabel("text",label,5000,true);
            }
            public void enter(String value) throws IOException {
                PostTyping.enter(device,value);
            }
            public boolean failed() {
                try { return device.hasObject(By.text(ThreadsPost.FAILURE)); }
                catch (RuntimeException unreadable) { return false; }
            }
            public void sleep(long millis) { SystemClock.sleep(millis); }
            public void upload() { awaitUpload(600000); }
        };
        return new ThreadsPost(screen,targetPackage).run(request.getString("caption"),request.getBoolean("media"),
            request.getInt("count"),request.getInt("wait"),request.getBoolean("draft"));
    }

    private String reply(String value, boolean first) throws IOException {
        int index=first ? 1 : 0;
        long until=SystemClock.elapsedRealtime()+5000;
        while (true) {
            List<UiObject2> buttons=device.findObjects(id("feed_post_ufi_reply_button"));
            if (buttons.size()>index) {
                buttons.get(index).click();
                break;
            }
            long left=until-SystemClock.elapsedRealtime();
            if (left<=0) {
                android.graphics.Rect button=WarmupHierarchy.xpath(device,"(//*[@resource-id='feed_post_ufi_reply_button'])["+(index+1)+"]");
                if (button==null || !tapBounds.test(button)) throw new IOException("reply button not found on the post page");
                break;
            }
            SystemClock.sleep(Math.min(left,100));
        }
        SystemClock.sleep(3000);
        if (!idTarget("new_thread_screen_composer",5000,true)) {
            device.pressBack();
            throw new IOException("reply composer not found");
        }
        SystemClock.sleep(1000);
        type(value);
        SystemClock.sleep(2000);
        if (!idTarget("new_thread_screen_post_button",5000,true)) {
            device.pressBack();
            throw new IOException("reply post button not found");
        }
        awaitUpload(120000);
        return "replied";
    }

    private String follow() throws IOException {
        android.graphics.Rect bounds;
        try {
            bounds=WarmupHierarchy.threadsFollow(device,tr("Follow"));
        } catch (org.xmlpull.v1.XmlPullParserException malformed) {
            return "unchanged";
        }
        if (bounds==null || !tapBounds.test(bounds)) return "unchanged";
        SystemClock.sleep(2000);
        return "followed";
    }

    private boolean menuLabel(String attribute, String value, int timeout, boolean tap) throws IOException {
        BySelector selector=attribute.equals("text") ? By.text(value) : By.desc(value);
        return target(selector,attribute,labels(value),timeout,tap,false);
    }

    private boolean target(BySelector selector, String attribute, Pattern expected, int timeout, boolean tap, boolean firstOnly) throws IOException {
        UiObject2 node=device.wait(Until.findObject(selector),timeout);
        if (node!=null) return !tap || click(node);
        try {
            android.graphics.Rect bounds=WarmupHierarchy.lookup(device,attribute,expected,firstOnly);
            return bounds!=null && (!tap || tapBounds.test(bounds));
        } catch (org.xmlpull.v1.XmlPullParserException malformed) {
            if (!tap) return false;
            throw new IOException("I couldn’t read the interface tree",malformed);
        }
    }

    private boolean tapMenuId(String name) throws IOException {
        return idTarget(name,3000,true);
    }

    private String save() throws IOException {
        if (!menuLabel("content-desc",tr("th:More options"),3000,true))
            throw new IOException("post options button not found on the post page");
        SystemClock.sleep(2000);
        if (menuLabel("text",tr("th:Unsave"),2000,false)) {
            closeMenu();
            return "unchanged";
        }
        if (!menuLabel("text",tr("Save"),3000,true)) {
            closeMenu();
            throw new IOException("save row not found in the post menu");
        }
        SystemClock.sleep(2000);
        closeMenu();
        return "saved";
    }

    private String repost() throws IOException {
        if (!tapMenuId("feed_post_ufi_repost_button")) throw new IOException("repost button not found on the post page");
        SystemClock.sleep(2000);
        if (tapMenuId("repost_menu_repost_button")) {
            SystemClock.sleep(2000);
            closeMenu();
            return "reposted";
        }
        closeMenu();
        return "unchanged";
    }

    Object run(String step, String value, boolean alreadyOpen) throws Exception {
        if ("prepare".equals(step)) return prepare(value,alreadyOpen);
        if ("return_feed".equals(step)) return returnFeed();
        if ("dismiss".equals(step)) return closeSheet();
        if ((step.equals("switch") || step.equals("switch_settings")) && !targetPackage.equals(device.getCurrentPackageName()))
            throw new IOException("The active window does not belong to the selected Threads package");
        switch(step) {
            case "for_you": return selectFeed(false);
            case "following": return selectFeed(true);
            case "search": return search(value);
            case "switch": return switchUser(value,false);
            case "switch_settings": return switchUser(value,true);
            case "action_bar":
                String prefix="reply_first".equals(value) ? "(//*[@resource-id='feed_post_ufi_reply_button'])[2]/parent::*" : "";
                return WarmupHierarchy.xpath(device,prefix+"//*[@resource-id='feed_post_ufi_like_button' or @resource-id='feed_post_ufi_unlike_button']")!=null;
            case "open_post": return openPost();
            case "caption": return WarmupHierarchy.threadsCaption(device);
            case "sponsored": return WarmupHierarchy.threadsSponsored(device,tr("Sponsored"));
            case "follow": return follow();
            case "comment": return reply(value,false);
            case "reply_first": return reply(value,true);
            case "like":
                if (idTarget("feed_post_ufi_unlike_button",2000,false)) return "unchanged";
                if (!idTarget("feed_post_ufi_like_button",3000,true)) throw new IOException("like button not found on the post page");
                SystemClock.sleep(1000);
                return "liked";
            case "save": return save();
            case "repost": return repost();
            default: throw new IOException("Threads' unknown move:"+step);
        }
    }
}
