package local.matrih.plus.test;

import android.app.UiAutomation;
import android.graphics.Rect;
import android.os.Bundle;
import android.os.SystemClock;
import android.view.accessibility.AccessibilityNodeInfo;
import androidx.test.uiautomator.UiDevice;
import java.io.IOException;
import java.util.ArrayList;
import java.util.Collections;
import java.util.HashSet;
import java.util.List;
import java.util.Locale;
import java.util.Objects;
import java.util.Set;
import java.util.function.Predicate;
import java.nio.charset.StandardCharsets;
import java.util.regex.Matcher;
import java.util.regex.Pattern;
import org.json.JSONArray;
import org.json.JSONException;
import org.json.JSONObject;

final class AutoReplyPhone {
    interface Tap { boolean tap(Rect bounds); }
    private static final Pattern HANDLE = Pattern.compile("[A-Za-z0-9._]{1,64}");
    private static final Pattern MENTION = Pattern.compile("(?<![\\w.])@([A-Za-z0-9._]{1,64})(?![\\w.])");
    private static final Pattern COMMENT = Pattern.compile(
        "^\\s*@?([A-Za-z0-9._]{1,64})[ \\u00a0]+(?:commented(?: on your (?:post|thread|reel))?|replied to your comment(?: on [^:]+)?):\\s*(.+)$",
        Pattern.CASE_INSENSITIVE | Pattern.DOTALL);
    private static final Pattern UNREAD = Pattern.compile("(?i)\\bunread\\b|\\bnew (?:message|request)\\b");
    private static final int MAX_SCAN_BYTES = 12000;

    private final UiDevice device;
    private final UiAutomation ui;
    private final String pkg;
    private final String platform;
    private final boolean threads;
    private final Tap tapper;
    private final Set<String> consumed = new HashSet<>();
    private Prepared prepared;
    private JSONObject lastSentComment;
    private String owner;

    AutoReplyPhone(UiDevice device, UiAutomation ui, String pkg, String platform, Tap tapper) {
        this.device = device;
        this.ui = ui;
        this.pkg = pkg;
        this.platform = platform;
        this.threads = "threads".equals(platform);
        this.tapper = tapper;
    }

    String platform() { return platform; }

    Object run(String step, JSONObject data) throws Exception {
        switch (step) {
            case "owner":
                owner = readOwner();
                return owner;
            case "scan":
                requireOwner();
                return scan(data.getString("channel"), data.getJSONObject("options"));
            case "prepare_send":
                requireOwner();
                return prepare(data);
            case "commit_send":
                requireOwner();
                return commit(data);
            case "like_comment":
                requireOwner();
                return likeComment(data.getJSONObject("target"));
            default:
                throw new IOException("Unknown auto-reply action");
        }
    }

    private void requireOwner() throws IOException {
        if (owner == null) throw new IOException("Auto-reply account not identified");
    }

    private AccessibilityNodeInfo root() {
        AccessibilityNodeInfo root = ui.getRootInActiveWindow();
        return root != null && pkg.contentEquals(safe(root.getPackageName())) ? root : null;
    }

    private static String safe(CharSequence value) { return value == null ? "" : value.toString(); }
    private static String id(AccessibilityNodeInfo node) {
        String raw = safe(node.getViewIdResourceName());
        int delimiter = raw.indexOf(":id/");
        return delimiter < 0 ? raw : raw.substring(delimiter + 4);
    }

    private static String text(AccessibilityNodeInfo node) { return safe(node.getText()); }
    private static String desc(AccessibilityNodeInfo node) { return safe(node.getContentDescription()); }

    private static boolean is(AccessibilityNodeInfo node, String... ids) {
        for (String name : ids) if (name.equals(id(node))) return true;
        return false;
    }

    private static boolean label(AccessibilityNodeInfo node, String... values) {
        for (String value : values) if (value.equalsIgnoreCase(text(node)) || value.equalsIgnoreCase(desc(node))) return true;
        return false;
    }

    private static List<AccessibilityNodeInfo> find(AccessibilityNodeInfo root, Predicate<AccessibilityNodeInfo> filter) {
        if (root == null) return Collections.emptyList();
        List<AccessibilityNodeInfo> result = new ArrayList<>();
        collect(root, filter, result, 0);
        return result;
    }

    private static void collect(AccessibilityNodeInfo node, Predicate<AccessibilityNodeInfo> filter,
                                List<AccessibilityNodeInfo> result, int depth) {
        if (node == null || !node.isVisibleToUser() || depth > 45) return;
        if (filter.test(node)) result.add(node);
        for (int i = 0; i < node.getChildCount(); i++) collect(node.getChild(i), filter, result, depth + 1);
    }

    private static AccessibilityNodeInfo unique(AccessibilityNodeInfo root, Predicate<AccessibilityNodeInfo> filter) {
        List<AccessibilityNodeInfo> hits = find(root, filter);
        return hits.size() == 1 ? hits.get(0) : null;
    }

    private static String handle(String value) {
        String candidate = value.trim().replaceFirst("^@", "");
        return HANDLE.matcher(candidate).matches() ? candidate.toLowerCase(Locale.ROOT) : null;
    }

    private static String explicitHandle(AccessibilityNodeInfo node) {
        for (String field : new String[]{text(node), desc(node)}) {
            if (field.trim().startsWith("@")) {
                String value = handle(field);
                if (value != null) return value;
            }
            Matcher mention = MENTION.matcher(field);
            if (mention.find()) {
                String value = handle(mention.group(1));
                if (!mention.find()) return value;
            }
        }
        return null;
    }

    private static String account(AccessibilityNodeInfo subtree, String... trustedIds) {
        Set<String> names = new HashSet<>();
        for (AccessibilityNodeInfo node : find(subtree, n -> !text(n).isEmpty() || !desc(n).isEmpty())) {
            String candidate = explicitHandle(node);
            if (candidate == null && is(node, trustedIds)) candidate = handle(text(node));
            if (candidate != null) names.add(candidate);
        }
        return names.size() == 1 ? names.iterator().next() : null;
    }

    private static Rect rect(AccessibilityNodeInfo node) {
        Rect bounds = new Rect();
        node.getBoundsInScreen(bounds);
        return bounds;
    }

