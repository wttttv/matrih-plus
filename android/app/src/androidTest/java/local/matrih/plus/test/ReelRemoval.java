package local.matrih.plus.test;

import java.io.IOException;
import java.math.BigDecimal;
import java.nio.charset.StandardCharsets;
import java.security.MessageDigest;
import java.util.*;
import java.util.function.Predicate;
import java.util.regex.Matcher;
import java.util.regex.Pattern;

/** Executes the deletion flow on fresh accessibility snapshots. */
final class ReelRemoval {
    interface Action { boolean perform() throws Exception; }
    interface Screen {
        Node root() throws Exception;
        boolean swipeUp() throws Exception;
        boolean back() throws Exception;
        void pause(long millis) throws Exception;
    }
    interface Host {
        String permit(String target, int views) throws Exception;
        void finalPermit(String permit) throws Exception;
        void confirmed(String permit) throws Exception;
        void log(String message) throws Exception;
    }
    static final class Node {
        final String id, packageName, type, text, description;
        final Action click;
        final List<Node> children;

        Node(String id, String packageName, String type, String text, String description, Action click, List<Node> children) {
            this.id = id;
            this.packageName = packageName;
            this.type = type;
            this.text = text;
            this.description = description;
            this.click = click;
            this.children = children;
        }
    }
    private static final class Tile {
        final Node node;
        final String counter, key;
        Tile(Node node, String counter, String key) {this.node=node;this.counter=counter;this.key=key;}
    }
    private static final String[] MORE = {"More","Ещё","Більше","Lainnya","更多"};
    private static final String[] MORE_OPTIONS = {"More options","Другие действия","Інші дії","Opsi lainnya","更多选项"};
    private static final String[] DELETE = {"Delete","Удалить","Видалити","Hapus","删除"};
    private static final String[] DELETE_REEL = {"Delete Reel","Delete reel","Удалить Reels","Видалити Reels","Hapus Reel","删除 Reel"};
    private static final String[] DELETE_TITLE = {
        "Delete reel?","Delete Reel?","Delete this reel?","Delete your reel?",
        "Удалить Reels?","Удалить видео Reels?","Удалить этот ролик?",
        "Видалити Reels?","Hapus Reel?","Hapus reel ini?","删除 Reel？","删除这条 Reel？"
    };
    private static final String[] DISMISS = {"Close","Закрыть","Закрити","Tutup","关闭","Not Now","Не сейчас","Не зараз","Nanti saja","暂不"};
    private static final Pattern HANDLE = Pattern.compile("@?([A-Za-z0-9._]{1,30})");
    private static final Pattern SHORTCODE = Pattern.compile("(?:https://(?:www\\.)?instagram\\.com/reels?/)?([A-Za-z0-9_-]{5,32})/?");
    private static final Pattern REEL_LINK = Pattern.compile("(?i:https://(?:www\\.|m\\.)?instagram\\.com/reels?/)([A-Za-z0-9_-]{5,32})(?![A-Za-z0-9_-])");
    private static final Pattern EXACT = Pattern.compile("[+]?(?:[0-9]+|[0-9]{1,3}(?:,[0-9]{3})+)");
    private static final Pattern ABBREVIATED = Pattern.compile("([0-9]+)(?:\\.([0-9]{1,6}))?([KM])");
    private final String pkg;
    private final Screen screen;
    private final Host host;
    private final int maxViews;
    private String account;

    ReelRemoval(String pkg, Screen screen, Host host, int maxViews) {
        this.pkg=pkg;
        this.screen=screen;
        this.host=host;
        this.maxViews=maxViews;
    }

    // An abbreviated number may have been rounded. Use its conservative upper bound.
    static Integer views(String raw) {
        String text = raw.replaceAll("^[\\p{javaWhitespace}\\p{Z}]+|[\\p{javaWhitespace}\\p{Z}]+$", "");
        try {
            if (EXACT.matcher(text).matches()) return Integer.valueOf(text.replace(",", ""));
            Matcher abbreviated = ABBREVIATED.matcher(text);
            if (!abbreviated.matches()) return null;
            String fraction = abbreviated.group(2);
            BigDecimal unit = BigDecimal.valueOf(abbreviated.group(3).equals("K") ? 1000 : 1000000);
            BigDecimal displayed = new BigDecimal(abbreviated.group(1)+(fraction == null ? "" : "."+fraction));
            BigDecimal quantum = unit.movePointLeft(fraction == null ? 0 : fraction.length());
            return displayed.multiply(unit).add(quantum).subtract(BigDecimal.ONE).intValueExact();
        } catch (ArithmeticException | NumberFormatException invalid) {
            return null;
        }
    }

