package local.matrih.plus.test;

import java.util.ArrayList;
import java.util.List;
import java.util.Locale;
import java.util.Set;
import java.util.TreeSet;
import java.util.function.Predicate;

final class AccountMatch {
    static final class Node {
        final String id, text, description;
        final boolean clickable, scrollable;
        final int rowIndex, rowCount;
        final List<Node> children;
        Node(String id, String text, String description, boolean clickable, boolean scrollable, int rowIndex, int rowCount, List<Node> children) {
            this.id = id;
            this.text = text;
            this.description = description;
            this.clickable = clickable;
            this.scrollable = scrollable;
            this.rowIndex = rowIndex;
            this.rowCount = rowCount;
            this.children = children;
        }
        boolean is(String name) { return id.equals(name) || id.endsWith(":id/" + name); }
    }

    static List<Node> find(Node node, Predicate<Node> test) {
        List<Node> found = new ArrayList<>();
        walk(node, test, found);
        return found;
    }
    private static void walk(Node node, Predicate<Node> test, List<Node> found) {
        if (node == null) return;
        if (test.test(node)) found.add(node);
        for (Node child : node.children) walk(child,test,found);
    }

    static String handle(String raw) {
        String value = raw.replaceAll("^[\\p{Z}\\s\\x85]+|[\\p{Z}\\s\\x85]+$", "").replaceFirst("^@", "");
        return value.matches("[A-Za-z0-9_.]{1,30}") ? value.toLowerCase(Locale.ROOT) : "";
    }

    private static boolean instagramRow(Node node) {
        return node.is("account_switcher_username") || node.is("account_switcher_profile_row") ||
            node.is("account_switcher_account_row") || node.is("profile_switcher_row");
    }

    static String instagramHandle(Node node) {
        if (!node.clickable || node.is("linked_account_tile") || node.is("suggested_profile_row")) return "";
        String primary = node.description.trim().isEmpty() ? node.text.trim() : node.description.trim();
        String[] parts = primary.split(", ");
        boolean instagram = false;
        for (int index=1;index<parts.length;index++) {
            String label=parts[index].trim();
            if (label.contains("FACEBOOK")) return "";
            if (label.equalsIgnoreCase("Instagram")) instagram=true;
        }
        if (!instagram && !instagramRow(node) && !parts[0].startsWith("@")) return "";
        String value = handle(parts[0]);
        String text = handle(node.text);
        boolean author = node.is("account_switcher_username") && !node.text.trim().isEmpty() ||
            !text.isEmpty() && (instagramRow(node) || node.text.trim().startsWith("@"));
        return !value.isEmpty() && (!author || text.equals(value)) ? value : "";
    }

    private static boolean instagramSheet(Node node) {
        return node.is("account_switcher_sheet") || node.is("account_switcher_bottom_sheet") ||
            node.is("profile_switcher_bottom_sheet");
    }

    private static boolean instagramSheetAction(Node node) {
        for (String value : new String[]{node.description.trim(),node.text.trim()}) {
            if (value.equals("Add Instagram account") || value.equals("Go to Accounts Center")) return true;
        }
        return false;
    }

    private static boolean dismiss(Node node) {
        return "Dismiss".equals(node.description.trim());
    }

    private static Node instagramScope(Node root, Node list, boolean openedFromProfile) {
        if (root==null || find(root,n -> n==list).isEmpty()) return null;
        for (Node child : root.children) {
            Node scope=instagramScope(child,list,openedFromProfile);
            if (scope!=null) return scope;
        }
        if (instagramSheet(root)) return root;
        if (!openedFromProfile || find(root,AccountMatch::dismiss).size()!=1 ||
            !find(root,n -> n.is("feed_post_header") || n.is("feed_timeline_recycler_view") ||
                n.is("SettingsScreen") || n.is("settings_screen") || n.is("settings_activity")).isEmpty()) return null;
        if (!find(root,AccountMatch::instagramSheetAction).isEmpty() ||
            !find(list,AccountMatch::instagramRow).isEmpty()) return root;
        return null;
    }

    private static boolean closeSheet(Node node) {
        for (String language : ThreadsLabels.LANGUAGES)
            if (node.description.trim().equals(ThreadsLabels.get("th:Close sheet",language))) return true;
        return false;
    }

    private static boolean threadsControl(Node node) {
        if (closeSheet(node) || node.is("add_profile_button") || node.is("switch_accounts_add_profile") ||
            node.is("account_switcher_add_profile")) return true;
        String combined = node.children.stream().filter(child -> child.is("ig_text"))
            .map(child -> child.text.trim()).reduce((left,right) -> left+" "+right).orElse("");
        for (String language : ThreadsLabels.LANGUAGES) {
            for (String key : new String[]{"th:Add profile","th:Log in","th:Switch accounts"}) {
                String label=ThreadsLabels.get(key,language);
                if (node.text.trim().equals(label) || node.description.trim().equals(label) ||
                    combined.equals(label)) return true;
            }
        }
        return false;
    }