    private boolean click(AccessibilityNodeInfo node) {
        if (node == null || !node.isEnabled()) return false;
        Rect bounds = rect(node);
        return !bounds.isEmpty() && tapper.tap(bounds);
    }

    private boolean clickAncestor(AccessibilityNodeInfo node) {
        AccessibilityNodeInfo candidate = node;
        for (int level = 0; candidate != null && level < 4; level++, candidate = candidate.getParent()) {
            if (candidate.isClickable() && candidate.isEnabled()) return click(candidate);
        }
        return false;
    }

    private AccessibilityNodeInfo waitFor(Predicate<AccessibilityNodeInfo> match, long timeout) {
        long end = SystemClock.uptimeMillis() + timeout;
        do {
            AccessibilityNodeInfo current = root();
            if (current != null && match.test(current)) return current;
            if (SystemClock.uptimeMillis() >= end) break;
            SystemClock.sleep(180);
        } while (true);
        return null;
    }

    private static boolean visible(AccessibilityNodeInfo root, Predicate<AccessibilityNodeInfo> match) {
        return !find(root, match).isEmpty();
    }

    private boolean navigate(String... ids) {
        for (int i = 0; i < 5; i++) {
            AccessibilityNodeInfo root = root();
            if (root == null) return false;
            AccessibilityNodeInfo button = unique(root, node -> is(node, ids));
            if (button != null) return click(button);
            device.pressBack();
            SystemClock.sleep(300);
        }
        return false;
    }

    private String readOwner() throws IOException {
        prepared = null;
        lastSentComment = null;
        if (!threads && dmInbox("inbox")) {
            AccessibilityNodeInfo title = unique(root(),n -> is(n,"igds_action_bar_title"));
            if (title != null) {
                String candidate = handle(text(title));
                if (candidate != null && !label(title,"Messages","Inbox","Requests")) return candidate;
            }
        }
        if (!navigate(threads ? "barcelona_tab_profile" : "profile_tab")) throw new IOException("Could not open the account profile");
        String[] editIds = threads ? new String[]{"profile_screen_edit_profile_button"}
            : new String[]{"profile_header_edit_profile", "edit_profile_button"};
        AccessibilityNodeInfo screen = waitFor(root -> visible(root, node -> is(node, editIds) || label(node, "Edit profile")), 6500);
        if (screen == null) throw new IOException("Could not identify the signed-in profile");
        List<AccessibilityNodeInfo> titles = find(screen, node -> threads ?
            is(node, "profile_screen_username", "profile_header_username", "profile_username") :
            is(node, "action_bar_title", "action_bar_title_chevron", "profile_header_username"));
        Set<String> names = new HashSet<>();
        for (AccessibilityNodeInfo title : titles) {
            String candidate = explicitHandle(title);
            if (candidate == null) candidate = handle(text(title));
            if (candidate != null) names.add(candidate);
        }
        if (threads && names.size() != 1) {
            String username = threadsEditorUsername(screen);
            if (username != null) names.add(username);
        }
        if (names.size() != 1) {
            AccessibilityNodeInfo edit = unique(screen, node -> is(node, editIds) || label(node, "Edit profile"));
            if (click(edit)) {
                AccessibilityNodeInfo editor = waitFor(r -> visible(r, n -> is(n, "Username", "username", "profile_editor_username")), 4000);
                if (threads) {
                    String username = threadsEditorUsername(editor);
                    if (username != null) names.add(username);
                }
                List<AccessibilityNodeInfo> fields = find(editor, n -> is(n, "username", "profile_editor_username"));
                for (AccessibilityNodeInfo field : fields) {
                    String candidate = account(field, "username", "profile_editor_username");
                    if (candidate != null) names.add(candidate);
                    for (AccessibilityNodeInfo input : find(field, n -> safe(n.getClassName()).equals("android.widget.EditText"))) {
                        candidate = handle(text(input));
                        if (candidate != null) names.add(candidate);
                    }
                }
                device.pressBack();
            }
        }
        if (names.size() != 1) throw new IOException("Could not read the signed-in account");
        return names.iterator().next();
    }

    private String threadsEditorUsername(AccessibilityNodeInfo screen) {
        AccessibilityNodeInfo username = unique(screen,n -> is(n,"Username"));
        for (AccessibilityNodeInfo field : find(username,n -> is(n,"ig_text"))) {
            String candidate = handle(text(field));
            if (candidate != null) return candidate;
        }
        return null;
    }

    private boolean dmInbox(String folder) {
        if (!navigate(threads ? "barcelona_tab_messaging" : "direct_tab")) return false;
        AccessibilityNodeInfo root = waitFor(this::isInbox, 5000);
        if (root == null) return false;
        if ("inbox".equals(folder)) return true;
        AccessibilityNodeInfo requests = unique(root, node -> is(node,"messaging_requests_button","direct_inbox_requests_button") ||
            label(node, "Requests", "Message requests"));
        if (!clickAncestor(requests)) {
            AccessibilityNodeInfo filter = unique(root, n -> is(n,"messaging_inbox_filter_button") || label(n,"Filter"));
            if (!click(filter)) return false;
            AccessibilityNodeInfo menu = waitFor(r -> visible(r, n -> label(n,"Requests","Message requests")), 1800);
            if (!clickAncestor(unique(menu,r -> label(r,"Requests","Message requests")))) return false;
        }
        root = waitFor(r -> header(r, "Requests", "Message requests", "Spam") ||
            visible(r, n -> is(n,"messaging_requests_screen","direct_requests_recycler_view")), 3500);
        if (root == null) return false;
        if (!"filtered".equals(folder)) return true;
        AccessibilityNodeInfo hidden = unique(root, n -> threads
            ? label(n,"Hidden","Hidden requests","Filtered","Filtered requests") || is(n,"messaging_hidden_requests_button")
            : is(n,"row_title") && label(n,"Spam"));
        return clickAncestor(hidden) && waitFor(
            r -> header(r,"Hidden","Hidden requests","Filtered","Filtered requests","Spam") ||
                visible(r, n -> is(n,"messaging_hidden_requests_screen","direct_inbox_spam_list")), 3500) != null;
    }

