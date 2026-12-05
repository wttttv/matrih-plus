package local.matrih.plus.test;

import android.accessibilityservice.AccessibilityServiceInfo;
import android.app.UiAutomation;
import android.graphics.Rect;
import android.os.SystemClock;
import android.view.accessibility.AccessibilityNodeInfo;
import android.view.accessibility.AccessibilityWindowInfo;
import java.io.IOException;
import java.util.ArrayList;
import java.util.List;
import java.util.function.Function;
import java.util.function.Predicate;
import org.json.JSONObject;

final class AccountSwitch {
    private final UiAutomation ui;
    private final FeedPost.Host host;
    private final String pkg, username;
    private final int user;
    private final boolean threads;
    private boolean fromProfile, fromSettings;

    AccountSwitch(UiAutomation ui, JSONObject request, FeedPost.Host host) throws Exception {
        this.ui=ui;
        this.host=host;
        pkg=request.getString("package");
        String platform=request.getString("platform");
        threads="threads".equals(platform);
        username=request.getString("username");
        user=request.getInt("android_user");
        if ((!threads && !"instagram".equals(platform)) || user<0 ||
                !pkg.matches("[A-Za-z0-9_]+([.][A-Za-z0-9_]+)+") ||
                username.isEmpty() || !username.equals(AccountMatch.handle(username))) {
            throw new IOException("Incorrect assignment of account switching");
        }
    }

    static JSONObject run(UiAutomation ui, JSONObject request, FeedPost.Host host) throws Exception {
        AccountSwitch switcher=new AccountSwitch(ui,request,host);
        AccessibilityServiceInfo service=ui.getServiceInfo();
        if (service==null) return status("current_unavailable");
        int flags=service.flags;
        boolean temporary=(flags&AccessibilityServiceInfo.FLAG_RETRIEVE_INTERACTIVE_WINDOWS)==0;
        if (temporary) {
            service.flags|=AccessibilityServiceInfo.FLAG_RETRIEVE_INTERACTIVE_WINDOWS;
            ui.setServiceInfo(service);
        }
        try {
            return switcher.execute("settings".equals(request.optString("method")),request.optBoolean("verify_only"));
        } finally {
            if (temporary) {
                service.flags=flags;
                ui.setServiceInfo(service);
            }
        }
    }

    private static final class Snapshot {
        final AccountMatchPhone.Snapshot nodes;
        final AccountMatch.Node root;
        final int windowId;

        Snapshot(AccountMatch.Node root, int windowId, AccountMatchPhone.Snapshot source) {
            this.root=root;
            this.windowId=windowId;
            nodes=source;
        }

        AccessibilityNodeInfo live(AccountMatch.Node node) {return nodes.sources.get(node);}
    }

    private static String text(CharSequence value) {return value==null?"":value.toString();}
    private static JSONObject status(String state) throws Exception {return new JSONObject().put("status",state);}

    static String activeComponent(String activity, String pkg, int user) {
        if (!DeviceDiagnostic.foreground(activity,pkg,user)) return "";
        for (String marker:new String[]{"topResumedActivity","mResumedActivity","ResumedActivity:"}) {
            String component="";
            for (String raw:activity.split("\n")) {
                String line=raw.trim();
                if (!line.startsWith(marker)) continue;
                String[] columns=line.split("\\s+");
                for (int i=0;i+1<columns.length;i++) {
                    if (!columns[i].equals("u"+user) || !columns[i+1].startsWith(pkg+"/")) continue;
                    if (!component.isEmpty() && !component.equals(columns[i+1])) return "";
                    component=columns[i+1];
                }
            }
            if (!component.isEmpty()) return component;
        }
        return "";
    }

    private String activityBlocker(String component) {
        if (component.isEmpty()) return "current_unavailable";
        if (component.endsWith(".ChallengeActivity")) return "challenge";
        if (component.endsWith(".BloksSignedOutFragmentActivity") || component.endsWith(".ModalActivity"))
            return "login_required";
        return "";
    }

    String currentComponent() throws IOException {
        return activeComponent(DeviceDiagnostic.activityDump(ui),pkg,user);
    }

