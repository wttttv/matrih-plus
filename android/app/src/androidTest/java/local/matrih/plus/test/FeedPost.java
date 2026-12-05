package local.matrih.plus.test;

import android.content.Context;
import android.graphics.Rect;
import java.util.List;
import org.w3c.dom.Document;
import org.w3c.dom.Element;
import org.w3c.dom.NodeList;
import android.os.SystemClock;
import androidx.test.uiautomator.By;
import androidx.test.uiautomator.UiDevice;
import androidx.test.uiautomator.UiObject2;
import androidx.test.uiautomator.UiObject;
import androidx.test.uiautomator.UiSelector;
import java.io.IOException;
import java.util.regex.Pattern;
import org.json.JSONObject;

final class FeedPost {
    private final UiDevice device;
    private final String pkg;
    interface Host { String query(JSONObject event) throws IOException; }
    private final Host host;
    private boolean reelMode;
    private final PostTyping.User user;
    private final PostTyping.Capability fastInput;

    private final FeedSelectors selectors;

    FeedPost(Context context, UiDevice device, String pkg, String language, PostTyping.User workUser, PostTyping.Capability fastInput, Host host) throws Exception {
        selectors = new FeedSelectors(context, device, pkg, language);
        this.device = device;
        this.pkg = pkg;
        this.user=workUser;
        this.fastInput=fastInput;
        this.host=host;
    }

    private UiObject2 id(String name) {
        return device.findObject(By.res(pkg, name));
    }

    private UiObject2 label(String... choices) {
        StringBuilder pattern = new StringBuilder();
        for (String choice : choices) {
            if (pattern.length() > 0) pattern.append('|');
            pattern.append(Pattern.quote(choice));
        }
        Pattern labels = Pattern.compile(pattern.toString(), Pattern.CASE_INSENSITIVE | Pattern.UNICODE_CASE);
        UiObject2 text = device.findObject(By.pkg(pkg).text(labels));
        return text == null ? device.findObject(By.pkg(pkg).desc(labels)) : text;
    }

    private UiObject2 localizedText(String key) {
        if(reelMode && key.contains("|")){
            return device.findObject(By.text(Pattern.compile(String.join("|",selectors.labels(key)))));
        }
        for (String value : selectors.labels(key)) {
            UiObject2 node = device.findObject(reelMode?By.text(value):By.pkg(pkg).text(value));
            if (node != null) return node;
        }
        return null;
    }

    private UiObject2 localized(String key) {
        return label(selectors.labels(key));
    }

    private boolean tap(UiObject2 node) {
        if (node == null || !node.isEnabled()) return false;
        node.click();
        return true;
    }

    private void checkPackage() throws IOException {
        if (!pkg.equals(device.getCurrentPackageName()))
            throw new IOException("The active window does not belong to the selected Instagram package");
    }

    private boolean uploadMarker(boolean includeProfile) throws Exception {
        NodeList nodes=selectors.snapshot().getElementsByTagName("node");
        for(int i=0;i<nodes.getLength();i++){
            String id=((Element)nodes.item(i)).getAttribute("resource-id");
            if(id.equals(pkg+":id/upload_snackbar_container") || id.equals(pkg+":id/upload_progress_bar_container")
                    || (includeProfile && id.equals(pkg+":id/profile_tab")))return true;
        }
        return false;
    }
    private boolean uploading() throws Exception {
        if(reelMode)return uploadMarker(false);
        return id("upload_snackbar_container") != null || id("upload_progress_bar_container") != null;
    }

    private void storyPermission() {
        Pattern allow=Pattern.compile("^.*:id/permission_allow(_all|_foreground_only|_one_time)?_button$");
        for(int attempt=0;attempt<4;attempt++){
            try {
                NodeList nodes=selectors.snapshot().getElementsByTagName("node");
                Element chosen=null;
                for(int i=0;i<nodes.getLength();i++){
                    Element node=(Element)nodes.item(i);
                    String resource=node.getAttribute("resource-id");
                    if(!allow.matcher(resource).matches())continue;
                    if(!resource.contains("one_time")){chosen=node;break;}
                    if(chosen==null)chosen=node;
                }
                if(chosen==null || !selectors.clickBounds(chosen))return;
                SystemClock.sleep(1000);
            } catch(Exception unreadable){return;}
        }
    }
    private void allowGalleryPermission() {
        UiObject2 permission = device.findObject(By.res("com.android.permissioncontroller", "permission_allow_button"));
        if (permission == null) permission = device.findObject(By.res("com.android.packageinstaller", "permission_allow_button"));
        tap(permission);
    }

    private UiObject2 localizedDescription(String key) {
        for (String value : selectors.labels(key)) {
            UiObject2 node = device.findObject(By.pkg(pkg).desc(value));
            if (node != null) return node;
        }
        return null;
    }

    private boolean chooseDestination() {
        return tap(awaitNode(() -> id("cam_dest_feed"), 5000));
    }

    private boolean tapActionBar(boolean story) throws Exception {
        Pattern buttons = Pattern.compile("^" + Pattern.quote(pkg) + ":id/(action_bar_buttons_container_left|action_bar_left_button)$");
        if (tap(awaitNode(() -> device.findObject(By.res(buttons)), 5000))) return true;
        if (story) {
            Document tree=selectors.snapshot();
            for(String key:new String[]{"story_left_container","story_left_button","story_right_button"}){
                Element node=(Element)selectors.matches(tree,key).item(0);
                if(node!=null && selectors.click(node))return true;
            }
            return false;
        }
        if (tap(id("action_bar_buttons_container_left")) || tap(id("action_bar_left_button"))) return true;
        UiObject2 right = id("action_bar_buttons_container_right");
        if (right != null) {
            for (UiObject2 child : right.getChildren()) {
                if ("android.widget.ImageView".equals(child.getClassName()) && child.isClickable()) return tap(child);
            }
        }
        return false;
    }