    private boolean isInbox(AccessibilityNodeInfo root) {
        return visible(root, node -> is(node, "messaging_thread_row","messaging_inbox_filter_button",
            "direct_inbox_action_bar","direct_inbox_action_bar_header_title","direct_inbox_recycler_view",
            "messaging_inbox_screen","direct_inbox_empty_state")) ||
            header(root,"Messages","Inbox");
    }

    private boolean header(AccessibilityNodeInfo root, String... labels) {
        return visible(root, n -> label(n,labels) && is(n,"igds_action_bar_title","header_title","navigation_bar_title",
            "action_bar_title","direct_inbox_action_bar_header_title","messaging_top_bar_title","screen_title"));
    }

    private List<AccessibilityNodeInfo> dmRows(AccessibilityNodeInfo root) {
        return find(root,this::dmRowsMatch);
    }

    private String rowHandle(AccessibilityNodeInfo row) {
        String username = account(row, "messaging_thread_username","messaging_thread_row_username","row_inbox_username",
            "direct_thread_username","username");
        if (username != null) return username;
        username = listedHandle(desc(row));
        for (int i=0; username==null && i<row.getChildCount(); i++) {
            AccessibilityNodeInfo child = row.getChild(i);
            if (child != null && child.isVisibleToUser()) username = listedHandle(desc(child));
        }
        return username;
    }

    private String listedHandle(String label) {
        int delimiter = label.indexOf(',');
        if (delimiter <= 0) return null;
        String leading = label.substring(0,delimiter).trim();
        if (threads && leading.matches("[0-9]+") &&
            label.toLowerCase(Locale.ROOT).contains(", new,")) return null;
        return handle(leading);
    }

    private boolean unread(AccessibilityNodeInfo row) {
        return visible(row,n -> is(n,"messaging_unread_badge","row_inbox_unread_indicator","unread_badge",
            "row_inbox_unread_dot") || UNREAD.matcher(desc(n)).find() || desc(n).toLowerCase(Locale.ROOT).contains(", new, "));
    }

    private AccessibilityNodeInfo dmHeader(AccessibilityNodeInfo root) {
        return unique(root, n -> is(n,"thread_view_header","action_bar_title_container","direct_thread_header",
            "messaging_thread_header","messaging_conversation_header","direct_thread_action_bar","header_title"));
    }

    private String dmPeer(AccessibilityNodeInfo root) {
        AccessibilityNodeInfo header = dmHeader(root);
        if (threads) {
            AccessibilityNodeInfo people = unique(header,n -> is(n,"BdsPeopleCell"));
            for (AccessibilityNodeInfo node : find(people,n -> is(n,"ig_text") || !text(n).isEmpty())) {
                String username = handle(text(node));
                if (username != null) return username;
            }
        }
        return account(header,"messaging_thread_username","messaging_thread_header_username",
            "direct_thread_username","action_bar_title_username","direct_thread_title_username","header_title","username");
    }

    private JSONArray scan(String channel, JSONObject options) throws Exception {
        prepared = null;
        if ("comment".equals(channel)) return scanComments();
        if (!"dm".equals(channel)) throw new IOException("Unknown auto-reply channel");
        int maximum = Math.max(1, Math.min(options.optInt("max_threads_per_round", 10), 50));
        int contextSize = Math.max(1, Math.min(options.optInt("context_messages", 8), 30));
        JSONArray data = new JSONArray();
        Set<String> visited = new HashSet<>();
        List<String> folders = new ArrayList<>();
        folders.add("inbox");
        if (options.optBoolean("accept_requests")) folders.add("requests");
        if (options.optBoolean("accept_requests") && options.optBoolean("check_filtered_requests")) folders.add("filtered");
        for (String folder : folders) {
            if (!dmInbox(folder)) {
                if ("inbox".equals(folder)) throw new IOException("Inbox did not open");
                continue;
            }
            for (int pass = 0; pass < 5 && data.length() < maximum; pass++) {
                int rowCount = dmRows(root()).size();
                for (int index=0; index<rowCount; index++) {
                    if (data.length() >= maximum) return data;
                    List<AccessibilityNodeInfo> liveRows = dmRows(root());
                    if (index >= liveRows.size()) break;
                    AccessibilityNodeInfo row = liveRows.get(index);
                    String expectedPeer = rowHandle(row);
                    if ("inbox".equals(folder) && !unread(row)) continue;
                    if (expectedPeer != null && (expectedPeer.equals(owner) || visited.contains(expectedPeer))) continue;
                    if (!clickAncestor(row)) continue;
                    AccessibilityNodeInfo chat = waitFor(r -> {
                        String peer = dmPeer(r);
                        return peer != null && !peer.equals(owner) &&
                            (expectedPeer == null || expectedPeer.equals(peer));
                    },3300);
                    if (chat != null) {
                        String peer = dmPeer(chat);
                        if (visited.add(peer)) {
                            JSONObject incoming = readDm(chat,peer,folder,contextSize);
                            if (incoming != null && !appendWithinLimit(data,incoming)) return data;
                        }
                    }
                    device.pressBack();
                    if (waitFor(this::isInbox, 1600) == null && !dmInbox(folder)) break;
                }
                if (!scrollDown()) break;
            }
        }
        return data;
    }

    private boolean dmRowsMatch(AccessibilityNodeInfo node) {
        if (is(node,"messaging_thread_row","row_inbox_container","row_inbox_layout",
            "direct_inbox_row","direct_thread_row","messaging_request_row")) return true;
        if (threads || !node.isClickable() || is(node,"direct_folder_container")) return false;
        if (listedHandle(desc(node)) != null && UNREAD.matcher(desc(node)).find()) return true;
        for (int i=0; i<node.getChildCount(); i++) {
            AccessibilityNodeInfo child = node.getChild(i);
            if (child != null && listedHandle(desc(child)) != null && UNREAD.matcher(desc(child)).find()) return true;
        }
        return false;
    }

    private boolean scrollDown() {
        int x = device.getDisplayWidth() / 2, h = device.getDisplayHeight();
        if (!device.swipe(x, h * 3 / 4, x, h / 3, 24)) return false;
        SystemClock.sleep(340);
        return true;
    }