    private AccessibilityNodeInfo activeRoot() {
        AccessibilityNodeInfo root=ui.getRootInActiveWindow();
        if (root==null || !pkg.equals(text(root.getPackageName())) || !root.isVisibleToUser()) return null;
        AccessibilityWindowInfo window=root.getWindow();
        return window!=null && window.getType()==AccessibilityWindowInfo.TYPE_APPLICATION && window.isActive()
            ?root:null;
    }

    private Snapshot snapshot() throws IOException {return snapshot(false);}

    private Snapshot snapshot(boolean profileWindowOnly) throws IOException {
        AccessibilityNodeInfo root=activeRoot();
        if (root==null || (profileWindowOnly && root.getWindowId()<0)) return null;
        int windowId=root.getWindowId();
        AccountMatchPhone.Snapshot map=new AccountMatchPhone.Snapshot();
        AccountMatch.Node tree=AccountMatchPhone.read(root,map,0,pkg,true,profileWindowOnly?windowId:null);
        return tree==null?null:new Snapshot(tree,windowId,map);
    }

    private static AccountMatch.Node only(AccountMatch.Node root, Predicate<AccountMatch.Node> where) {
        List<AccountMatch.Node> nodes=AccountMatch.find(root,where);
        return nodes.size()==1?nodes.get(0):null;
    }

    private static AccountMatch.Node attached(AccountMatch.Node root, Predicate<AccountMatch.Node> where,
                                             Predicate<AccountMatch.Node> layout) {
        List<AccountMatch.Node> nodes=AccountMatch.local(root,where,layout);
        return nodes.size()==1?nodes.get(0):null;
    }

    private boolean profileLayout(AccountMatch.Node n) {
        return AccountMatch.layoutBlank(n) && (n.id.isEmpty() || id(n,"ProfileScreen") ||
            id(n,"profile_screen") || id(n,"profile_header") || id(n,"profile_header_container") ||
            id(n,"profile_screen_profile_header") || id(n,"profile_screen_header") ||
            id(n,"profile_header_content") || id(n,"row_profile_header") || id(n,"action_bar") ||
            id(n,"action_bar_container") || id(n,"profile_root") || id(n,"fragment_container") ||
            id(n,"layout_container_main") || id(n,"main_container") || id(n,"content_container"));
    }

    private boolean settingsLayout(AccountMatch.Node n) {
        return AccountMatch.layoutBlank(n) && (n.id.isEmpty() || id(n,"settings_list") ||
            id(n,"settings_recycler_view") || id(n,"account_switcher_account_list") ||
            id(n,"recycler_view") || id(n,"recycler_view_container_id") || id(n,"IgLazyColumn"));
    }

    private boolean id(AccountMatch.Node node,String name) {
        return node.id.equals(pkg+":id/"+name) || (threads && node.id.equals(name));
    }

    private String blocker(Snapshot tree) {
        if (tree==null) return "current_unavailable";
        if (!AccountMatch.find(tree.root,n -> id(n,"challenge_webview") || id(n,"challenge_screen") ||
            id(n,"security_challenge_screen") || id(n,"login_challenge_container")).isEmpty()) return "challenge";
        if (!AccountMatch.find(tree.root,n -> id(n,"login_username") || id(n,"login_password") ||
            id(n,"login_button") || id(n,"LoginScreen") || id(n,"login_screen") ||
            id(n,"login_screen_continue_with_ig_button")).isEmpty()) return "login_required";
        if (!AccountMatch.find(tree.root,n -> id(n,"alertTitle") || id(n,"alert_dialog") ||
            id(n,"igds_alert_dialog") || id(n,"dialog_root")).isEmpty()) return "current_unavailable";
        return "";
    }

    private AccountMatch.Node tab(Snapshot snapshot, boolean home) {
        String navigation=threads?"tabs_bottom_bar":"tab_bar";
        AccountMatch.Node bar=attached(snapshot.root,n -> id(n,navigation),this::profileLayout);
        String resource=threads?(home?"barcelona_tab_main_feed":"barcelona_tab_profile"):(home?"feed_tab":"profile_tab");
        return bar==null?null:only(bar,n -> id(n,resource));
    }