    private static boolean threadsRow(Node node) {
        if (threadsControl(node)) return false;
        List<Node> fields=new ArrayList<>();
        for (Node child : node.children) if (child.is("ig_text")) fields.add(child);
        if (fields.size()!=2) return false;
        return node.rowIndex>=0 || node.is("profile_cell") || node.is("account_row") ||
            node.is("BdsPeopleCell") || node.is("account_switcher_profile_row") ||
            node.is("account_switcher_account_row") || fields.get(0).text.trim().startsWith("@");
    }

    private static boolean hasAddProfile(Node scope) {
        return find(scope,node -> {
            if (node.is("add_profile_button") || node.is("switch_accounts_add_profile") || node.is("account_switcher_add_profile"))
                return true;
            for (String language : ThreadsLabels.LANGUAGES) {
                String label=ThreadsLabels.get("th:Add profile",language);
                if (node.text.trim().equals(label) || node.description.trim().equals(label)) return true;
            }
            return false;
        }).size()==1;
    }

    private static Node threadsSheet(Node root) {
        if (root == null || find(root,AccountMatch::closeSheet).size() != 1) return null;
        for (Node child : root.children) {
            Node scope = threadsSheet(child);
            if (scope != null) return scope;
        }
        boolean sheetType=root.is("account_switcher_sheet") || root.is("switch_accounts_sheet");
        if ((sheetType || hasAddProfile(root)) &&
            find(root,AccountMatch::threadsRow).size() > 0 &&
            find(root,n -> n.is("feed_post_header") || n.is("main_feed_search_button")).isEmpty()) return root;
        return null;
    }

    static Node scope(Node root, String packageName, boolean threads) {
        return scope(root,packageName,threads,false);
    }

    static Node scope(Node root, String packageName, boolean threads, boolean openedFromProfile) {
        if (threads) return threadsSheet(root);
        List<Node> containers = find(root,node -> node.id.equals(packageName+":id/recycler_view_container_id"));
        return containers.size()==1 ? instagramScope(root,containers.get(0),openedFromProfile) : null;
    }

    static String metaPickerHandle(Node root, String packageName, boolean threads, String expectedOwner) {
        if (expectedOwner.isEmpty()) return null;
        List<Node> lists=find(root,n -> n.is("recycler_view_container_id"));
        List<Node> dismissButtons=find(root,n -> n.clickable && dismiss(n));
        if (lists.size()!=1 || dismissButtons.size()!=1) return null;
        Node list=lists.get(0), close=dismissButtons.get(0);
        if (!list.id.equals(packageName+":id/recycler_view_container_id") || !layoutBlank(list) ||
            list.children.size()!=1) return null;
        List<Node> panels=find(root,n -> neutral(n) && !n.scrollable && n.children.contains(close) &&
            local(n,child -> child==list,child -> neutral(child) && !child.scrollable).size()==1);
        if (panels.size()!=1 || !find(panels.get(0),n -> n.is("feed_post_header") || n.is("SettingsScreen") ||
            n.is("settings_screen") || n.is("main_feed_search_button")).isEmpty()) return null;

        Node recycler=list.children.get(0);
        if (!neutral(recycler)) return null;
        List<Node> items=new ArrayList<>();
        for (Node row:recycler.children) {
            List<Node> content=new ArrayList<>();
            local(row,n -> n.id.isEmpty() && !layoutBlank(n),n -> neutral(n) && !n.scrollable,content);
            if (content.size()!=1) return null;
            items.add(content.get(0));
        }
        String add=threads ? "Add Threads profile" : "Add Instagram";
        int addIndex=-1, settings=items.size()-2;
        for (int i=0;i<items.size();i++) {
            if (!metaControl(items.get(i),add)) continue;
            if (addIndex>=0) return null;
            addIndex=i;
        }
        if (addIndex!=1 || addIndex>=settings || !metaControl(items.get(settings),"Go to Meta Account settings")) return null;
        Node logo=items.get(settings+1);
        if (logo.clickable || !logo.children.isEmpty() || !logo.text.isEmpty() || !logo.description.equals("Meta logo")) return null;
        if (addIndex+1<settings) {
            Node other=items.get(addIndex+1);
            if (other.clickable || !other.description.isEmpty() || !other.text.equals("Other profile")) return null;
        }
        return expectedOwner.equals(metaHandle(items.get(0))) ? expectedOwner : null;
    }