    private static final class Bubble {
        final boolean incoming;
        final boolean media;
        final String body;
        Bubble(boolean incoming, boolean media, String body) {
            this.incoming = incoming;
            this.media = media;
            this.body = body;
        }
        String context() { return (incoming ? "in: " : "out: ") + body; }
    }

    private List<Bubble> bubbles(AccessibilityNodeInfo root) {
        AccessibilityNodeInfo list = unique(root,n -> is(n,"message_list","direct_thread_recycler_view",
            "messaging_messages_list","messaging_message_list","messaging_thread_messages"));
        if (list == null && threads) {
            list = unique(root,n -> is(n,"IgLazyColumn") && visible(n,child -> is(child,"ig_text")));
        }
        if (list == null) return Collections.emptyList();
        int width = find(root,n -> true).stream().mapToInt(n -> rect(n).right).max().orElse(0);
        if (width <= 0) return Collections.emptyList();
        List<Bubble> result = new ArrayList<>();
        List<AccessibilityNodeInfo> rows = new ArrayList<>();
        for (int index=0; index<list.getChildCount(); index++) {
            AccessibilityNodeInfo group = list.getChild(index);
            List<AccessibilityNodeInfo> parts = find(group,n -> isMedia(n) ||
                is(n,"row_thread_item_text","row_thread_item_text_view","messaging_message_text",
                    "messaging_message_bubble_text","ig_text"));
            AccessibilityNodeInfo entry = parts.stream().filter(n -> isMedia(n) && !rect(n).isEmpty())
                .findFirst().orElseGet(() -> parts.stream()
                    .filter(n -> !text(n).trim().isEmpty() && !label(n,"View profile"))
                    .findFirst().orElse(null));
            if (entry != null) rows.add(entry);
        }
        rows.sort((a,b) -> Integer.compare(rect(a).centerY(),rect(b).centerY()));
        for (AccessibilityNodeInfo row : rows) {
            Rect bounds = rect(row);
            String description = desc(row).toLowerCase(Locale.ROOT);
            Boolean incoming = description.startsWith("received message") || description.startsWith("incoming message") ? Boolean.TRUE :
                description.startsWith("sent message") || description.startsWith("outgoing message") ? Boolean.FALSE :
                100L*bounds.left > 15L*width && 100L*bounds.right >= 92L*width ? Boolean.FALSE :
                5L*width <= 100L*bounds.left && 100L*bounds.left <= 24L*width ? Boolean.TRUE : null;
            boolean media = isMedia(row);
            String body = clip(text(row), 1000);
            if (incoming == null || (body.isEmpty() && !media)) continue;
            result.add(new Bubble(incoming,media,body));
        }
        return result;
    }

    private static boolean isMedia(AccessibilityNodeInfo node) {
        String cls = safe(node.getClassName());
        return is(node,"messaging_media_message","row_thread_item_media_imageview",
            "messaging_attachment","row_thread_item_video","MetaComposeView") ||
            cls.equals("MetaComposeView") || cls.endsWith(".MetaComposeView");
    }

    private JSONObject readDm(AccessibilityNodeInfo chat, String peer, String folder, int maximum) throws JSONException {
        List<Bubble> messages = bubbles(chat);
        if (messages.isEmpty()) return null;
        Bubble last = messages.get(messages.size() - 1);
        if (!last.incoming) return null;
        JSONArray context = new JSONArray();
        int budget = 1600;
        for (int i = messages.size()-1; i >= Math.max(0,messages.size()-maximum); i--) {
            String value = clip(messages.get(i).context(),400);
            if ((budget -= value.length()) < 0) break;
            context.put(value);
        }
        JSONArray ordered = new JSONArray();
        for (int i = context.length()-1; i >= 0; i--) ordered.put(context.get(i));
        String key = dmKey(messages);
        return new JSONObject().put("target",target("dm",peer,peer,folder,"","").put("message_key",key))
            .put("text",last.body).put("has_media",last.media).put("context",ordered);
    }

    private static String dmKey(List<Bubble> messages) {
        if (messages.isEmpty()) return "";
        Bubble current = messages.get(messages.size()-1);
        if (!current.incoming) return "";
        String previous = messages.size() > 1 ? clip(messages.get(messages.size()-2).context(),400) : "";
        return new JSONArray().put(current.body).put(current.media).put(previous).toString();
    }

    private boolean activity() {
        if (threads) {
            if (!navigate("barcelona_tab_activity_feed")) return false;
        } else if (!navigate("news_tab","action_bar_activity","activity_button")) {
            return false;
        }
        return waitFor(this::isActivity, 5000) != null;
    }

    private boolean isActivity(AccessibilityNodeInfo root) {
        return visible(root,n -> is(n,"activity_feed_screen_row","activity_feed_newsfeed_story_row",
            "activity_feed_screen","activity_feed_list","notification_list","newsfeed_story_list",
            "activity_feed_empty_state")) || header(root,"Activity","Notifications");
    }

    private static final class ActivityItem {
        final AccessibilityNodeInfo row;
        final String peer;
        final String comment;
        final String key;
        final String title;
        ActivityItem(AccessibilityNodeInfo row,String peer,String comment,String key,String title) {
            this.row = row;
            this.peer = peer;
            this.comment = comment;
            this.key = key;
            this.title = title;
        }

        String fingerprint() { return key + "\n" + comment; }
    }

    private List<ActivityItem> activityItems(AccessibilityNodeInfo root) {
        List<ActivityItem> result = new ArrayList<>();
        for (AccessibilityNodeInfo node : find(root,n -> is(n,"activity_feed_screen_row","activity_feed_newsfeed_story_row",
                "row_newsfeed_story_text","row_notification_text","notification_text"))) {
            if (threads && is(node,"activity_feed_screen_row")) {
                ActivityItem item = threadsActivityItem(node);
                if (item != null) result.add(item);
                continue;
            }
            if (threads || (!is(node,"activity_feed_newsfeed_story_row") && ancestorActivityRow(node))) continue;
            Matcher parsed = commentText(node);
            if (parsed == null) continue;
            String peer = handle(parsed.group(1));
            String comment = clip(parsed.group(2).trim(),700);
            if (peer == null || peer.equals(owner) || comment.isEmpty()) continue;
            String title = "";
            AccessibilityNodeInfo parent = node.getParent();
            if (parent != null) {
                AccessibilityNodeInfo subject = unique(parent,n -> is(n,"activity_feed_post_title","row_newsfeed_story_post_title",
                    "notification_target_title","activity_feed_post_preview"));
                if (subject != null) title = clip(text(subject),250);
            }
            String key = peer + "\n" + normalText(comment);
            result.add(new ActivityItem(node,peer,comment,key,title));
        }
        return result;
    }