    private AccountMatch.Node sheet(Snapshot snapshot) {
        return AccountMatch.scope(snapshot.root,pkg,threads,fromProfile);
    }

    private AccountMatch.Node selector(Snapshot snapshot) {
        AccountMatch.Node pane=sheet(snapshot);
        return pane!=null?pane:fromSettings?settingsRoot(snapshot):null;
    }

    private static String labelHandle(AccountMatch.Node node) {
        String primary=AccountMatch.handle(node.text);
        String secondary=AccountMatch.handle(node.description);
        if (!node.text.trim().isEmpty() && primary.isEmpty() ||
            !node.description.trim().isEmpty() && secondary.isEmpty() ||
            !primary.isEmpty() && !secondary.isEmpty() && !primary.equals(secondary)) return "";
        return primary.isEmpty()?secondary:primary;
    }

    private boolean hasLabel(AccountMatch.Node field) {
        return !field.text.trim().isEmpty() || !field.description.trim().isEmpty();
    }

    private String headerHandle(AccountMatch.Node owner) {
        String name=hasLabel(owner)?labelHandle(owner):"";
        if (hasLabel(owner) && name.isEmpty()) return "";
        List<AccountMatch.Node> fields=AccountMatch.local(owner,field -> hasLabel(field) &&
            (id(field,"ig_text") || !threads && (id(field,"action_bar_title_text") ||
                id(field,"profile_header_username") || field.id.isEmpty() && !field.clickable && field.children.isEmpty())),
            AccountMatch::neutral);
        if (fields.size()>1 || threads && fields.isEmpty()) return "";
        if (fields.isEmpty()) return name;
        if (fields.get(0).clickable) return "";
        String field=labelHandle(fields.get(0));
        return !field.isEmpty() && (name.isEmpty() || name.equals(field)) ? field : "";
    }

    private String current(Snapshot tree) {return current(tree,false);}

    private AccountMatch.Node enclosingProfile(Snapshot tree, AccountMatch.Node control) {
        List<AccountMatch.Node> ancestors=new ArrayList<>();
        if (!path(tree.root,control,ancestors)) return null;
        for (int i=ancestors.size()-2;i>=0;i--) {
            AccountMatch.Node node=ancestors.get(i);
            if (id(node,"ProfileScreen") || id(node,"profile_screen") || id(node,"profile_root")) return node;
        }
        return null;
    }

    private String current(Snapshot tree, boolean checkSurface) {
        if (!blocker(tree).isEmpty() || sheet(tree)!=null || settingsMarker(tree)!=null ||
                !AccountMatch.local(tree.root,n -> id(n,"account_switcher_sheet") || id(n,"switch_accounts_sheet") ||
                    id(n,"account_switcher_bottom_sheet") || id(n,"profile_switcher_bottom_sheet"),this::profileLayout).isEmpty()) return "";
        AccountMatch.Node profile=tab(tree,false);
        if (profile==null || !tree.live(profile).isSelected()) return "";
        if (!threads) {
            AccountMatch.Node own=attached(tree.root,n -> id(n,"profile_header_edit_profile") || id(n,"edit_profile_button"),this::profileLayout);
            AccountMatch.Node title=attached(tree.root,n -> id(n,"action_bar_title"),this::profileLayout);
            if (own==null || title==null) return "";
            if (checkSurface) {
                AccountMatch.Node titleProfile=enclosingProfile(tree,title);
                if (titleProfile!=null && titleProfile!=enclosingProfile(tree,own)) return "";
            }
            return headerHandle(title);
        }
        AccountMatch.Node screen=attached(tree.root,n -> id(n,"ProfileScreen") && AccountMatch.layoutBlank(n),this::profileLayout);
        if (screen==null || attached(screen,n -> id(n,"profile_screen_profile_settings"),this::profileLayout)==null) return "";
        AccountMatch.Node usernameGroup=attached(screen,n -> id(n,"Username"),this::profileLayout);
        if (usernameGroup==null) return "";
        return headerHandle(usernameGroup);
    }

    private boolean agree(String event, boolean selection) throws Exception {
        JSONObject message=new JSONObject().put("event",event);
        if (selection) message.put("username",username);
        return (selection?"permit":"ok").equals(host.query(message));
    }