    private void openGallery(boolean story,boolean reel) throws Exception {
        if (!story) tap(id("feed_tab"));
        if (awaitNode(() -> id("direct_tab"), 5000) != null) {
            if (!tapActionBar(story)) {
                if (!(reel?exactClick("resource-id",pkg+":id/feed_tab",5000,false):tap(awaitNode(() -> id("feed_tab"), 5000)))) throw new IOException("Home tab not found");
                SystemClock.sleep(2000);
                if (!tapActionBar(story)) throw new IOException("Unable to open the creation of the Instagram panel");
            }
        } else if (!(reel?exactClick("resource-id",pkg+":id/creation_tab",5000,false):tap(awaitNode(() -> id("creation_tab"), 5000)))) {
            throw new IOException("Not found tab of creation of the publication");
        }
        SystemClock.sleep(3000);
        if (story) storyPermission(); else allowGalleryPermission();
        tap(awaitNode(() -> localizedText("Start over|Start new video|OK"), 5000));
        if (reel){
            exactClick("content-desc",selectors.labels("Create new reel")[0],5000,false);
            selectClips();
            return;
        }
        if (story) {
            if (storyLabel("Create new story",true,5000)) {
                storyLabel("Not Now",false,5000);
                return;
            }
            if (!storyId("cam_dest_story",5000)) {
                if (awaitNode(() -> id("cam_dest_quick_snap"),2000)==null) throw new IOException("click cam_dest_story failed");
                storyId("cam_dest_quick_snap",3000);
                SystemClock.sleep(1000);
                if (!storyId("cam_dest_story",5000)) throw new IOException("click cam_dest_story failed");
            }
            if (!storyId("gallery_preview_button",5000) && !storyLabel("Gallery",true,5000)) throw new IOException("click gallery_preview_button failed");
            return;
        }
        boolean created = tap(awaitNode(() -> localizedDescription("Create new post"), 5000));
        if (!created && !chooseDestination()) {
            if (awaitNode(() -> id("cam_dest_quick_snap"), 2000) == null) throw new IOException("Post tab unavailable");
            tap(awaitNode(() -> id("cam_dest_quick_snap"), 3000));
            SystemClock.sleep(1000);
            if (!chooseDestination()) {
                tap(awaitNode(() -> device.findObject(By.res(pkg, "cam_dest_story").text("STORY")), 3000));
                SystemClock.sleep(1000);
                if (!chooseDestination()) throw new IOException("No Post tab found");
            }
        }
    }

    private void advance() throws IOException {
        tap(awaitNode(() -> localizedText("Not now"), 5000));
        if (!tap(awaitNode(() -> localizedText("ig:Next"), 5000)) &&
                !tap(awaitNode(() -> localizedDescription("ig:Next"), 5000)) &&
                !tap(awaitNode(() -> id("media_thumbnail_tray_button"), 5000)))
            throw new IOException("No button found");
        SystemClock.sleep(1000);
    }

    private interface NodeLookup {
        UiObject2 find();
    }

    private UiObject2 awaitNode(NodeLookup lookup, long timeout) {
        long end = SystemClock.elapsedRealtime() + timeout;
        UiObject2 node;
        do {
            node = lookup.find();
            if (node != null) break;
            SystemClock.sleep(150);
        } while (SystemClock.elapsedRealtime() < end);
        return node;
    }

    private boolean editorText(String key,long ms) throws Exception {
        return reelMode?exactClick("text",selectors.labels(key)[0],ms,false):tap(awaitNode(()->localizedText(key),ms));
    }
    private void selectCover() throws Exception {
        if (!editorText("Edit cover",5000)) return;
        SystemClock.sleep(3000);
        UiObject2 frame = awaitNode(() -> {
            UiObject2 strip = id("filmstrip_frames_container");
            if (strip == null) return null;
            List<UiObject2> frames = strip.findObjects(By.clazz("android.widget.ImageView"));
            return frames.size() > 1 ? frames.get(1) : null;
        }, 5000);
        tap(frame);
        SystemClock.sleep(3000);
        editorText("Done",5000);
    }

    private void markAi() throws Exception {
        if(reelMode){editorSwipe(true);SystemClock.sleep(2000);}else gallerySwipe();
        Document screen = selectors.snapshot();
        if (selectors.matches(screen, "ai_checked").getLength() > 0) return;
        NodeList switches = selectors.matches(reelMode?selectors.snapshot():screen, "ai_unchecked");
        if (switches.getLength() > 0 && selectors.click((Element) switches.item(0))) return;
        tap(awaitNode(() -> {
            for (UiObject2 toggle : device.findObjects((reelMode?By.clazz("android.widget.ToggleButton"):By.pkg(pkg).clazz("android.widget.ToggleButton")).checked(false))) {
                for (String text : selectors.labels("Add AI label")) {
                    UiObject2 child=toggle.findObject(By.text(text));
                    if(child!=null)return reelMode?child:toggle;
                }
            }
            return null;
        }, 3000));
    }

    private void dismissSetup() throws Exception {
        if(reelMode){
            boolean warning;
            try { warning=awaitNode(()->device.findObject(By.text(selectors.labels("What happened")[0])),2000)!=null; }
            catch(RuntimeException unavailable){ warning=false; }
            if(warning){
                exactClick("content-desc",selectors.labels("Cancel")[0],3000,false);
                SystemClock.sleep(1000);
            }
            Pattern labels=Pattern.compile(String.join("|",selectors.labels("reel_setup_dialogs")));
            boolean overlay;
            try{overlay=awaitNode(()->device.findObject(By.pkg(pkg).text(labels)),3000)!=null;}
            catch(RuntimeException unavailable){overlay=false;}
            if(overlay || selectors.matches(selectors.snapshot(),"reel_more_options_page").getLength()>0){
                if(!device.pressBack())throw new IOException("Failed to go back");
            }
            return;
        }
        if (localizedText("What happened") != null) tap(localizedText("Cancel"));
        if (localizedText("ig:More options") != null) device.pressBack();
    }