    private ActivityItem threadsActivityItem(AccessibilityNodeInfo row) {
        if (!visible(row,n -> is(n,"feed_post_ufi_reply_button"))) return null;
        List<String> values = new ArrayList<>();
        for (AccessibilityNodeInfo node : find(row,n -> !text(n).trim().isEmpty())) {
            String value = normalText(text(node));
            if (!value.isEmpty()) values.add(value);
            if (values.size() > 3) return null;
        }
        if (values.size() != 3) return null;
        String peer = handle(values.get(0));
        if (peer == null || peer.equals(owner)) return null;
        String comment = values.get(1), title = values.get(2);
        for (String skipped : new String[]{"Suggested thread","Because you follow","Followed from your post","Followed you"}) {
            if (comment.regionMatches(true,0,skipped,0,skipped.length())) return null;
        }
        return new ActivityItem(row,peer,clip(comment,700),peer+"\n"+clip(title,250),clip(title,250));
    }

    private static String normalText(String text) {
        return text.replaceAll("(?U)\\s+", " ").trim();
    }

    private static boolean ancestorActivityRow(AccessibilityNodeInfo node) {
        for (AccessibilityNodeInfo parent=node.getParent(); parent!=null; parent=parent.getParent()) {
            if (is(parent,"activity_feed_screen_row","activity_feed_newsfeed_story_row")) return true;
        }
        return false;
    }

    private static Matcher commentText(AccessibilityNodeInfo node) {
        for (AccessibilityNodeInfo field : find(node,n -> !text(n).isEmpty() || !desc(n).isEmpty())) {
            for (String raw : new String[]{text(field),desc(field)}) {
                Matcher parsed = COMMENT.matcher(raw);
                if (parsed.matches()) return parsed;
            }
        }
        return null;
    }

    private JSONArray scanComments() throws Exception {
        if (!activity()) throw new IOException("Activity feed did not open");
        JSONArray data = new JSONArray();
        Set<String> seen = new HashSet<>();
        for (int page = 0; page < 5; page++) {
            for (ActivityItem item : activityItems(root())) {
                if (data.length() >= 50 || data.toString().getBytes(StandardCharsets.UTF_8).length > MAX_SCAN_BYTES) return data;
                if (!seen.add(item.fingerprint())) continue;
                JSONObject target = target("comment",item.peer,item.key,"activity",item.key,item.comment)
                    .put("context_title",item.title);
                JSONObject entry = new JSONObject().put("target",target).put("text",item.comment)
                    .put("already_answered", answeredMarker(item.row));
                if (!appendWithinLimit(data,entry)) return data;
            }
            if (!scrollDown()) break;
        }
        return data;
    }

    private static boolean appendWithinLimit(JSONArray data, JSONObject row) {
        int used = data.toString().getBytes(StandardCharsets.UTF_8).length;
        int added = row.toString().getBytes(StandardCharsets.UTF_8).length + 1;
        if (used + added > MAX_SCAN_BYTES) return false;
        data.put(row);
        return true;
    }

    private static JSONObject target(String channel, String peer, String key, String folder,
                                     String postKey, String comment) throws JSONException {
        return new JSONObject().put("channel",channel).put("peer_username",peer).put("thread_key",key)
            .put("folder",folder).put("post_key",postKey).put("comment",comment);
    }

    private static String clip(String value,int limit) {
        if (value.length() <= limit) return value;
        if (limit > 0 && Character.isHighSurrogate(value.charAt(limit-1))) limit--;
        return value.substring(0,limit);
    }

    private AccessibilityNodeInfo composer(AccessibilityNodeInfo root, boolean comment) {
        if (threads && comment) {
            return unique(root,n -> is(n,"reply_composer_text","thread_reply_composer_edittext","composer_text_input") ||
                (is(n,"new_thread_screen_composer") && n.isEditable()) ||
                (safe(n.getClassName()).equals("android.widget.EditText") && inThreadsReply(n)));
        }
        return unique(root,n -> comment ? is(n,"layout_comment_thread_edittext") :
            is(n,threads ? "messaging_message_box" : "row_thread_composer_edittext"));
    }

    private boolean inThreadsReply(AccessibilityNodeInfo node) {
        AccessibilityNodeInfo parent = node.getParent();
        for (int depth = 0; parent != null && depth < 5; depth++, parent = parent.getParent()) {
            if (is(parent,"new_thread_screen_composer","reply_screen_composer","new_thread_screen_reply")) return true;
        }
        return false;
    }

    private AccessibilityNodeInfo sendButton(AccessibilityNodeInfo root, boolean comment) {
        if (!comment) {
            return unique(root,n -> n.isEnabled() &&
                is(n,threads ? "messaging_send_button" : "row_thread_composer_send_button_container"));
        }
        return unique(root,n -> n.isEnabled() && !nestedUnderOtherComment(n,root) &&
            (threads ? is(n,"new_thread_screen_post_button","composer_post_button","reply_post_button") :
                is(n,"layout_comment_thread_post_button_click_area")));
    }

    private boolean hasCommentScope(AccessibilityNodeInfo root) {
        return visible(root,n -> is(n,"reply_screen","thread_reply_screen","new_thread_screen_reply",
            "reply_composer_context","comment_thread_list","layout_comment_thread_edittext") ||
            label(n,"Reply","New reply") && is(n,"navigation_bar_title","action_bar_title"));
    }