    private static boolean metaControl(Node node, String label) {
        return node.clickable && !node.scrollable && label.equals(node.description) &&
            (node.text.isEmpty() || label.equals(node.text)) &&
            node.children.stream().filter(child -> !child.clickable && child.description.isEmpty() && label.equals(child.text)).count()==1 &&
            find(node,child -> child!=node && (child.clickable || child.scrollable ||
                (!child.text.isEmpty() && !label.equals(child.text)) ||
                (!child.description.isEmpty() && !label.equals(child.description)))).isEmpty();
    }

    private static String metaHandle(Node row) {
        if (!row.clickable || row.scrollable) return "";
        String account=handle(row.description);
        if (account.isEmpty() || !row.text.isEmpty() && !account.equals(handle(row.text))) return "";
        List<Node> labels=find(row,n -> n!=row && (!n.text.isEmpty() || !n.description.isEmpty()));
        if (labels.size()!=1 || !row.children.contains(labels.get(0))) return "";
        Node label=labels.get(0);
        if (label.clickable || !label.description.isEmpty() || !account.equals(handle(label.text))) return "";
        if (row.children.stream().anyMatch(child -> !find(child,n -> n.clickable || n.scrollable).isEmpty())) return "";
        return account;
    }

    static String rowHandle(Node row, boolean threads) {
        if (!threads) return instagramHandle(row);
        if (!threadsRow(row)) return "";
        Node first = row.children.stream().filter(child -> child.is("ig_text")).findFirst().get();
        String handle = handle(first.text);
        if (threadsControl(first) || (!first.description.trim().isEmpty() &&
            !handle.equals(handle(first.description)))) return "";
        return handle;
    }

    static Set<String> handles(Node scope, boolean threads) {
        Set<String> handles = new TreeSet<>();
        Node content=scope;
        if (!threads) {
            List<Node> lists=find(scope,node -> node.is("recycler_view_container_id"));
            if (lists.size()!=1) return handles;
            content=lists.get(0);
        }
        collectHandles(content,threads,handles);
        return handles;
    }

    static List<Node> switchRows(Node scope, boolean threads, String username) {
        if (scope==null || !layoutBlank(scope)) return new ArrayList<>();
        Node content=scope;
        if (!threads) {
            List<Node> lists=local(scope,node -> node.is("recycler_view_container_id") && layoutBlank(node),AccountMatch::accountLayout);
            if (lists.size()!=1) return new ArrayList<>();
            content=lists.get(0);
        } else {
            List<Node> lists=local(scope,node -> rowsContainer(node) && layoutBlank(node),AccountMatch::accountLayout);
            if (lists.size()>1) return new ArrayList<>();
            if (lists.size()==1) content=lists.get(0);
        }
        return local(content,node -> username.equals(threads?rowHandle(node,true):safeInstagramRow(node,false)),
            AccountMatch::accountLayout);
    }

    static boolean neutral(Node node) {
        return node.id.isEmpty() && layoutBlank(node);
    }

    static boolean layoutBlank(Node node) {
        return !node.clickable && node.text.trim().isEmpty() && node.description.trim().isEmpty();
    }

    private static boolean rowsContainer(Node n) {
        return n.is("IgLazyColumn") || n.is("account_switcher_profiles_list") ||
            n.is("account_switcher_account_list") || n.is("recycler_view");
    }

    private static boolean accountLayout(Node n) {
        return layoutBlank(n) && (n.id.isEmpty() || rowsContainer(n) || n.is("bottom_sheet_container") ||
            n.is("account_switcher_content") || n.is("profile_switcher_content"));
    }

    static List<Node> local(Node root, Predicate<Node> target, Predicate<Node> layout) {
        List<Node> found=new ArrayList<>();
        if (root!=null) for (Node child : root.children) local(child,target,layout,found);
        return found;
    }

    private static void local(Node node, Predicate<Node> target, Predicate<Node> layout, List<Node> found) {
        if (target.test(node)) found.add(node);
        else if (layout.test(node)) for (Node child : node.children) local(child,target,layout,found);
    }

    private static String firstHandle(String raw) {
        return handle(raw.split(",",2)[0]);
    }

    static String safeInstagramRow(Node row, boolean settings) {
        boolean typed=instagramRow(row) || settings && (row.is("settings_account_row") || row.is("settings_switch_account_row"));
        if (!typed && !row.id.isEmpty()) return "";
        boolean proof=typed;
        Set<String> accounts=new TreeSet<>();
        List<Node> fields=local(row,n -> n.is("account_switcher_username"),AccountMatch::neutral);
        fields.add(0,row);
        for (Node field:fields) {
            for (String value : new String[]{field.text.trim(),field.description.trim()}) {
                if (value.isEmpty()) continue;
                String[] parts=value.split(",");
                for (int i=1;i<parts.length;i++) {
                    String tag=parts[i].trim();
                    if (tag.toLowerCase(Locale.ROOT).contains("facebook")) return "";
                    proof|=tag.equalsIgnoreCase("Instagram");
                }
                String candidate=firstHandle(value);
                if (candidate.isEmpty()) return "";
                accounts.add(candidate);
                proof|=value.startsWith("@");
            }
        }
        return proof && accounts.size()==1 ? accounts.iterator().next() : "";
    }