    private boolean id(Node node, String... names) {
        for (String name : names) if (node.id.equals(pkg+":id/"+name)) return true;
        return false;
    }
    private boolean matches(String value, String... choices) {
        for (String choice : choices) if (value.equals(choice)) return true;
        return false;
    }
    private List<Node> find(Node root, Predicate<Node> predicate) {
        return find(root,predicate,node -> false);
    }
    private List<Node> find(Node root, Predicate<Node> predicate, Predicate<Node> barrier) {
        List<Node> result = new ArrayList<>();
        collect(root, predicate, barrier, result);
        return result;
    }
    private void collect(Node node, Predicate<Node> predicate, Predicate<Node> barrier, List<Node> result) {
        if (node == null || !node.packageName.equals(pkg) || barrier.test(node)) return;
        if (predicate.test(node)) result.add(node);
        for (Node child : node.children) collect(child,predicate,barrier,result);
    }
    private Node unique(Node root, Predicate<Node> test) {
        List<Node> nodes = find(root,test);
        return nodes.size()==1 ? nodes.get(0) : null;
    }
    private boolean tap(Node node) throws Exception {
        return node != null && node.click != null && node.click.perform();
    }
    private Node waitFor(long millis, Predicate<Node> predicate) throws Exception {
        for (long elapsed=0;;elapsed+=200) {
            Node root = screen.root();
            if (root != null && root.packageName.equals(pkg) && predicate.test(root)) return root;
            if (elapsed >= millis) return null;
            screen.pause(200);
        }
    }

    private String uniqueValue(List<Node> nodes) {
        Set<String> values = new HashSet<>();
        for (Node node : nodes) {
            String value = node.text.isEmpty() ? node.description : node.text;
            if (!value.trim().isEmpty()) values.add(value.trim());
        }
        return values.size()==1 ? values.iterator().next() : "";
    }
    private String owner(Node root, boolean viewer) {
        List<Node> names = viewer
            ? find(root,n -> id(n,"clips_author_name","clips_author_username","clips_username","row_feed_photo_profile_name"),this::overlay)
            : find(root,n -> id(n,"profile_header_username","action_bar_title","action_bar_title_chevron","profile_username"));
        return handle(uniqueValue(names));
    }
    private static String handle(String raw) {
        Matcher match = HANDLE.matcher(raw == null ? "" : raw.trim());
        return match.matches() ? match.group(1).toLowerCase(Locale.ROOT) : "";
    }

    private boolean codeField(Node node) {
        return id(node,"preview_clip_shortcode","clips_media_shortcode","reel_shortcode");
    }
    private String shortcode(Node node) {
        Matcher match=SHORTCODE.matcher((node.text.isEmpty()?node.description:node.text).trim());
        return match.matches()?match.group(1):"";
    }
    private String identity(List<Node> nodes) {
        Set<String> keys=new HashSet<>();
        for (Node node : nodes) keys.add(shortcode(node));
        return keys.size()==1 ? keys.iterator().next() : "";
    }
    private boolean overlay(Node node) {
        return menuContainer(node) || alertContainer(node)
            || id(node,"comment_thread_container","layout_comment_thread","comment_sheet","comment_row","row_comment");
    }
    private boolean menuContainer(Node node) {
        return id(node,"bottom_sheet_container","recycler_view_container_id","reel_options_menu");
    }
    private boolean alertContainer(Node node) {
        return id(node,"igds_alert_dialog","alert_dialog","delete_reel_dialog","alert_dialog_container");
    }
    private Node grid(Node root) {
        return unique(root,n -> n.type.equals("android.widget.GridView"));
    }
    private boolean count(Node node) {
        return node.type.equals("android.widget.TextView") && id(node,"preview_clip_play_count");
    }
    private List<Tile> tiles(Node root) {
        List<Tile> result=new ArrayList<>();
        Node list = grid(root);
        if (list != null) for (Node node : list.children) cells(node,null,result);
        return result;
    }
    private void cells(Node node, Node action, List<Tile> result) {
        if (!node.packageName.equals(pkg)) return;
        Node cell = node.click != null ? node : action;
        if (count(node)) {
            boolean oneCounter = cell != null && find(cell,this::count).size()==1;
            result.add(new Tile(oneCounter?cell:null,node.text,oneCounter?identity(find(cell,this::codeField)):""));
            return;
        }
        for (Node child : node.children) cells(child,cell,result);
    }
    private Tile uniqueTile(Node root, String key) {
        if (key.isEmpty() || find(grid(root),this::codeField).stream().filter(n -> key.equals(shortcode(n))).count()!=1)
            return null;
        Tile found=null;
        for (Tile tile : tiles(root)) if (tile.key.equals(key)) {
            if (found!=null) return null;
            found=tile;
        }
        return found;
    }
    private boolean matchingViewer(Node root, Tile tile) {
        return grid(root)==null && account.equals(owner(root,true))
            && tile.key.equals(identity(find(root,this::codeField,this::overlay)));
    }
    private boolean matchingOverlay(Node root, Tile tile) {
        if (root==null) return false;
        for (Node node : find(root,n -> true)) {
            if (codeField(node) && !tile.key.equals(shortcode(node))) return false;
            for (String value : new String[]{node.text,node.description}) {
                Matcher links=REEL_LINK.matcher(value);
                while (links.find()) if (!tile.key.equals(links.group(1))) return false;
            }
        }
        return true;
    }
    private Node menu(Node root) {
        return unique(root,this::menuContainer);
    }
    private boolean button(Node node, String... ids) {
        return node.click!=null && (node.type.equals("android.widget.Button")
            || node.type.equals("android.widget.ImageButton") || id(node,ids));
    }
    private Node more(Node root, String... labels) {
        List<Node> controls=find(root,n -> button(n,"media_option_button","clips_more_button","clips_more_options_button")
            && matches(n.description,labels),this::overlay);
        return controls.size()==1 ? controls.get(0) : null;
    }
    private Node deleteInMenu(Node root) {
        return unique(menu(root),n -> button(n,"reel_delete_button","delete_reel_menu_item","bottom_sheet_menu_item")
            && (matches(n.text,DELETE) || matches(n.description,DELETE)
            || unique(n,child -> child!=n && matches(child.text,DELETE))!=null));
    }
    private Node alert(Node root) {
        return unique(root,n -> alertContainer(n)
            && unique(n,t -> id(t,"alertTitle","title","igds_alert_dialog_title") && matches(t.text,DELETE_TITLE))!=null);
    }
    private Node confirmInAlert(Node root) {
        return unique(alert(root),n -> button(n,"primary_button","igds_alert_dialog_primary_button") && (
            matches(n.text,DELETE) || matches(n.text,DELETE_REEL)
            || id(n,"primary_button","igds_alert_dialog_primary_button")
                && (matches(n.description,DELETE) || matches(n.description,DELETE_REEL)
                    || unique(n,child -> child!=n && (matches(child.text,DELETE) || matches(child.text,DELETE_REEL)))!=null)));
    }