    private void typeCaption(String value) throws IOException {
        sendText("ADB_CLEAR_TEXT", "");
        SystemClock.sleep(100);
        java.util.regex.Matcher parts = Pattern.compile("[^ \n\r\t]+|[ \n\r\t]").matcher(value);
        while (parts.find()) {
            String part = parts.group();
            sendText("ADB_INPUT_TEXT", part);
            if (" ".equals(part)) SystemClock.sleep(java.util.concurrent.ThreadLocalRandom.current().nextInt(200, 500));
            else if (part.matches("[\n\r\t]")) SystemClock.sleep(java.util.concurrent.ThreadLocalRandom.current().nextInt(50, 100));
            else if (parts.end() < value.length()) SystemClock.sleep(150);
        }
    }

    private void sendText(String action, String part) throws IOException {
        String data = android.util.Base64.encodeToString(part.getBytes(java.nio.charset.StandardCharsets.UTF_8), android.util.Base64.NO_WRAP);
        String response = device.executeShellCommand("am broadcast -a " + action + " -p local.matrih.plus" +
                (part.isEmpty() ? "" : " --es text " + data));
        if (!response.contains("result=-1")) throw new IOException("Matrih+ keyboard does not confirm signature");
    }

    private void compose(JSONObject request,boolean reel) throws Exception {
        for (int attempt = 0; attempt < 3; attempt++) {
            try {
                SystemClock.sleep(3000);
                dismissSetup();
                if (reel) editorSwipe(false);
                tap(awaitNode(() -> localizedText("Next|Continue"), 5000));
                SystemClock.sleep(3000);
                editorText("OK",5000);
                dismissSetup();
                UiObject2 title = awaitNode(() -> localizedText("New post|New reel"), 5000);
                if (title != null) break;
                if (attempt == 2) throw new IOException("Couldn't get to the signature");
            } catch (Exception stale) {
                if(!reel && !(stale instanceof androidx.test.uiautomator.StaleObjectException))throw stale;
                checkPackage();
                if (attempt == 2) throw new IOException("Couldn't get to the signature", stale);
            }
        }
        if (request.optBoolean("cover")) selectCover();
        String caption = request.getString("caption").replace("###", "\n");
        if (!caption.isEmpty()) {
            if(reel)exactClick("resource-id",pkg+":id/caption_input_text_view",10000,false);
            else tap(awaitNode(() -> id("caption_input_text_view"), 10000));
            SystemClock.sleep(3000);
            if(reel) PostTyping.enter(device,caption,user,fastInput); else typeCaption(caption);
            SystemClock.sleep(2000);
            device.pressBack();
            if(reel)editorSwipe(true);else gallerySwipe();
            device.executeShellCommand("am broadcast"+(reel?user.option():"")+" -a ADB_INPUT_KEYCODE -p local.matrih.plus --ei code 111");
            if (!editorText("OK",5000)){
                if(reel)exactClick("resource-id",pkg+":id/caption_done_button",3000,false);
                else tap(awaitNode(() -> id("caption_done_button"),3000));
            }
        }
        if (request.optBoolean("ai_label")) markAi();
    }

    private void gallerySwipe() throws Exception {
        if(reelMode){editorSwipe(true,0.4);SystemClock.sleep(2000);return;}
        int x = device.getDisplayWidth() / 2;
        int height = device.getDisplayHeight();
        device.swipe(x, height * 4 / 5, x, height / 3, 30);
        SystemClock.sleep(2000);
    }

    private static final class Selection {
        int marked;
        long number;
        Element firstFree;
    }

    private Selection selection() throws Exception {
        Selection state = new Selection();
        Document screen = selectors.snapshot();
        NodeList marked = selectors.matches(screen, "selected_tiles");
        state.marked = marked.getLength();
        for (int i = 0; i < marked.getLength(); i++) {
            String description = ((Element) marked.item(i)).getAttribute("content-desc");
            if(reelMode){
                String numberText=description.trim();
                for(String prefix:selectors.labels("Selected media number"))if(description.startsWith(prefix)){
                    numberText=description.substring(prefix.length()).replaceFirst("^[\\p{Z}\\s]+","");
                    break;
                }
                java.util.regex.Matcher digits=Pattern.compile("^[0-9]+").matcher(numberText);
                if(digits.find()){
                    java.math.BigInteger value=new java.math.BigInteger(digits.group());
                    if(value.bitLength()<=64)state.number=Math.max(state.number,value.min(java.math.BigInteger.valueOf(Long.MAX_VALUE)).longValue());
                }

            }else{
                java.util.regex.Matcher number=Pattern.compile("[0-9]+").matcher(description);
                if(number.find())state.number=Math.max(state.number,Integer.parseInt(number.group()));
            }
        }
        state.firstFree = (Element) selectors.matches(screen, "available_tiles").item(0);
        if(reelMode)return state;
        int markedCircles = 0;
        for (UiObject2 circle : device.findObjects(By.res(pkg, "gallery_grid_item_selection_circle"))) {
            String value = circle.getText();
            int number = 0;
            if (value != null && value.matches("[0-9]+")) number = Integer.parseInt(value);
            boolean checked = number > 0 || circle.isChecked() || circle.isSelected();
            if (checked) markedCircles++;
            state.number = Math.max(state.number, number);
        }
        state.marked = Math.max(state.marked, markedCircles);
        return state;
    }