    private boolean openDm(JSONObject target) throws JSONException {
        String peer = target.getString("peer_username");
        String folder = target.optString("folder","inbox");
        if (!dmInbox(folder)) return false;
        for (int screen = 0; screen < 5; screen++) {
            AccessibilityNodeInfo row = unique(root(), n -> dmRowsMatch(n) && peer.equals(rowHandle(n)));
            if (row != null) {
                if (!clickAncestor(row)) return false;
                return waitFor(r -> peer.equals(dmPeer(r)),4000) != null;
            }
            if (threads && !"inbox".equals(folder) && openUnlabelledRequest(peer,folder)) return true;
            if (!scrollDown()) break;
        }
        if (!"inbox".equals(folder) || !dmInbox("inbox")) return false;
        AccessibilityNodeInfo search = unique(root(), n -> is(n,"messaging_inbox_search_button","messaging_search_button",
            "direct_inbox_search_bar","direct_inbox_search_button") || label(n,"Search","New message"));
        if (!clickAncestor(search)) return false;
        AccessibilityNodeInfo searchPage = waitFor(r -> visible(r,n -> is(n,"search_edit_text","messaging_search_text_input",
            "direct_search_edit_text","search_src_text")),3500);
        if (!setText(unique(searchPage,n -> is(n,"search_edit_text","messaging_search_text_input","direct_search_edit_text","search_src_text")),peer)) return false;
        Predicate<AccessibilityNodeInfo> matches = n -> is(n,"messaging_search_result_row_","messaging_search_result_row",
            "direct_search_result_row","row_search_user","messaging_recipient_row") &&
            peer.equals(account(n,"messaging_search_result_username","row_search_username","direct_search_username","username"));
        AccessibilityNodeInfo results = waitFor(r -> unique(r,matches) != null,4500);
        return clickAncestor(unique(results,matches)) &&
            waitFor(r -> peer.equals(dmPeer(r)),3500) != null;
    }

    private boolean openUnlabelledRequest(String peer,String folder) {
        int rows = dmRows(root()).size();
        for (int index=0; index<Math.min(rows,10); index++) {
            List<AccessibilityNodeInfo> current = dmRows(root());
            if (index >= current.size()) return false;
            AccessibilityNodeInfo row = current.get(index);
            if (rowHandle(row) != null || !clickAncestor(row)) continue;
            AccessibilityNodeInfo thread = waitFor(r -> dmPeer(r) != null,2200);
            if (thread != null && peer.equals(dmPeer(thread))) return true;
            device.pressBack();
            if (waitFor(r -> !dmRows(r).isEmpty() || header(r,"Requests","Message requests","Hidden","Spam"),1700) == null
                && !dmInbox(folder)) return false;
        }
        return false;
    }

    private boolean openComment(JSONObject target) throws JSONException {
        if (!activity()) return false;
        String key = target.getString("thread_key");
        for (int page = 0; page < 5; page++) {
            ActivityItem selected = null;
            for (ActivityItem item : activityItems(root())) {
                String title = target.optString("context_title");
                if (!key.equals(item.key) || !target.optString("comment").equals(item.comment) ||
                    (!title.isEmpty() && !item.title.isEmpty() && !title.equals(item.title))) continue;
                if (selected != null) return false;
                selected = item;
            }
            if (selected != null) {
                AccessibilityNodeInfo entry = threads
                    ? unique(selected.row,n -> is(n,"feed_post_ufi_reply_button")) : selected.row;
                return clickAncestor(entry) && waitFor(r -> hasCommentScope(r) &&
                    (bindRecipient(r,target,true) || targetComment(r,target) != null),5500) != null;
            }
            if (!scrollDown()) break;
        }
        return false;
    }

    private static boolean commentRow(AccessibilityNodeInfo node) {
        return is(node,"comment_row","row_comment","row_comment_container","comment_item",
            "thread_reply_item","reply_cell","parent_comment","comment_thread_item");
    }

    private static boolean composerContext(AccessibilityNodeInfo node) {
        return is(node,"post_reply_context","reply_composer_context","new_thread_screen_reply_context");
    }

    private static boolean repliesGroup(AccessibilityNodeInfo node) {
        return is(node,"replies_container","comment_replies","thread_replies_list");
    }

    private static void collectCommentFields(AccessibilityNodeInfo node, List<AccessibilityNodeInfo> fields, int depth) {
        if (node == null || !node.isVisibleToUser() || depth > 32) return;
        if (depth != 0 && (commentRow(node) || composerContext(node) || commentActions(node))) return;
        fields.add(node);
        if (repliesGroup(node) || postTextField(node)) return;
        for (int i=0; i<node.getChildCount(); i++) collectCommentFields(node.getChild(i),fields,depth+1);
    }

    private static List<AccessibilityNodeInfo> commentFields(AccessibilityNodeInfo node) {
        List<AccessibilityNodeInfo> fields = new ArrayList<>();
        collectCommentFields(node,fields,0);
        return fields;
    }

    private static boolean commentAuthorField(AccessibilityNodeInfo field) {
        return is(field,"username","row_comment_username","comment_username","post_author_username",
            "thread_author_username","reply_author_username");
    }

    private static AccessibilityNodeInfo firstText(List<AccessibilityNodeInfo> fields) {
        return fields.stream().filter(n -> !text(n).trim().isEmpty()).findFirst().orElse(null);
    }

    private static String commentAuthor(List<AccessibilityNodeInfo> fields) {
        Set<String> usernames = new HashSet<>();
        for (AccessibilityNodeInfo field : fields) {
            if (!commentAuthorField(field)) continue;
            String name = handle(text(field));
            if (name == null) name = explicitHandle(field);
            if (name != null) usernames.add(name);
        }
        if (!usernames.isEmpty()) return usernames.size()==1 ? usernames.iterator().next() : null;
        AccessibilityNodeInfo first = firstText(fields);
        if (first == null || !text(first).trim().startsWith("@")) return null;
        return handle(text(first));
    }

    private static boolean commentActions(AccessibilityNodeInfo node) {
        return is(node,"feed_post_ufi_reply_button","row_comment_reply_button","reply_action_button",
            "comment_reply_button","row_comment_like_button","reply_like_button","feed_post_ufi_like_button",
            "reply_action_bar","comment_actions","comment_action_bar") ||
            safe(node.getClassName()).equals("android.widget.Button");
    }

    private static boolean postTextField(AccessibilityNodeInfo node) {
        return is(node,"feed_post_text","feed_post_text_content","activity_feed_post_title","reply_context_post_text");
    }