    private List<String> gridKeys(Node root) {
        List<String> keys=new ArrayList<>();
        Node list=grid(root);
        // Retain a slot for every visible child, even if Android omitted all of its metadata.
        if (list!=null) for (Node cell : list.children) keys.add(identity(find(cell,this::codeField)));
        return keys;
    }
    private boolean deleted(Node root, Tile tile, List<String> before) {
        if (!account.equals(owner(root,false)) || !find(root,this::overlay).isEmpty()) return false;
        // The counter can disappear while its tile is still on the screen.
        List<String> after=gridKeys(root);
        if (after.isEmpty() || after.contains("") || after.contains(tile.key)) return false;
        // A scrolling boundary is not proof. The old visible sequence must survive around the gap.
        int position=before.indexOf(tile.key);
        if (position<1 || position+1>=before.size()) return false;
        List<String> expected=new ArrayList<>(before);
        expected.remove(position);
        return !expected.contains("") && expected.stream().allMatch(key -> Collections.frequency(after,key)==1)
            && Collections.indexOfSubList(after,expected)>=0;
    }

    private boolean returnToGrid() throws Exception {
        for (int attempt=0;attempt<=3;attempt++) {
            Node root=screen.root();
            if (grid(root)!=null && account.equals(owner(root,false))) return true;
            if (attempt==3 || root==null || !root.packageName.equals(pkg) || !screen.back()) return false;
            screen.pause(400);
        }
        return false;
    }
    private String digest(String value) throws Exception {
        byte[] bytes = MessageDigest.getInstance("SHA-256").digest(value.getBytes(StandardCharsets.UTF_8));
        StringBuilder key = new StringBuilder();
        for (byte part : bytes) key.append(String.format(Locale.ROOT,"%02x",part & 255));
        return key.toString();
    }