    private boolean galleryMode(boolean enabled) throws Exception {
        NodeList nodes;
        try{nodes=selectors.snapshot().getElementsByTagName("node");}
        catch(org.xml.sax.SAXException invalid){return false;}
        for(int i=0;i<nodes.getLength();i++){
            Element node=(Element)nodes.item(i);
            String id=node.getAttribute("resource-id");
            if((enabled && (pkg+":id/gallery_grid_item_selection_circle").equals(id) ||
                (pkg+":id/multi_select_slide_button_alt").equals(id) && "true".equals(node.getAttribute("checkable")) &&
                Boolean.toString(enabled).equals(node.getAttribute("checked"))) &&
                WarmupHierarchy.parseBounds(node.getAttribute("bounds"))!=null)return true;
        }
        return false;
    }
    private String chooseGallery(int target, boolean story) throws Exception {
        if (target <= 0) throw new IOException("No gallery material");
        SystemClock.sleep(10000);
        if (story) storyPermission(); else allowGalleryPermission();
        checkPackage();
        tap(awaitNode(() -> localizedText("Start over|Start new video|OK"), 5000));
        boolean multi=story ? storyId("gallery_menu_multi_select_button",5000) || storyId("multi_select_slide_button_alt",5000) :
            tap(awaitNode(() -> id("gallery_menu_multi_select_button"),5000)) || tap(awaitNode(() -> id("multi_select_slide_button_alt"),5000));
        if (!multi)
            throw new IOException(reelMode?"Multi-select button not found":"No multiple choice button found");
        for (int retry = 0; retry <= 2; retry++) {
            SystemClock.sleep(reelMode?800:500);
            if(reelMode){
                if(galleryMode(true) || !galleryMode(false))break;
                if(retry==2)throw new IOException("Multi-select mode did not turn on");
                storyId("multi_select_slide_button_alt",5000);
            }else{
                UiObject2 alternative=id("multi_select_slide_button_alt");
                if(id("gallery_grid_item_selection_circle")!=null || alternative==null || !alternative.isCheckable() || alternative.isChecked())break;
                if(retry==2)throw new IOException("Multiple choices didn't turn on");
                tap(alternative);
            }
        }
        Selection initial = selection();
        long selected = Math.max(initial.marked, initial.number);
        int idleScrolls = 0, emptyWaits = 0, failedTaps = 0;
        boolean progressed = false;
        while (selected < target) {
            checkPackage();
            Selection before = selection();
            if (before.firstFree == null) {
                if (!progressed) {
                    if (++emptyWaits > 3) throw new IOException("There are no available investments in the gallery");
                    SystemClock.sleep(3000);
                } else {
                    if (++idleScrolls > 10) throw new IOException("Insufficient investments after scrolling the gallery");
                    gallerySwipe();
                }
                continue;
            }
            idleScrolls = 0;
            selectors.click(before.firstFree);
            SystemClock.sleep(500);
            Selection after = selection();
            if (reelMode && after.number>0 ? after.number<=selected : after.number <= selected && after.marked <= before.marked) {
                SystemClock.sleep(1000);
                after = selection();
            }
            if (reelMode && after.number>0 ? after.number>selected : after.number > selected || after.marked > before.marked) {
                selected = reelMode && after.number>0 ? after.number : Math.max(after.number, selected + Math.max(0,after.marked-before.marked));
                progressed = true;
                failedTaps = 0;
            } else {
                if (++failedTaps >= 5) throw new IOException("Unreliable selection of investments in the gallery");
                gallerySwipe();
            }
        }
        long last = selection().number;
        if (selected != target || (last > 0 && last != target))
            throw new IOException("The number of selected investments is different from the task");
        return Long.toString(selected);
    }

    private String crop(String ratio) throws IOException {
        if ("default".equals(ratio)) return "default";
        boolean portrait = "portrait".equals(ratio);
        if (!portrait && !"square".equals(ratio)) throw new IOException("Unknown framing");
        if (!tap(localized("ig:Ratio"))) return "ratio_unavailable";
        SystemClock.sleep(500);
        UiObject2 option = portrait ? localized("ig:Portrait") : localized("ig:Square");
        if (!tap(option)) return "option_unavailable";
        if (!tap(id("bottom_sheet_done_button"))) return "done_unavailable";
        UiObject2 preview = id("quick_edit_compose_view");
        if (preview == null) return "preview_unavailable";
        UiObject2 frame = preview.findObject(By.clazz("android.widget.FrameLayout"));
        if (frame == null) return "preview_unavailable";
        Rect bounds = frame.getVisibleBounds();
        if (bounds.isEmpty()) return "preview_unavailable";
        double aspect = (double) bounds.height() / bounds.width();
        return (portrait ? aspect >= 1.25 && aspect < 1.42 : aspect >= .95 && aspect < 1.05)
            ? "matched" : "preview_mismatch:" + bounds.width() + "x" + bounds.height();
    }

    private boolean reelPage() throws Exception {return selectors.matches(selectors.snapshot(),"trial_page").getLength()>0;}
    private UiObject2 probe(NodeLookup query,long timeout){
        try{return awaitNode(query,timeout);}catch(RuntimeException unavailable){return null;}
    }
    private boolean reelNext(){
        Pattern labels=Pattern.compile(String.join("|",selectors.labels("allNextRegex")));
        UiObject2 text=probe(()->device.findObject(By.text(labels)),1000);
        UiObject2 desc=text==null?probe(()->device.findObject(By.desc(labels)),1000):null;
        if(text==null && desc==null)return false;
        return tap(awaitNode(()->device.findObject(By.text(labels)),3000)) ||
            tap(awaitNode(()->device.findObject(By.desc(labels)),3000));
    }
    private boolean exactClick(String attr,String value,long budget,boolean scoped) throws Exception {
        return exactClick(attr,value,budget,scoped,null);
    }
    private boolean exactClick(String attr,String value,long budget,boolean scoped,String requiredText) throws Exception {
        androidx.test.uiautomator.BySelector query="resource-id".equals(attr)?By.res(value):"content-desc".equals(attr)?By.desc(value):By.text(value);
        if(scoped)query.pkg(pkg);
        if(requiredText!=null)query.text(requiredText);
        try{if(tap(awaitNode(()->device.findObject(query),budget)))return true;}
        catch(RuntimeException unavailable){android.util.Log.d("MatrihReel","Trying XML after native click",unavailable);}
        NodeList nodes;
        try{nodes=selectors.snapshot().getElementsByTagName("node");}
        catch(org.xml.sax.SAXException | IOException | RuntimeException unavailable){return false;}
        for(int i=0;i<nodes.getLength();i++){
            Element node=(Element)nodes.item(i);
            if(!value.equals(node.getAttribute(attr)) || (requiredText!=null && !requiredText.equals(node.getAttribute("text"))))continue;
            Rect rect=WarmupHierarchy.parseBounds(node.getAttribute("bounds"));
            if(rect!=null)return selectors.clickXPath(rect);
        }
        return false;
    }
    static boolean submit(Host host, UiObject2 button) throws Exception {
        return submit(host,button,"publication_permit");
    }
    static boolean submit(Host host, UiObject2 button,String event) throws Exception {
        if (button == null || !button.isEnabled()) return false;
        if (!"permit".equals(host.query(new JSONObject().put("event",event))))
            throw new IOException("Permission to send was not obtained");
        button.click();
        return true;
    }