    private static boolean same(AccessibilityNodeInfo expected, AccessibilityNodeInfo live) {
        if (expected==null || live==null || !expected.equals(live)) return false;
        Rect a=new Rect(), b=new Rect();
        expected.getBoundsInScreen(a);
        live.getBoundsInScreen(b);
        return !a.isEmpty() && a.equals(b) && text(expected.getText()).equals(text(live.getText())) &&
            text(expected.getViewIdResourceName()).equals(text(live.getViewIdResourceName())) &&
            text(expected.getContentDescription()).equals(text(live.getContentDescription()));
    }

    private boolean eligible(Snapshot tree, AccessibilityNodeInfo node, int action) {
        if (node==null || !node.isEnabled() || !node.isVisibleToUser() || node.isEditable() ||
                node.getWindowId()!=tree.windowId || !pkg.equals(text(node.getPackageName()))) return false;
        if (action==AccessibilityNodeInfo.ACTION_SCROLL_FORWARD) return node.isScrollable();
        return action==AccessibilityNodeInfo.ACTION_LONG_CLICK?node.isLongClickable():node.isClickable();
    }

    private static boolean path(AccountMatch.Node root, AccountMatch.Node target, List<AccountMatch.Node> nodes) {
        nodes.add(root);
        if (root==target) return true;
        for (AccountMatch.Node child:root.children) if (path(child,target,nodes)) return true;
        nodes.remove(nodes.size()-1);
        return false;
    }

    private static boolean samePath(Snapshot before, AccountMatch.Node expected, Snapshot after, AccountMatch.Node actual) {
        List<AccountMatch.Node> a=new ArrayList<>(), b=new ArrayList<>();
        if (!path(before.root,expected,a) || !path(after.root,actual,b) || a.size()!=b.size()) return false;
        for (int i=0;i<a.size();i++) {
            AccountMatch.Node old=a.get(i), now=b.get(i);
            if (!old.id.equals(now.id) || !old.text.equals(now.text) || !old.description.equals(now.description) ||
                old.clickable!=now.clickable || old.scrollable!=now.scrollable || old.rowIndex!=now.rowIndex ||
                !before.live(old).equals(after.live(now))) return false;
        }
        return true;
    }

    private String action(Function<Snapshot,AccountMatch.Node> choice,int action,boolean selecting) throws Exception {
        String component=currentComponent();
        if (!activityBlocker(component).isEmpty()) return "not_tapped";
        Snapshot before=snapshot();
        if (!blocker(before).isEmpty()) return "not_tapped";
        AccountMatch.Node proof=choice.apply(before);
        AccessibilityNodeInfo expected=before.live(proof);
        if (!eligible(before,expected,action)) return "not_tapped";
        if (!agree(selecting?"switch_account_candidate":"switch_account_continue",selecting)) return "not_tapped";
        if (!component.equals(currentComponent())) return "not_tapped";
        Snapshot after=snapshot();
        if (!blocker(after).isEmpty() || after.windowId!=before.windowId) return "not_tapped";
        AccountMatch.Node fresh=choice.apply(after);
        AccessibilityNodeInfo live=after.live(fresh);
        if (!eligible(after,live,action) || !same(expected,live) || (selecting && !samePath(before,proof,after,fresh))) return "not_tapped";
        if (selecting && !component.equals(currentComponent())) return "not_tapped";
        return live.performAction(action)?"acted":"unconfirmed";
    }

    private boolean click(Function<Snapshot,AccountMatch.Node> choice) throws Exception {
        return action(choice,AccessibilityNodeInfo.ACTION_CLICK,false).equals("acted");
    }

    private Snapshot waitSheet(int checks) throws IOException {
        for (int i=0;i<checks;i++) {
            Snapshot view=snapshot();
            if (view!=null && sheet(view)!=null) return view;
            if (view!=null && !blocker(view).isEmpty()) return null;
            SystemClock.sleep(450);
        }
        return null;
    }

    private AccountMatch.Node settingsMarker(Snapshot tree) {
        return attached(tree.root,n -> id(n,"SettingsScreen") || id(n,"settings_screen") || id(n,"settings_activity"),this::profileLayout);
    }