    private static boolean commentBodyField(AccessibilityNodeInfo node) {
        return is(node,"ig_text","comment_text","row_comment_text","thread_reply_text","reply_context_comment_text",
            "comment_body","comment_content","parent_comment_text");
    }

    private static boolean commentBody(List<AccessibilityNodeInfo> fields, String author, String expected) {
        if (expected.isEmpty()) return false;
        AccessibilityNodeInfo first = firstText(fields);
        boolean usingFallback = fields.stream().noneMatch(AutoReplyPhone::commentAuthorField);
        return fields.stream().filter(field -> commentBodyField(field) &&
            !(usingFallback && field.equals(first) && author.equals(handle(text(field)))))
            .anyMatch(field -> expected.equals(normalText(text(field))));
    }

    private static boolean commentEvidence(AccessibilityNodeInfo node, JSONObject target) {
        String peer = target.optString("peer_username");
        List<AccessibilityNodeInfo> fields = commentFields(node);
        return peer.equals(commentAuthor(fields)) && commentBody(fields,peer,normalText(target.optString("comment")));
    }

    private static List<AccessibilityNodeInfo> commentRepresentations(AccessibilityNodeInfo root, JSONObject target) {
        return find(root,n -> (commentRow(n) || composerContext(n)) && commentEvidence(n,target));
    }

    private static boolean unambiguousPhysicalComment(AccessibilityNodeInfo root, JSONObject target) {
        List<AccessibilityNodeInfo> rows = find(root,n -> commentRow(n) && commentEvidence(n,target));
        long separateRows = rows.stream().filter(candidate -> rows.stream().noneMatch(other ->
            !other.equals(candidate) && visible(candidate,node -> node.equals(other)))).count();
        return separateRows <= 1;
    }

    private AccessibilityNodeInfo targetComment(AccessibilityNodeInfo root, JSONObject target) {
        List<AccessibilityNodeInfo> candidates = commentRepresentations(root,target);
        for (AccessibilityNodeInfo candidate : candidates) {
            boolean containsOther = false;
            for (AccessibilityNodeInfo other : candidates) {
                if (!candidate.equals(other) && visible(candidate, n -> n.equals(other))) {
                    containsOther = true;
                    break;
                }
            }
            if (!containsOther) {
                int count = 0;
                for (AccessibilityNodeInfo row : candidates) if (row.equals(candidate) || !visible(row, n -> n.equals(candidate))) count++;
                if (count == 1) return candidate;
            }
        }
        return null;
    }

    private boolean bindRecipient(AccessibilityNodeInfo root, JSONObject target, boolean comment) {
        String peer = target.optString("peer_username");
        if (!comment) return peer.equals(dmPeer(root));
        if (!hasCommentScope(root) || !unambiguousPhysicalComment(root,target)) return false;
        List<AccessibilityNodeInfo> context = find(root,AutoReplyPhone::composerContext);
        if (!context.isEmpty()) {
            if (context.size() != 1) return false;
            AccessibilityNodeInfo parent = context.get(0);
            if (!matchesVisiblePost(root,target)) return false;
            return commentEvidence(parent,target);
        }
        List<AccessibilityNodeInfo> sameAuthor = find(root,n -> commentRow(n) &&
            peer.equals(commentAuthor(commentFields(n))));
        long visibleChoices = sameAuthor.stream().filter(candidate -> sameAuthor.stream()
            .noneMatch(other -> !other.equals(candidate) && visible(candidate,n -> n.equals(other)))).count();
        return visibleChoices == 1 && targetComment(root,target) != null && matchesVisiblePost(root,target) &&
            visible(root,n -> label(n,
            "Replying to @" + peer,"Replying to " + peer,"Reply to @" + peer));
    }

    private boolean matchesVisiblePost(AccessibilityNodeInfo root, JSONObject target) {
        String expected = normalText(target.optString("context_title"));
        if (expected.isEmpty()) return true;
        List<AccessibilityNodeInfo> fields = find(root,n -> postTextField(n) && !normalText(text(n)).isEmpty());
        return !fields.isEmpty() && fields.stream().allMatch(n -> expected.equals(normalText(text(n))));
    }

    private static boolean answeredMarker(AccessibilityNodeInfo row) {
        return commentFields(row).stream().anyMatch(n -> is(n,"comment_reply_sent","comment_already_replied","activity_reply_sent") ||
            desc(n).equalsIgnoreCase("You replied") || desc(n).equalsIgnoreCase("Reply sent"));
    }

    private static Set<AccessibilityNodeInfo> linkedReplies(AccessibilityNodeInfo screen, JSONObject target) {
        Set<AccessibilityNodeInfo> replies = new HashSet<>();
        for (AccessibilityNodeInfo comment : commentRepresentations(screen,target)) {
            for (AccessibilityNodeInfo field : commentFields(comment)) {
                if (repliesGroup(field)) {
                    replies.addAll(find(field,n -> commentRow(n) && !nestedUnderOtherComment(n,field)));
                }
            }
        }
        return replies;
    }

    private boolean alreadyAnswered(AccessibilityNodeInfo screen, JSONObject target) {
        if (commentRepresentations(screen,target).stream().anyMatch(AutoReplyPhone::answeredMarker)) return true;
        return linkedReplies(screen,target).stream().anyMatch(reply -> owner.equals(commentAuthor(commentFields(reply))));
    }

    private boolean bindComposer(AccessibilityNodeInfo root, JSONObject target, boolean comment) {
        if (!bindRecipient(root,target,comment)) return false;
        String incoming = target.optString("message_key");
        return comment || incoming.isEmpty() || incoming.equals(dmKey(bubbles(root)));
    }

    private boolean setText(AccessibilityNodeInfo field, String value) {
        if (field == null || !field.isEnabled() || !field.isEditable()) return false;
        Bundle args = new Bundle();
        args.putCharSequence(AccessibilityNodeInfo.ACTION_ARGUMENT_SET_TEXT_CHARSEQUENCE,value);
        return field.performAction(AccessibilityNodeInfo.ACTION_SET_TEXT,args);
    }