    private void confirmSubmission(UiObject2 button) throws Exception {
        if (!button.isEnabled() || !"permit".equals(host.query(new JSONObject().put("event","publication_confirmation"))))
            throw new IOException("Delivery unconfirmed");
        button.click();
    }

    private UiObject2 confirmationButton(String label) {
        UiObject2 button = id("igds_alert_dialog_primary_button");
        if (button == null || !java.util.Arrays.asList(selectors.labels(label)).contains(button.getText())) return null;
        return button;
    }

    private UiObject2 shareButton() {
        UiObject2 button = localized("ig:Share");
        return button != null ? button : id("share_button");
    }

    private boolean hasShareButton(boolean enabled) throws Exception {
        NodeList nodes=selectors.snapshot().getElementsByTagName("node");
        for(int i=0;i<nodes.getLength();i++){
            Element node=(Element)nodes.item(i);
            if((pkg+":id/share_button").equals(node.getAttribute("resource-id")) &&
               (!enabled || "true".equals(node.getAttribute("enabled"))))return true;
        }
        return false;
    }
    private boolean uploadReady() throws Exception {
        if(reelMode){
            long deadline=SystemClock.elapsedRealtime()+45000;
            while(true){
                try{
                    if(hasShareButton(true) || !hasShareButton(false))return true;
                }catch(Exception unavailable){return true;}
                if(SystemClock.elapsedRealtime()>=deadline){
                    if(uploading())return false;
                    throw new IOException("The Share button is not available");
                }
                SystemClock.sleep(1000);
                checkPackage();
            }
        }
        try {
            UiObject2 button = id("share_button");
            long deadline = SystemClock.elapsedRealtime() + 45000;
            while (button != null && !button.isEnabled()) {
                if (SystemClock.elapsedRealtime() >= deadline) {
                    if (uploading()) return false;
                    throw new IOException("The Share button is not available");
                }
                SystemClock.sleep(1000);
                checkPackage();
                button = id("share_button");
            }
        } catch (RuntimeException stale) {
            android.util.Log.w("MatrihFeed", "The screen changed while checking whether Share was ready", stale);
        }
        return true;
    }
    private String share(Boolean trial) throws Exception {
        if (trial != null) {
            if (!reelPage()) storyNext();
            verifyTrial(trial);
        }
        if (!uploadReady()) throw new IOException("The editor is already showing the download");
        UiObject2 button = awaitNode(this::shareButton,5000);
        if (button == null && (trial == null ? tap(localized("ig:Next")) : reelNext())) {
            SystemClock.sleep(1000);
            button = awaitNode(this::shareButton,5000);
        }
        boolean hadDialog = confirmationButton("ig:Share") != null;
        if (!submit(host,button)) throw new IOException("Final Share button click failed");
        for (int poll=0; poll<5; poll++) {
            SystemClock.sleep(2000);
            checkPackage();
            if (uploading() || id("profile_tab")!=null) return "upload_started";
            UiObject2 dialog=confirmationButton("ig:Share");
            if (!hadDialog && dialog!=null) {
                hadDialog=true;
                confirmSubmission(dialog);
            }
        }
        throw new IOException("Sending not confirmed by editor");
    }

    private void require(NodeLookup lookup, long timeout, String error) throws IOException {
        if (!tap(awaitNode(lookup, timeout))) throw new IOException(error);
    }

    private boolean xmlAttribute(String attribute,String... values) throws Exception {
        NodeList nodes=selectors.snapshot().getElementsByTagName("node");
        for (int i=0;i<nodes.getLength();i++) {
            Element node=(Element)nodes.item(i);
            if (!pkg.equals(node.getAttribute("package"))) continue;
            for (String value:values) {
                if (value.equals(node.getAttribute(attribute))) return selectors.click(node);
            }
        }
        return false;
    }
    private boolean storyId(String name,long budget) throws Exception {
        if(reelMode)return exactClick("resource-id",pkg+":id/"+name,budget,false);
        return tap(awaitNode(() -> id(name),budget)) || xmlAttribute("resource-id",pkg+":id/"+name);
    }
    private boolean storyLabel(String key,boolean desc,long budget) throws Exception {
        if(reelMode && selectors.labels(key).length==1)return exactClick(desc?"content-desc":"text",selectors.labels(key)[0],budget,false);
        if (tap(awaitNode(() -> desc?localizedDescription(key):localizedText(key),budget))) return true;
        return xmlAttribute(desc?"content-desc":"text",selectors.labels(key));
    }
    private String soundStart(String sound) throws Exception {
        if (!storyId("search_tab",5000)) throw new IOException("click search failed");
        if (!storyId("action_bar_search_edit_text",5000)) throw new IOException("click search edit failed");
        PostTyping.enter(device,sound,user,fastInput);
        device.executeShellCommand("am broadcast"+user.option()+" -a ADB_EDITOR_CODE -p local.matrih.plus --ei code 62");
        SystemClock.sleep(5000);
        return storyLabel("Audio",false,5000)?"opened":"ocr:"+selectors.labels("Audio")[0];
    }
    private void soundGallery(int count) throws Exception {
        SystemClock.sleep(5000);
        if (!storyId("track_container",5000)) throw new IOException("click "+pkg+":id/track_container failed");
        SystemClock.sleep(5000);
        if (!storyId("use_in_camera_header_button",5000)) throw new IOException("click "+pkg+":id/use_in_camera_header_button failed");
        SystemClock.sleep(5000);
        selectClips();
        if(!storyId("dial_ar_effect_picker_left_side_button_container",5000)) throw new IOException("click "+pkg+":id/dial_ar_effect_picker_left_side_button_container failed");
        chooseGallery(count,true);
        if (!storyNext()) throw new IOException("click Next button failed");
    }