    private AccountMatch.Node settingsRoot(Snapshot tree) {
        AccountMatch.Node marker=settingsMarker(tree);
        return marker!=null && AccountMatch.layoutBlank(marker)?marker:null;
    }

    private boolean switchText(AccountMatch.Node node) {
        if (id(node,"switch_accounts") || id(node,"switch_accounts_button")) return true;
        String label=node.text.trim().isEmpty()?node.description.trim():node.text.trim();
        for (String language:ThreadsLabels.LANGUAGES) {
            if (label.equalsIgnoreCase(ThreadsLabels.get("th:Switch accounts",language))) return true;
        }
        return "Switch accounts".equalsIgnoreCase(label) || "Переключить аккаунт".equalsIgnoreCase(label);
    }

    private AccountMatch.Node settingsSwitch(Snapshot view) {
        AccountMatch.Node settings=settingsRoot(view);
        if (settings==null) return null;
        return attached(settings,n -> n.clickable && (switchText(n) ||
            n.children.stream().anyMatch(child -> !child.clickable && switchText(child))),this::settingsLayout);
    }

    private boolean settingsTitle(AccountMatch.Node node) {
        String label=node.text.trim().isEmpty()?node.description.trim():node.text.trim();
        return label.matches("(?iu)^(Settings and activity|Settings and privacy|Settings|Настройки и действия|Настройки и конфиденциальность|Настройки)$");
    }

    private boolean options(AccountMatch.Node node) {
        return id(node,"action_bar_button_settings") || node.description.trim().matches(
            "(?iu)^(Options|Параметры|Настройки|Opsi|选项|Параметри)$");
    }

    private Snapshot openSelector(boolean settings) throws Exception {
        fromSettings=false;
        if (settings) {
            boolean opened=click(view -> {
                if (current(view).isEmpty()) return null;
                return attached(view.root,n -> threads?id(n,"profile_screen_profile_settings"):options(n),this::profileLayout);
            });
            if (!opened) return null;
            if (!threads) {
                for (int check=0;check<8;check++) {
                    SystemClock.sleep(450);
                    Snapshot view=snapshot();
                    if (!blocker(view).isEmpty()) return null;
                    if (settingsRoot(view)==null) continue;
                    if (click(tree -> {
                        AccountMatch.Node root=settingsRoot(tree);
                        return root==null?null:attached(root,n -> n.clickable && (settingsTitle(n) ||
                            n.children.stream().anyMatch(child -> !child.clickable && settingsTitle(child))),this::settingsLayout);
                    })) {
                        SystemClock.sleep(1000);
                        view=snapshot();
                    }
                    if (view!=null && settingsRoot(view)!=null) {fromSettings=true;return view;}
                }
                return null;
            }
            boolean ready=false;
            for (int check=0;check<20;check++) {
                Snapshot view=snapshot();
                if (!blocker(view).isEmpty()) return null;
                if (settingsRoot(view)!=null) {ready=true;break;}
                SystemClock.sleep(500);
            }
            if (!ready) return null;
            for (int attempt=0;attempt<7;attempt++) {
                SystemClock.sleep(attempt==0?650:950);
                if (click(this::settingsSwitch)) return waitSheet(22);
                if (attempt==6) break;
                String scrolled=action(view -> {
                    AccountMatch.Node settingsTree=settingsRoot(view);
                    return settingsTree==null?null:only(settingsTree,n -> n.scrollable);
                },AccessibilityNodeInfo.ACTION_SCROLL_FORWARD,false);
                if (!scrolled.equals("acted")) break;
            }
            return null;
        }
        fromProfile=action(view -> tab(view,false),AccessibilityNodeInfo.ACTION_LONG_CLICK,false).equals("acted");
        Snapshot found=waitSheet(threads?22:4);
        if (found!=null || threads) return found;
        for (String resource:new String[]{"action_bar_title_chevron","action_bar_title"}) {
            if (click(view -> current(view).isEmpty()?null:attached(view.root,n -> id(n,resource),this::profileLayout))) {
                fromProfile=true;
                found=waitSheet(5);
                if (found!=null) return found;
            }
        }
        fromProfile=false;
        return null;
    }