    private boolean prepare(JSONObject data) throws Exception {
        prepared = null;
        long id = data.getLong("id");
        JSONObject target = data.getJSONObject("target");
        String answer = data.getString("text"), peer = target.getString("peer_username");
        boolean comment = "comment".equals(target.getString("channel"));
        if (id <= 0 || answer.trim().isEmpty() || !Objects.equals(peer,handle(peer)) || peer.equals(owner) ||
            consumed.contains(owner+":"+id)) return false;
        if (comment ? !openComment(target) : !openDm(target)) return false;
        AccessibilityNodeInfo screen = root();
        if (comment && !bindComposer(screen,target,true)) {
            AccessibilityNodeInfo row = targetComment(screen,target);
            AccessibilityNodeInfo action = unique(row,n -> actionButton(n,"Reply",
                "row_comment_reply_button","reply_action_button","comment_reply_button") &&
                !nestedUnderOtherComment(n,row));
            if (!clickAncestor(action)) return false;
            screen = waitFor(r -> bindComposer(r,target,true),4200);
        }
        if (!comment && composer(screen,false) == null && !"inbox".equals(target.optString("folder"))) {
            AccessibilityNodeInfo accept = unique(screen,n -> actionButton(n,"Accept",
                "messaging_accept_request_button","direct_request_accept_button","direct_thread_accept_button") ||
                actionButton(n,"Accept request anyway"));
            if (!clickAncestor(accept)) return false;
            screen = waitFor(r -> bindComposer(r,target,false) && composer(r,false)!=null,4000);
        }
        if (!bindComposer(screen,target,comment) || comment && alreadyAnswered(screen,target)) return false;
        AccessibilityNodeInfo field = composer(screen,comment);
        if (field == null || !text(field).trim().isEmpty() || !setText(field,answer)) return false;
        screen = waitFor(r -> bindComposer(r,target,comment) && answer.equals(entered(r,comment)) &&
            sendButton(r,comment) != null,4500);
        if (screen == null) return false;
        int before = outgoingCount(screen,answer,comment,target);
        prepared = new Prepared(id,owner,target,answer,before);
        return true;
    }

    private String entered(AccessibilityNodeInfo root, boolean comment) {
        AccessibilityNodeInfo field = composer(root,comment);
        return field == null ? null : text(field);
    }

    private int outgoingCount(AccessibilityNodeInfo current,String answer,boolean comment,JSONObject target) {
        if (!comment) {
            int count = 0;
            for (Bubble message : bubbles(current)) if (!message.incoming && answer.equals(message.body)) count++;
            return count;
        }
        if (!matchesVisiblePost(current,target) || !unambiguousPhysicalComment(current,target)) return 0;
        String expected = normalText(answer);
        int matching = 0;
        for (AccessibilityNodeInfo reply : linkedReplies(current,target)) {
            List<AccessibilityNodeInfo> fields = commentFields(reply);
            if (owner.equals(commentAuthor(fields)) && commentBody(fields,owner,expected)) matching++;
        }
        return matching;
    }

    private String commit(JSONObject data) throws Exception {
        long id = data.getLong("id");
        String permit = data.getString("permit");
        if (!permit.matches("[0-9a-fA-F-]{36}")) return "not_tapped";
        Prepared current = prepared;
        prepared = null;
        if (current == null || current.id != id || !current.owner.equals(owner) ||
            !consumed.add(owner + ":" + id)) return "not_tapped";
        boolean comment = "comment".equals(current.target.getString("channel"));
        boolean threadsComment = threads && comment;
        AccessibilityNodeInfo screen = root();
        if (!bindComposer(screen,current.target,comment) || !current.answer.equals(entered(screen,comment)) ||
            comment && alreadyAnswered(screen,current.target)) return "not_tapped";
        AccessibilityNodeInfo button = sendButton(screen,comment);
        if (button == null || rect(button).isEmpty()) return "not_tapped";
        // The tap is the sole terminal operation. A false injection result or an exception is ambiguous.
        if (!click(button)) return "uncertain";
        SystemClock.sleep(comment ? (threadsComment ? 1000 : 2500) : 2000);
        long wait = threadsComment ? 29000 : 2500;
        AccessibilityNodeInfo observed = waitFor(r -> {
            if (!comment && !bindRecipient(r,current.target,false)) return false;
            String editor = entered(r,comment);
            if (editor != null && editor.contains(current.answer)) return false;
            return outgoingCount(r,current.answer,comment,current.target) > current.before;
        },wait);
        if (observed == null) return "uncertain";
        if (comment) lastSentComment = current.target;
        return "sent";
    }

    private boolean likeComment(JSONObject target) {
        JSONObject current = lastSentComment;
        lastSentComment = null;
        if (current == null || !current.optString("thread_key").equals(target.optString("thread_key")) ||
            !current.optString("peer_username").equals(target.optString("peer_username")) ||
            !current.optString("comment").equals(target.optString("comment"))) return false;
        AccessibilityNodeInfo screen = root();
        if (!matchesVisiblePost(screen,target) || !unambiguousPhysicalComment(screen,target)) return false;
        AccessibilityNodeInfo comment = targetComment(screen,target);
        AccessibilityNodeInfo button = unique(comment,n -> actionButton(n,"Like",
            "row_comment_like_button","reply_like_button","feed_post_ufi_like_button") &&
            !n.isSelected() && !n.isChecked() && !label(n,"Unlike") &&
            !nestedUnderOtherComment(n,comment));
        return click(button);
    }

    private static boolean actionButton(AccessibilityNodeInfo node,String name,String... ids) {
        return is(node,ids) || node.isClickable() && safe(node.getClassName()).equals("android.widget.Button") && label(node,name);
    }

    private static boolean nestedUnderOtherComment(AccessibilityNodeInfo node, AccessibilityNodeInfo expected) {
        for (AccessibilityNodeInfo parent=node.getParent(); parent!=null && !parent.equals(expected); parent=parent.getParent()) {
            if (commentRow(parent) || composerContext(parent) || repliesGroup(parent)) return true;
        }
        return false;
    }

    private static final class Prepared {
        final long id;
        final String owner;
        final JSONObject target;
        final String answer;
        final int before;
        Prepared(long id, String owner, JSONObject target, String answer, int before) {
            this.id = id;
            this.owner = owner;
            this.target = target;
            this.answer = answer;
            this.before = before;
        }
    }
}