    private void selectClips() throws Exception {
        if (!storyId("cam_dest_clips",5000)) {
            if (awaitNode(() -> id("cam_dest_quick_snap"),2000)==null) throw new IOException("click cam_dest_clips failed");
            storyId("cam_dest_quick_snap",3000);
            SystemClock.sleep(1000);
            if (!storyId("cam_dest_clips",5000)) {
                for(String label:selectors.labels("STORY")) {
                    if(reelMode ? exactClick("resource-id",pkg+":id/cam_dest_story",3000,false,label):
                        tap(awaitNode(() -> device.findObject(By.res(pkg,"cam_dest_story").text(label)),3000)))break;
                }
                SystemClock.sleep(1000);
                if (!storyId("cam_dest_clips",5000)) throw new IOException("click cam_dest_clips failed after INSTANT/STORY scroll");
            }
        }
    }

    private boolean chooserReels() throws Exception {
        String[] labels=selectors.labels("Reels");
        try{if (tap(awaitNode(() -> {
            for (String reels:labels) {
                UiObject2 row=device.findObject(By.res(Pattern.compile("^android:id/text[12]$")).text(reels));
                if(row!=null) return row;
            }
            return null;
        },3000))) return true;}catch(RuntimeException stale){if(!reelMode)throw stale;}
        NodeList nodes;
        try{nodes=selectors.snapshot().getElementsByTagName("node");}
        catch(org.xml.sax.SAXException | IOException | RuntimeException malformed){if(reelMode)return false;throw malformed;}
        for (String id:new String[]{"android:id/text2","android:id/text1"}) {
            for(int i=0;i<nodes.getLength();i++){
                Element row=(Element)nodes.item(i);
                if(id.equals(row.getAttribute("resource-id")) && java.util.Arrays.asList(labels).contains(row.getAttribute("text"))) {
                    if(reelMode){
                        Rect bounds=WarmupHierarchy.parseBounds(row.getAttribute("bounds"));
                        if(bounds!=null)return selectors.clickXPath(bounds);
                        continue;
                    }
                    String owner=row.getAttribute("package");
                    if(owner.equals(device.getCurrentPackageName()))return selectors.click(row,owner);
                }
            }
        }
        return false;
    }

    private boolean storyNext() throws Exception {
        if(reelMode){
            String next=selectors.labels("ig:Next")[0];
            return exactClick("text",next,5000,false) || exactClick("content-desc",next,5000,false) || exactClick("resource-id",pkg+":id/media_thumbnail_tray_button",5000,false);
        }
        return storyLabel("ig:Next",false,5000) || storyLabel("ig:Next",true,5000) || storyId("media_thumbnail_tray_button",5000);
    }
    private void storyGallery(int count) throws Exception {
        if (count == 1) {
            SystemClock.sleep(10000);
            storyLabel("Start over|Start new video",false,5000);
            storyLabel("OK",false,5000);
            if (!storyId("gallery_grid_item_thumbnail",5000)) throw new IOException("Failed to click first gallery thumbnail for single story");
        } else {
            chooseGallery(count,true);
            storyLabel("Not now",false,5000);
            if (!storyNext()) throw new IOException("No button found");
            if (!storyId("gallery_grid_format_layout",5000)) throw new IOException("click " + pkg + ":id/gallery_grid_format_layout failed");
            SystemClock.sleep(5000);
        }
    }