    private AccountMatch.Node target(Snapshot view) {
        List<AccountMatch.Node> rows=targets(view);
        return rows.size()==1?rows.get(0):null;
    }

    private List<AccountMatch.Node> targets(Snapshot view) {
        AccountMatch.Node pane=selector(view);
        if (fromSettings && pane==settingsRoot(view)) {
            return AccountMatch.local(pane,n -> (id(n,"settings_account_row") ||
                id(n,"settings_switch_account_row") || id(n,"account_switcher_profile_row")) &&
                username.equals(AccountMatch.safeInstagramRow(n,true)),this::settingsLayout);
        }
        return AccountMatch.switchRows(pane,threads,username);
    }

    private AccountMatch.Node scroller(Snapshot view) {
        AccountMatch.Node root=selector(view);
        return root!=null && (fromSettings || AccountMatch.scrollable(root))?only(root,n -> n.scrollable):null;
    }

    private void dismiss() throws Exception {
        click(view -> {
            AccountMatch.Node pane=sheet(view);
            if (pane==null) return null;
            return only(pane,n -> n.clickable && dismissLabel(n.description.trim()));
        });
    }

    private boolean dismissLabel(String label) {
        if (!threads) return "Dismiss".equals(label);
        for (String language:ThreadsLabels.LANGUAGES)
            if (label.equals(ThreadsLabels.get("th:Close sheet",language))) return true;
        return false;
    }

    private boolean home() throws Exception {
        Snapshot tree=snapshot();
        if (tree==null || !blocker(tree).isEmpty()) return false;
        AccountMatch.Node tab=tab(tree,true);
        if (tab!=null && tree.live(tab).isSelected()) return true;
        if (!click(view -> tab(view,true))) return false;
        for (int i=0;i<5;i++) {
            SystemClock.sleep(400);
            Snapshot afterward=snapshot();
            if (afterward==null || !blocker(afterward).isEmpty()) return false;
            AccountMatch.Node feed=tab(afterward,true);
            if (feed!=null && afterward.live(feed).isSelected()) return true;
        }
        return false;
    }

    private JSONObject receipt(String result) throws Exception {
        String component=currentComponent();
        String blocked=activityBlocker(component);
        if (!blocked.isEmpty()) return status(blocked);
        if (!username.equals(current(snapshot())) || !component.equals(currentComponent())) return status("unconfirmed");
        boolean returned;
        try {returned=home();} catch (Exception ignored) {returned=false;}
        return status(result).put("username",username).put("home",returned);
    }

    static final class ProfileObservation {
        final String handle;
        private final String component;
        private final int windowId;

        ProfileObservation(String handle, String component, int windowId) {
            this.handle=handle;
            this.component=component;
            this.windowId=windowId;
        }

        boolean matchesWindow(String currentComponent, int currentWindow) {
            return component.equals(currentComponent) && windowId==currentWindow;
        }

        boolean sameProfile(ProfileObservation other) {
            return other!=null && matchesWindow(other.component,other.windowId) && handle.equals(other.handle);
        }
    }

    private ProfileObservation confirmProfile(Snapshot observed, String component) throws IOException {
        String handle=current(observed,true);
        if (handle.isEmpty() || !component.equals(currentComponent())) return null;
        Snapshot fresh=snapshot(true);
        if (fresh==null || observed.windowId!=fresh.windowId || !handle.equals(current(fresh,true)) ||
                !component.equals(currentComponent())) return null;
        AccessibilityNodeInfo currentRoot=activeRoot();
        return currentRoot!=null && fresh.windowId==currentRoot.getWindowId() &&
            currentRoot.equals(fresh.live(fresh.root))
            ?new ProfileObservation(handle,component,fresh.windowId):null;
    }