    private boolean remove(Tile tile, List<String> before) throws Exception {
        screen.pause(3000);
        Node root=waitFor(5000,r -> matchingViewer(r,tile) && more(r,MORE)!=null);
        Node more=more(root,MORE);
        if (more==null) {
            root=waitFor(5000,r -> matchingViewer(r,tile) && more(r,MORE_OPTIONS)!=null);
            more=more(root,MORE_OPTIONS);
        }
        if (!tap(more)) return false;
        screen.pause(2000);
        root=waitFor(5000,r -> matchingViewer(r,tile) && matchingOverlay(menu(r),tile)
            && deleteInMenu(r)!=null && find(r,this::alertContainer).isEmpty());
        if (root==null) return false;
        Integer upper=views(tile.counter);
        host.log("Selected https://www.instagram.com/reel/"+tile.key+"/ · "+tile.counter+" views");
        String permit=host.permit(digest(account+"\n"+tile.key),upper);
        root=screen.root();
        if (!matchingViewer(root,tile) || !matchingOverlay(menu(root),tile) || !find(root,this::alertContainer).isEmpty()
            || !tap(deleteInMenu(root)))
            throw new IOException("The connection of the video with the menu is lost after admission");
        screen.pause(2000);
        root=waitFor(12000,r -> deleted(r,tile,before)
            || matchingViewer(r,tile) && matchingOverlay(alert(r),tile) && confirmInAlert(r)!=null);
        if (root==null) throw new IOException("Instagram did not confirm the removal or showed another dialogue");
        if (!deleted(root,tile,before)) {
            host.finalPermit(permit);
            Node live=screen.root();
            if (!matchingViewer(live,tile) || !matchingOverlay(alert(live),tile) || !tap(confirmInAlert(live)))
                throw new IOException("The link between the video and the confirmation is lost");
            screen.pause(3000);
            if (!deleted(screen.root(),tile,before)) returnToGrid();
            if (waitFor(5000,r -> deleted(r,tile,before))==null)
                throw new IOException("Instagram did not show the result for the selected video");
        }
        screen.pause(400);
        if (!deleted(screen.root(),tile,before)) throw new IOException("The outcome of the deletion changed on re-reading");
        host.confirmed(permit);
        // A failure after the positive receipt leaves a known partial result.
        Node tip=waitFor(2000,r -> unique(r,n -> n.click!=null && id(n,"reel_delete_dismiss","igds_alert_dialog_secondary_button") && matches(n.text,DISMISS))!=null);
        if (tip!=null) tap(unique(tip,n -> n.click!=null && id(n,"reel_delete_dismiss","igds_alert_dialog_secondary_button") && matches(n.text,DISMISS)));
        return true;
    }

    String run(String username) throws Exception {
        screen.pause(5000);
        Node root=waitFor(5000,r -> unique(r,n -> n.click!=null && id(n,"profile_tab"))!=null);
        if (!tap(unique(root,n -> n.click!=null && id(n,"profile_tab")))) throw new IOException("No Instagram profile tab found");
        screen.pause(3000);
        root=waitFor(3000,r -> !owner(r,false).isEmpty());
        account=owner(root,false);
        if (account.isEmpty() || (username!=null && !username.trim().isEmpty() && !account.equals(handle(username))))
            throw new IOException("Unable to confirm Instagram account");
        if (!screen.swipeUp()) throw new IOException("Failed to open profile tabs");
        root=waitFor(3000,r -> unique(r,n -> n.click!=null && n.description.equals("Reels"))!=null);
        Node reels=unique(root,n -> n.click!=null && n.description.equals("Reels"));
        if (reels==null) {
            root=waitFor(3000,r -> unique(r,n -> n.click!=null && n.text.equals("Reels"))!=null);
            reels=unique(root,n -> n.click!=null && n.text.equals("Reels"));
        }
        if (!tap(reels)) throw new IOException("No Reels tab found");
        screen.pause(3000);
        Set<String> previous=null;
        int similar=0;
        for (int pass=1;pass<=10;pass++) {
            screen.pause(2000);
            root=screen.root();
            if (root==null || !root.packageName.equals(pkg) || !account.equals(owner(root,false)))
                throw new IOException("I could not confirm the account in the Reels network");
            List<Tile> page=tiles(root);
            if (page.isEmpty()) break;
            Set<String> counts=new HashSet<>();
            for (Tile tile : page) counts.add(tile.counter);
            if (previous!=null) {
                Set<String> fresh=new HashSet<>(counts);
                fresh.removeAll(previous);
                similar=fresh.size()*5<=page.size() ? similar+1 : 0;
                if (similar>=2) break;
            }
            previous=counts;
            host.log("Scanning Reels · pass "+pass+" of 10");
            Tile candidate=null;
            boolean unbound=false;
            for (Tile tile : page) {
                Integer value=views(tile.counter);
                if (value==null || value>maxViews) continue;
                if (!tile.key.isEmpty() && uniqueTile(root,tile.key)!=null) {
                    candidate=tile;
                    break;
                }
                unbound=true;
            }
            if (unbound) host.log("Skipped tiles whose Reel could not be verified");
            boolean removed=false;
            if (candidate!=null) {
                Node live=screen.root();
                Tile fresh=uniqueTile(live,candidate.key);
                if (!account.equals(owner(live,false)) || fresh==null || !candidate.counter.equals(fresh.counter) || !tap(fresh.node))
                    throw new IOException("Reels tile changed before opening");
                removed=remove(fresh,gridKeys(live));
                if (!removed) host.log("Deletion skipped: could not verify the menu belongs to the Reel");
                if (!returnToGrid()) throw new IOException("Failed to return to the Reels grid");
            }
            if (!removed && pass<10 && !screen.swipeUp()) break;
        }
        return "complete";
    }
}