    private String storyCompose(JSONObject args) throws Exception {
        SystemClock.sleep(5000);
        for (int i=1; i<=3 && storyLabel("OK",false,5000); i++) SystemClock.sleep(i*1000L);
        Pattern captions=Pattern.compile("^"+Pattern.quote(pkg)+":id/(add_caption_textview|add_text_button)$");
        if (!tap(awaitNode(() -> device.findObject(By.res(captions)),5000))) {
            Document snapshot=selectors.snapshot();
            boolean clicked=false;
            for (String key:new String[]{"story_caption_primary","story_caption_alt"}) {
                Element node=(Element)selectors.matches(snapshot,key).item(0);
                if (node!=null && selectors.click(node)) {clicked=true;break;}
            }
            if (!clicked) throw new IOException("Failed to click Add a caption button");
        }
        SystemClock.sleep(3000);
        PostTyping.enter(device,args.getString("caption"),user,fastInput);
        SystemClock.sleep(2000);
        device.executeShellCommand("am broadcast"+user.option()+" -a ADB_EDITOR_CODE -p local.matrih.plus --ei code 62");
        String url=args.getString("url");
        if (url.isEmpty()) return "composed";
        if (!storyLabel("Stickers",true,3000)) {
            UiSelector view=new UiSelector().className("android.view.View");
            UiSelector tree=new UiSelector().resourceId(pkg+":id/post_capture_compose_view")
                .childSelector(view.childSelector(view.childSelector(view.childSelector(new UiSelector().index(1)))));
            UiObject button=device.findObject(tree);
            if (!button.waitForExists(5000) || !button.click()) throw new IOException("Failed to click sticker picker button");
        }
        SystemClock.sleep(3000);
        if (!tap(awaitNode(() -> device.findObject(By.pkg(pkg).clazz("android.widget.EditText")),5000)) && !xmlAttribute("class","android.widget.EditText")) throw new IOException("Failed to click sticker search box");
        PostTyping.enter(device,"link",user,fastInput);
        if (!storyLabel("Link Sticker|Link sticker",true,5000)) throw new IOException("Failed to click Link Sticker item");
        SystemClock.sleep(3000);
        PostTyping.enter(device,url,user,fastInput);
        String text=args.getString("link_text");
        if (!text.isEmpty()) {
            if (!storyLabel("Customize sticker text",false,5000))
                return "ocr:"+selectors.labels("Customize sticker text")[0];
            enterStickerText(text);
        }
        storyDone();
        return "composed";
    }
    private void enterStickerText(String text) throws Exception {
        SystemClock.sleep(3000);
        PostTyping.enter(device,text,user,fastInput);
    }
    private void storyDone() throws IOException {
        Pattern done=Pattern.compile("^"+Pattern.quote(pkg)+":id/link_sticker_list_done(_icon)?_button$");
        require(() -> device.findObject(By.res(done).enabled(true)),5000,"Done button is not enabled after entering the link URL. Please check the URL.");
    }

    private void editorSwipe(boolean up) throws Exception { editorSwipe(up,0.6); }
    private void editorSwipe(boolean up,double fraction) throws Exception {
        int width=1080,height=1920;
        try{width=device.getDisplayWidth();height=device.getDisplayHeight();}catch(RuntimeException unavailable){width=1080;height=1920;}
        JSONObject response=new JSONObject(host.query(new JSONObject().put("event","reel_editor_swipe")
                .put("width",width).put("height",height).put("ratio",fraction).put("down",!up)));
        org.json.JSONArray path=response.getJSONArray("points");
        android.graphics.Point[] points=new android.graphics.Point[path.length()];
        for(int i=0;i<points.length;i++){
            org.json.JSONArray xy=path.getJSONArray(i);
            points[i]=new android.graphics.Point(xy.getInt(0),xy.getInt(1));
        }
        int steps=response.getInt("steps");
        try { device.swipe(points,steps); }
        catch(RuntimeException unavailable){
            android.graphics.Point start=points[0],end=points[points.length-1];
            device.executeShellCommand("input swipe "+start.x+" "+start.y+" "+end.x+" "+end.y+" "+Math.min(1000,Math.max(200,steps*20)));
        }
        SystemClock.sleep(response.getLong("pause_ms"));
    }

    private void reelSwipe(boolean up,double fraction) throws IOException {
        int width=1080,height=1920;
        try{ width=device.getDisplayWidth();height=device.getDisplayHeight(); }
        catch(RuntimeException unavailable){width=1080;height=1920;}
        int x=width/2;
        float start=up?0.75f:0.28f-0.03f;
        float end=up?Math.max(0.18f,start-(float)fraction):Math.min(0.82f,start+(float)fraction);
        int y0=(int)(height*start),y1=(int)(height*end);
        try{device.swipe(x,y0,x,y1,20);}
        catch(RuntimeException unavailable){device.executeShellCommand("input swipe "+x+" "+y0+" "+x+" "+y1+" 400");}
    }
    private String schedule(ReelCalendar date,boolean trial) throws Exception {
        SystemClock.sleep(3000);
        date.configure();
        if(!storyId("bb_primary_action_container",5000))throw new IOException("Failed to click Done in date picker");
        SystemClock.sleep(3000);
        device.pressBack();
        verifyTrial(trial);
        boolean hadDialog=confirmationButton("Schedule")!=null;
        if(!submit(host,awaitNode(()->id("share_button"),5000)))throw new IOException("Failed to click Schedule button");
        // Only a distinct confirmation dialog can authorize a second-stage action.
        UiObject2 dialog = hadDialog ? null : awaitNode(()->confirmationButton("Schedule"),5000);
        if (dialog != null) confirmSubmission(dialog);
        for (int poll=0;poll<5;poll++) {
            checkPackage();
            if (confirmationButton("Schedule")==null && id("share_button")==null && (uploading() || id("profile_tab")!=null))
                return "schedule_submitted";
            SystemClock.sleep(1000);
        }
        throw new IOException("Planning for publication not confirmed");
    }
    private boolean tapTrial(Document tree,Element control){
        Rect row=FeedSelectors.bounds(control);
        if(row==null)return false;
        String description=control.getAttribute("content-desc");
        boolean named=false;
        for(String key:new String[]{"Trial","Trial reel"}){
            if(java.util.Arrays.asList(selectors.labels(key)).contains(description))named=true;
        }
        if(named && "android.view.View".equals(control.getAttribute("class"))){
            Element last=null;
            for(org.w3c.dom.Node n=control.getFirstChild();n!=null;n=n.getNextSibling())if(n instanceof Element)last=(Element)n;
            if(last!=null && "android.view.View".equals(last.getAttribute("class"))
                && last.getAttribute("text").isEmpty() && last.getAttribute("content-desc").isEmpty()
                && "false".equals(last.getAttribute("checkable")) && "false".equals(last.getAttribute("clickable"))){
                Rect child=FeedSelectors.bounds(last);
                if(child!=null && !child.isEmpty() && child.left>=row.left+row.width()/2 && row.contains(child))row=child;
            }
        }
        NodeList nodes=tree.getElementsByTagName("node");
        for(int i=0;i<nodes.getLength();i++){
            Element n=(Element)nodes.item(i);
            if(!(pkg+":id/scroll_view").equals(n.getAttribute("resource-id")))continue;
            Rect visible=FeedSelectors.bounds(n);
            return visible!=null && row.intersect(visible) && device.click((row.left+row.right)/2,(row.top+row.bottom)/2);
        }
        return false;
    }
    private Document trialPageSnapshot() throws Exception {
        for(int poll=0;poll<3;poll++){
            Document tree=selectors.snapshot();
            if(selectors.matches(tree,"trial_page").getLength()>0)return tree;
            if(poll<2)SystemClock.sleep(1000);
        }
        throw new IOException("Could not check the Trial reel setting on the share page; the reel was not shared");
    }
    private void verifyTrial(boolean requested) throws Exception {
        boolean seen=false;
        for(int scan=0;scan<=5;scan++){
            Document screen=trialPageSnapshot();
            NodeList wanted=selectors.matches(screen,requested?"trial_on":"trial_off");
            NodeList other=selectors.matches(screen,requested?"trial_off":"trial_on");
            if(wanted.getLength()+other.getLength()>1)throw new IOException("Ambiguous Trial switch");
            if(wanted.getLength()==1)return;
            if(other.getLength()==1){
                seen=true;
                if(tapTrial(screen,(Element)other.item(0))){
                    SystemClock.sleep(2000);
                    if(requested)for(int dialog=0;dialog<3;dialog++){
                        boolean handled=false;
                        for(String key:new String[]{"primary","close"}){
                            Element button=(Element)selectors.matches(selectors.snapshot(),key).item(0);
                            if(button!=null && selectors.click(button)){
                                handled=true;
                                SystemClock.sleep(1000);
                            }
                        }
                        if(!handled)break;
                    }
                    for(int poll=0;poll<3;poll++){
                        screen=trialPageSnapshot();
                        wanted=selectors.matches(screen,requested?"trial_on":"trial_off");
                        other=selectors.matches(screen,requested?"trial_off":"trial_on");
                        if(wanted.getLength()+other.getLength()>1)throw new IOException("Ambiguous Trial switch");
                        if(wanted.getLength()==1)return;
                        if(poll<2)SystemClock.sleep(1000);
                    }
                    throw new IOException("Failed to verify Trial switch");
                }
            }
            if(scan<5){reelSwipe(scan>=2,scan>=2?0.40:0.45);SystemClock.sleep(1000);}
        }
        if(requested || seen)throw new IOException("Trial switch unavailable");
    }