    ProfileObservation readActiveProfile(boolean navigate) throws Exception {
        String component=currentComponent();
        if (!activityBlocker(component).isEmpty()) return null;
        Snapshot view=snapshot(true);
        if (!blocker(view).isEmpty()) return null;
        AccountMatch.Node profile=tab(view,false);
        if (profile!=null && view.live(profile).isSelected()) return confirmProfile(view,component);
        if (navigate && profile!=null && click(tree -> {
            AccountMatch.Node fresh=tab(tree,false);
            return fresh!=null && !tree.live(fresh).isSelected()?fresh:null;
        })) {
            for (int check=0;check<12;check++) {
                SystemClock.sleep(350);
                component=currentComponent();
                if (!activityBlocker(component).isEmpty()) return null;
                view=snapshot(true);
                if (!blocker(view).isEmpty()) return null;
                ProfileObservation confirmed=confirmProfile(view,component);
                if (confirmed!=null) return confirmed;
            }
        }
        return null;
    }

    private JSONObject execute(boolean settingsFirst, boolean verifyOnly) throws Exception {
        String component=currentComponent();
        if (component.isEmpty() || !agree("switch_account_continue",false)) return status("current_unavailable");
        String activityState=activityBlocker(component);
        if (!activityState.isEmpty()) return status(activityState);
        Snapshot view=snapshot();
        String blocked=blocker(view);
        if (!blocked.isEmpty()) return status(blocked);
        String active=current(view);
        if (active.isEmpty()) {
            click(tree -> tab(tree,false));
            for (int i=0;i<20;i++) {
                SystemClock.sleep(500);
                view=snapshot();
                blocked=blocker(view);
                if (!blocked.isEmpty()) return status(blocked);
                active=current(view);
                if (!active.isEmpty()) break;
            }
        }
        if (username.equals(active)) return receipt("already");
        if (active.isEmpty()) return status("current_unavailable");
        if (verifyOnly) return status("unconfirmed");

        view=openSelector(settingsFirst);
        if (view==null) {
            Snapshot page=snapshot();
            blocked=blocker(page);
            if (!blocked.isEmpty()) return status(blocked);
            if (settingsMarker(page)!=null && settingsRoot(page)==null) return status("selector_unavailable");
            if (current(page).isEmpty()) click(tree -> tab(tree,false));
            SystemClock.sleep(600);
            view=openSelector(!settingsFirst);
        }
        if (view==null) {
            blocked=blocker(snapshot());
            return status(blocked.isEmpty()?"selector_unavailable":blocked);
        }
        AccountMatch.Node initialScope=selector(view);
        int maxPage=threads?0:fromSettings?8:AccountMatch.handles(initialScope,false).size()>=5?2:1;
        for (int page=0;page<=maxPage;page++) {
            blocked=blocker(view);
            if (!blocked.isEmpty()) return status(blocked);
            AccountMatch.Node scope=selector(view);
            if (scope==null) return status("selector_unavailable");
            List<AccountMatch.Node> rows=targets(view);
            if (rows.size()>1) return status("ambiguous");
            if (rows.size()==1) {
                String choice=action(this::target,AccessibilityNodeInfo.ACTION_CLICK,true);
                if (!choice.equals("acted")) return status(choice);
                fromSettings=false;
                for (int attempt=0;attempt<6;attempt++) {
                    SystemClock.sleep(3000);
                    String activityIssue=activityBlocker(currentComponent());
                    if (!activityIssue.isEmpty()) return status(activityIssue);
                    Snapshot check=snapshot();
                    blocked=blocker(check);
                    if (!blocked.isEmpty()) return status(blocked);
                    if (username.equals(current(check))) return receipt("switched");
                    if (sheet(check)!=null && attempt==0) dismiss();
                    if (current(check).isEmpty() && click(tree -> tab(tree,false))) {
                        for (int read=0;read<5;read++) {
                            SystemClock.sleep(400);
                            check=snapshot();
                            blocked=blocker(check);
                            if (!blocked.isEmpty()) return status(blocked);
                            String actual=current(check);
                            if (username.equals(actual)) return receipt("switched");
                            if (!actual.isEmpty()) break;
                        }
                    }
                }
                return status("unconfirmed");
            }
            if (page>=maxPage || !action(this::scroller,AccessibilityNodeInfo.ACTION_SCROLL_FORWARD,false).equals("acted")) break;
            SystemClock.sleep(900);
            view=snapshot();
        }
        if (threads) dismiss();
        return status("not_found");
    }
}