    private static void collectHandles(Node node, boolean threads, Set<String> handles) {
        if (node==null || independentControl(node,threads)) return;
        String handle=rowHandle(node,threads);
        if (!handle.isEmpty()) handles.add(handle);
        for (Node child : node.children) collectHandles(child,threads,handles);
    }

    private static boolean independentControl(Node node, boolean threads) {
        return threads ? threadsControl(node)
            : (instagramSheetAction(node) || dismiss(node)) && node.children.isEmpty();
    }

    private static boolean coversScope(Node scope, Node collection, boolean threads) {
        boolean onCollectionPath=!find(scope,node -> node==collection).isEmpty();
        if (independentControl(scope,threads)) return !onCollectionPath && staticControl(scope,threads);
        if (scope.clickable || !scope.text.isEmpty() || !scope.description.isEmpty()) return false;
        if (scope==collection) return true;
        if (scope.scrollable || (!onCollectionPath && !collectionWrapper(scope))) return false;
        for (Node child : scope.children)
            if (!coversScope(child,collection,threads)) return false;
        return true;
    }

    private static boolean staticControl(Node control, boolean threads) {
        List<String> labels = new ArrayList<>();
        labels.add(control.text.trim());
        labels.add(control.description.trim());
        if (threads) {
            for (String language : ThreadsLabels.LANGUAGES)
                for (String key : new String[]{"th:Add profile","th:Log in","th:Switch accounts","th:Close sheet"})
                    labels.add(ThreadsLabels.get(key,language));
        }
        labels.replaceAll(label -> label.toLowerCase(Locale.ROOT));
        for (Node child : control.children) {
            if (!find(child,node -> node.clickable || node.scrollable || node.rowIndex>=0 || node.rowCount>=0 ||
                !rowHandle(node,threads).isEmpty() ||
                (!node.text.trim().isEmpty() && labels.stream().noneMatch(label -> label.contains(node.text.trim().toLowerCase(Locale.ROOT)))) ||
                (!node.description.trim().isEmpty() && labels.stream().noneMatch(label -> label.contains(node.description.trim().toLowerCase(Locale.ROOT))))
            ).isEmpty()) return false;
        }
        return true;
    }

    private static boolean collectionWrapper(Node node) {
        return !node.clickable && !node.scrollable && node.text.isEmpty() && node.description.isEmpty() &&
            (node.id.isEmpty() || node.is("IgLazyColumn") || node.is("account_switcher_profiles_list") ||
                node.is("recycler_view") || node.is("account_switcher_account_list"));
    }

    private static boolean coversCollection(Node node, boolean threads) {
        if (node.rowIndex>=0) {
            return !rowHandle(node,threads).isEmpty() && node.children.stream().noneMatch(child ->
                !find(child,n -> n.clickable || n.scrollable).isEmpty());
        }
        if (independentControl(node,threads)) return staticControl(node,threads);
        if (!collectionWrapper(node)) return false;
        return node.children.stream().allMatch(child -> coversCollection(child,threads));
    }

    static boolean complete(Node scope, boolean threads, Set<String> observed) {
        if (!find(scope,node -> node.id.toLowerCase(Locale.ROOT)
            .matches(".*(loading|progress|more_profiles|load_more|show_more|see_more).*")).isEmpty())
            return false;
        List<Node> collections = find(scope,node -> node.rowCount >= 0);
        if (collections.size()!=1 || collections.get(0).rowCount==0 || collections.get(0).rowCount>100) return false;
        Node collection=collections.get(0);
        // Only the collection whose indexes were verified may be scrollable.
        if (!find(scope,node -> node!=collection && node.scrollable).isEmpty()) return false;
        if (!coversScope(scope,collection,threads) ||
            !collection.children.stream().allMatch(child -> coversCollection(child,threads))) return false;
        Set<String> names=new TreeSet<>();
        Set<Integer> indexes=new TreeSet<>();
        for (Node row : find(collection,node -> node.rowIndex >= 0 || !rowHandle(node,threads).isEmpty())) {
            String handle=rowHandle(row,threads);
            if (handle.isEmpty() || row.rowIndex < 0 || row.rowIndex >= collection.rowCount ||
                !indexes.add(row.rowIndex) || !names.add(handle)) return false;
        }
        return indexes.size()==collection.rowCount && names.equals(observed);
    }

    static boolean scrollable(Node scope) {
        return find(scope,node -> node.scrollable).size() == 1;
    }
}