    String run(JSONObject request) throws Exception {
        reelMode=request.getString("step").startsWith("reel_") || request.optBoolean("reel");
        if (!"gallery".equals(request.getString("step")) && !"reel_gallery".equals(request.getString("step")) && !"story_gallery".equals(request.getString("step")) && !"story_shared_next".equals(request.getString("step"))) checkPackage();
        switch (request.getString("step")) {
            case "reel_open": openGallery(true,true);return "opened";
            case "reel_gallery":
                chooseGallery(request.getInt("count"),true);
                storyLabel("Not now",false,5000);
                if(!storyNext())throw new IOException("click media_thumbnail_tray_button failed");
                return "selected";
            case "reel_setup":
                SystemClock.sleep(5000);
                for(int i=1;i<=3 && storyLabel("OK",false,5000);i++)SystemClock.sleep(1000L*i);
                return "ready";
            case "reel_compose": compose(request,true);return "composed";
            case "reel_share":return share(request.getBoolean("trial"));
            case "reel_schedule":
                verifyTrial(request.getBoolean("trial"));
                ReelCalendar date= new ReelCalendar(device,pkg,selectors,request.getString("date"),host);
                for(int i=0;i<2;i++){editorSwipe(true);SystemClock.sleep(1000);}
                if(!storyLabel("ig:More options",false,5000))return "ocr:"+selectors.labels("ig:More options")[0];
                return schedule(date,request.getBoolean("trial"));
            case "reel_schedule_controls":
                if(!device.click(request.getInt("x"),request.getInt("y")))throw new IOException("Failed to click More options");
                return schedule(new ReelCalendar(device,pkg,selectors,request.getString("date"),host),request.getBoolean("trial"));
            case "story_shared_next":
                if (chooserReels()) {
                    if(reelMode)exactClick("text",selectors.labels("Always")[0],3000,false);
                    else tap(awaitNode(() -> {
                        for(String always:selectors.labels("Always")){
                            UiObject2 button=device.findObject(By.text(always));
                            if(button!=null)return button;
                        }
                        return null;
                    },3000));
                }
                if (!storyNext()) return "retry";
                storyLabel("OK",false,3000);
                return "opened";
            case "story_sound_start":return soundStart(request.getString("sound"));
            case "story_sound_gallery":soundGallery(request.getInt("count"));return "selected";
            case "story_ocr_audio":
                if(!device.click(request.getInt("x"),request.getInt("y")))throw new IOException("click Audio failed");
                return "opened";
            case "story_open": openGallery(true,false); return "opened";
            case "story_gallery": storyGallery(request.getInt("count")); return "selected";
            case "story_compose": return storyCompose(request);
            case "story_ocr_customize":
                if (!device.click(request.getInt("x"),request.getInt("y"))) throw new IOException("Failed to click Customize sticker text button");
                enterStickerText(request.getString("link_text"));
                storyDone();
                return "composed";
            case "story_share":
                SystemClock.sleep(5000);
                if (!submit(host,awaitNode(()->localizedText("Your story"),12000))) throw new IOException("Failed to click Your story button");
                return "tapped";
            case "story_profile": return Boolean.toString(storyId("profile_tab",5000));
            case "open": openGallery(false,false); return "opened";
            case "next": advance(); return "advanced";
            case "compose": compose(request,false); return "composed";
            case "gallery": return chooseGallery(request.getInt("count"),false);
            case "ratio": return crop(request.getString("ratio"));
            case "share": return share(null);
            default: throw new IOException("Unknown step of publication");
        }
    }
}
