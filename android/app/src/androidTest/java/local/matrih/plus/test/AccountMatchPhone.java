package local.matrih.plus.test;

import android.accessibilityservice.AccessibilityServiceInfo;
import android.app.UiAutomation;
import android.os.SystemClock;
import android.view.accessibility.AccessibilityNodeInfo;
import android.view.accessibility.AccessibilityWindowInfo;
import androidx.test.uiautomator.By;
import androidx.test.uiautomator.BySelector;
import androidx.test.uiautomator.UiDevice;
import androidx.test.uiautomator.UiObject2;
import androidx.test.uiautomator.Until;
import java.io.IOException;
import java.util.ArrayList;
import java.util.HashMap;
import java.util.List;
import java.util.Map;
import java.util.Set;
import java.util.TreeSet;
import java.util.regex.Pattern;
import org.json.JSONArray;
import org.json.JSONObject;

final class AccountMatchPhone {
    private final UiAutomation automation;
    private final UiDevice device;
    private final String pkg;
    private final boolean threads;
    private final int androidUser;
    private final boolean restoreInstagramProfile;
    private final FeedPost.Host host;
    private boolean openedFromProfile;
    private String metaOwner="";
    private MetaObservation openedMeta;

    private AccountMatchPhone(UiAutomation automation, UiDevice device, String pkg, boolean threads,
                              int androidUser, boolean keepAppOpen, FeedPost.Host host) {
        this.automation = automation;
        this.device = device;
        this.pkg = pkg;
        this.threads = threads;
        this.androidUser = androidUser;
        restoreInstagramProfile = !threads && keepAppOpen;
        this.host = host;
    }

    static JSONObject run(UiAutomation automation, UiDevice device, String pkg, String platform,
                          int androidUser, boolean keepAppOpen, FeedPost.Host host) throws Exception {
        if ((!platform.equals("threads") && !platform.equals("instagram")) || androidUser<0)
            throw new IOException("Wrong Android platform or profile");
        AccountMatchPhone match=new AccountMatchPhone(automation,device,pkg,platform.equals("threads"),
            androidUser,keepAppOpen,host);
        if (!match.restoreInstagramProfile) return match.scan();
        AccessibilityServiceInfo service=automation.getServiceInfo();
        if (service==null) throw new IOException("Instagram's active window not confirmed");
        int flags=service.flags;
        boolean temporary=(flags&AccessibilityServiceInfo.FLAG_RETRIEVE_INTERACTIVE_WINDOWS)==0;
        if (temporary) {
            service.flags|=AccessibilityServiceInfo.FLAG_RETRIEVE_INTERACTIVE_WINDOWS;
            automation.setServiceInfo(service);
        }
        try {
            return match.scan();
        } finally {
            if (temporary) {
                service.flags=flags;
                automation.setServiceInfo(service);
            }
        }
    }

    private static String string(CharSequence value) { return value == null ? "" : value.toString(); }

    static final class Snapshot {
        final Map<AccountMatch.Node, AccessibilityNodeInfo> sources = new HashMap<>();
        int visited, windowId=-1;
    }

    static AccountMatch.Node read(AccessibilityNodeInfo node, Snapshot snapshot, int depth, String pkg) throws IOException {
        return read(node,snapshot,depth,pkg,false);
    }

    static AccountMatch.Node read(AccessibilityNodeInfo node, Snapshot snapshot, int depth, String pkg,
                                  boolean redactInput) throws IOException {
        return read(node,snapshot,depth,pkg,redactInput,null);
    }

    static AccountMatch.Node read(AccessibilityNodeInfo node, Snapshot snapshot, int depth, String pkg,
                                  boolean redactInput, Integer windowId) throws IOException {
        if (node==null || !node.isVisibleToUser() || !pkg.equals(string(node.getPackageName())) ||
                (windowId!=null && node.getWindowId()!=windowId)) return null;
        if (depth > 52 || ++snapshot.visited > 2100) throw new IOException("The account selector tree is incomplete");
        List<AccountMatch.Node> children = new ArrayList<>();
        for (int index=0; index<node.getChildCount(); index++) {
            AccountMatch.Node child = read(node.getChild(index),snapshot,depth+1,pkg,redactInput,windowId);
            if (child!=null) children.add(child);
        }
        AccessibilityNodeInfo.CollectionInfo collection=node.getCollectionInfo();
        AccessibilityNodeInfo.CollectionItemInfo item=node.getCollectionItemInfo();
        boolean hidden=redactInput && (node.isEditable() || node.isPassword());
        AccountMatch.Node value = new AccountMatch.Node(string(node.getViewIdResourceName()),hidden?"":string(node.getText()),
            hidden?"":string(node.getContentDescription()), node.isEnabled() && node.isClickable(),
            node.isEnabled() && node.isScrollable(),item==null?-1:item.getRowIndex(),
            collection==null?-1:collection.getRowCount(),children);
        snapshot.sources.put(value,node);
        return value;
    }

    private BySelector resource(String name) {
        return threads ? By.res(Pattern.compile("^(?:"+Pattern.quote(pkg)+":id/)?"+Pattern.quote(name)+"$"))
            : By.res(pkg,name);
    }

    private UiObject2 unique(BySelector selector) {
        List<UiObject2> nodes = device.findObjects(selector);
        if (nodes.size()!=1 || !pkg.equals(nodes.get(0).getApplicationPackage())) return null;
        return nodes.get(0);
    }

    private void active() throws Exception {
        if (!"ok".equals(host.query(new JSONObject().put("event","match_accounts_continue"))))
            throw new IOException("Comparison stopped");
    }

    private boolean click(BySelector selector, boolean hold) throws Exception {
        UiObject2 control = unique(selector);
        if (control==null || !control.isEnabled() || !pkg.equals(device.getCurrentPackageName())) return false;
        active();
        if (hold) control.longClick(); else control.click();
        return true;
    }

    private AccountMatch.Node scope(Snapshot snapshot) throws IOException {
        return AccountMatch.scope(readWindow(snapshot),pkg,threads,openedFromProfile);
    }

    private AccountMatch.Node readWindow(Snapshot snapshot) throws IOException {
        AccessibilityNodeInfo root=automation.getRootInActiveWindow();
        if (root==null || (restoreInstagramProfile && !activeApplicationWindow(root))) return null;
        snapshot.windowId=root.getWindowId();
        return read(root,snapshot,0,pkg,false,snapshot.windowId);
    }

    private boolean activeApplicationWindow(AccessibilityNodeInfo root) {
        if (root==null || !root.isVisibleToUser() || !pkg.equals(string(root.getPackageName()))) return false;
        AccessibilityWindowInfo window=root.getWindow();
        return window!=null && window.isActive() && window.getType()==AccessibilityWindowInfo.TYPE_APPLICATION;
    }

    private String metaHandle(AccountMatch.Node window) {
        return AccountMatch.metaPickerHandle(window,pkg,threads,metaOwner);
    }

    private static final class MetaObservation {
        final String handle;
        final int windowId;
        final AccessibilityNodeInfo dismiss;

        MetaObservation(String handle, int windowId, AccessibilityNodeInfo dismiss) {
            this.handle=handle;
            this.windowId=windowId;
            this.dismiss=dismiss;
        }

        boolean sameProfile(MetaObservation next) {
            return next!=null && windowId==next.windowId && handle.equals(next.handle);
        }
    }

    private MetaObservation observeMeta() throws IOException {
        Snapshot snapshot=new Snapshot();
        return observeMeta(readWindow(snapshot),snapshot);
    }

    private MetaObservation observeMeta(AccountMatch.Node window, Snapshot snapshot) {
        String handle=metaHandle(window);
        if (handle==null || snapshot.windowId<0) return null;
        List<AccountMatch.Node> controls=AccountMatch.find(window,n -> n.clickable && n.description.trim().equals("Dismiss"));
        if (controls.size()!=1) return null;
        AccessibilityNodeInfo dismiss=snapshot.sources.get(controls.get(0));
        return dismiss==null ? null : new MetaObservation(handle,snapshot.windowId,dismiss);
    }

    private String profileOwner() throws Exception {
        JSONObject request=new JSONObject().put("package",pkg).put("platform",threads?"threads":"instagram")
            .put("username","").put("open",false);
        JSONObject result=(JSONObject)ProfileReader.run(automation,request,node -> false);
        return AccountMatch.handle(result.optString("mismatch"));
    }

    private String instagramComponent() throws IOException {
        String component=AccountSwitch.activeComponent(DeviceDiagnostic.activityDump(automation),pkg,androidUser);
        if (component.isEmpty() || component.endsWith(".ChallengeActivity") || component.endsWith(".ModalActivity")
                || component.endsWith(".BloksSignedOutFragmentActivity"))
            throw new IOException("Active Instagram profile not confirmed");
        return component;
    }

    private boolean waitForInstagramProfile(MetaObservation chooser, String component) throws Exception {
        for (int attempt=0;attempt<6;attempt++) {
            if (!component.equals(instagramComponent()))
                throw new IOException("Instagram window changed when selector closed");
            AccessibilityNodeInfo before=automation.getRootInActiveWindow();
            if (activeApplicationWindow(before)) {
                String owner=profileOwner();
                if (!owner.isEmpty()) {
                    if (!chooser.handle.equals(owner))
                        throw new IOException("After the closure of the selector opened another Instagram profile");
                    if (!component.equals(instagramComponent()))
                        throw new IOException("Instagram window changed when selector closed");
                    AccessibilityNodeInfo after=automation.getRootInActiveWindow();
                    if (activeApplicationWindow(after) && after.equals(before)) return true;
                }
            }
            SystemClock.sleep(200);
        }
        return false;
    }

    private MetaObservation sameChooser(MetaObservation expected, String component) throws IOException {
        MetaObservation current=confirmChooser(expected);
        if (restoreInstagramProfile) {
            AccessibilityNodeInfo dismiss=current.dismiss;
            if (!dismiss.refresh() || !activeApplicationWindow(dismiss) ||
                    dismiss.getWindowId()!=current.windowId || !dismiss.isEnabled() || !dismiss.isClickable() ||
                    !string(dismiss.getContentDescription()).trim().equals("Dismiss"))
                throw new IOException("Account selector changed before closing");
            if (!component.equals(instagramComponent()))
                throw new IOException("Instagram window changed when selector closed");
            current=confirmChooser(current);
            AccessibilityNodeInfo root=automation.getRootInActiveWindow();
            if (!activeApplicationWindow(root) || root.getWindowId()!=current.windowId)
                throw new IOException("Account selector changed before closing");
        }
        return current;
    }

    private MetaObservation confirmChooser(MetaObservation expected) throws IOException {
        MetaObservation current=observeMeta();
        if (!expected.sameProfile(current) || !expected.dismiss.equals(current.dismiss))
            throw new IOException("Account selector changed before closing");
        return current;
    }

    private void dismissMeta(MetaObservation confirmed) throws Exception {
        String component=restoreInstagramProfile?instagramComponent():"";
        active();
        if (restoreInstagramProfile && !component.equals(instagramComponent()))
            throw new IOException("Instagram window changed when selector closed");
        MetaObservation fresh=sameChooser(confirmed,component);
        fresh.dismiss.performAction(AccessibilityNodeInfo.ACTION_CLICK);
        if (!restoreInstagramProfile || waitForInstagramProfile(fresh,component)) return;

        active();
        if (!component.equals(instagramComponent()))
            throw new IOException("Instagram window changed when selector closed");
        sameChooser(fresh,component);
        if (!device.pressBack() || !waitForInstagramProfile(fresh,component))
            throw new IOException("I couldn’t get back to my Instagram profile");
    }

    private boolean waitForSheet(int attempts) throws IOException {
        for (int check=0; check<attempts; check++) {
            Snapshot snapshot=new Snapshot();
            AccountMatch.Node window=readWindow(snapshot);
            if (AccountMatch.scope(window,pkg,threads,openedFromProfile)!=null) return true;
            openedMeta=observeMeta(window,snapshot);
            if (openedMeta!=null) return true;
            SystemClock.sleep(450);
        }
        return false;
    }

    private Pattern labels(String key, boolean exact) {
        List<String> values = new ArrayList<>();
        for (String language : ThreadsLabels.LANGUAGES) values.add(Pattern.quote(ThreadsLabels.get(key,language)));
        String group="(?:"+String.join("|",values)+")";
        return Pattern.compile(exact ? "^"+group+"$" : ".*"+group+".*");
    }

    private boolean open() throws Exception {
        if (waitForSheet(2)) return true;
        String id=threads ? "barcelona_tab_profile" : "profile_tab";
        device.wait(Until.hasObject(resource(id)),10000L);
        String owner=profileOwner();
        if (owner.isEmpty() && click(resource(id),false)) {
            for (int attempt=0;attempt<14 && owner.isEmpty();attempt++) {
                SystemClock.sleep(450);
                owner=profileOwner();
            }
        }
        if (!click(resource(id),true)) return false;
        openedFromProfile=true;
        metaOwner=owner;
        if (waitForSheet(threads ? 22 : 10)) return true;
        openedFromProfile=false;
        metaOwner="";
        if (!click(resource(id),false)) return false;
        if (threads) {
            if (!device.wait(Until.hasObject(resource("ProfileScreen")),10000L) ||
                !click(resource("profile_screen_profile_settings"),false) ||
                !device.wait(Until.hasObject(resource("SettingsScreen")),10000L)) return false;
            for (int attempt=0;attempt<=6;attempt++) {
                BySelector action=resource("ig_text").text(labels("th:Switch accounts",false));
                if (device.wait(Until.hasObject(action),2000L) && click(action,false)) return waitForSheet(22);
                if (attempt==6) break;
                UiObject2 settings=unique(resource("SettingsScreen"));
                if (settings==null || !pkg.equals(device.getCurrentPackageName())) return false;
                int x=device.getDisplayWidth()/2, height=device.getDisplayHeight();
                active();
                device.swipe(x,height*4/5,x,height/5,25);
                SystemClock.sleep(1000);
            }
        } else {
            for (String fallback : new String[]{"action_bar_title_chevron","action_bar_title"}) {
                BySelector candidate=resource(fallback);
                if (device.wait(Until.hasObject(candidate),2000L) && click(candidate,false)) {
                    openedFromProfile=true;
                    if (waitForSheet(10)) return true;
                    openedFromProfile=false;
                }
            }
        }
        return false;
    }

    private AccessibilityNodeInfo scroller(AccountMatch.Node scope, Snapshot snapshot) {
        if (scope.scrollable) return snapshot.sources.get(scope);
        for (AccountMatch.Node child : scope.children) {
            AccessibilityNodeInfo view=scroller(child,snapshot);
            if (view!=null) return view;
        }
        return null;
    }

    private JSONObject scan() throws Exception {
        if (!open()) throw new IOException("Selector of incoming accounts did not open");
        MetaObservation meta=openedMeta;
        if (meta!=null) {
            active();
            SystemClock.sleep(450);
            MetaObservation confirmed=observeMeta();
            if (!meta.sameProfile(confirmed))
                throw new IOException("Account Selector Changed During Reading");
            dismissMeta(confirmed);
            // The shared chooser does not prove that every signed-in profile was visible.
            return new JSONObject().put("handles",new JSONArray().put(meta.handle)).put("complete",false);
        }
        Set<String> observed = new TreeSet<>();
        Set<String> previous = null;
        boolean complete=false;
        for (int page=0;page<8;page++) {
            active();
            Snapshot snapshot = new Snapshot();
            AccountMatch.Node root = scope(snapshot);
            if (root==null) throw new IOException("Account selector closed during reading");
            Set<String> visible = AccountMatch.handles(root,threads);
            if (visible.isEmpty()) {
                SystemClock.sleep(600);
                Snapshot fresh = new Snapshot();
                AccountMatch.Node loaded = scope(fresh);
                if (loaded==null || AccountMatch.handles(loaded,threads).isEmpty())
                    throw new IOException("There are no confirmed accounts in the selector");
                root=loaded;
                snapshot=fresh;
                visible=AccountMatch.handles(root,threads);
            }
            observed.addAll(visible);
            if (AccountMatch.complete(root,threads,observed)) {complete=true;break;}
            if (visible.equals(previous)) break;
            previous=visible;
            if (!AccountMatch.scrollable(root)) break;
            AccessibilityNodeInfo scroll=scroller(root,snapshot);
            if (scroll==null || !scroll.refresh() || !pkg.equals(string(scroll.getPackageName())) ||
                !scroll.isScrollable() || !pkg.equals(device.getCurrentPackageName())) break;
            active();
            if (!scroll.performAction(AccessibilityNodeInfo.ACTION_SCROLL_FORWARD)) break;
            SystemClock.sleep(700);
        }
        String close = threads ? "th:Close sheet" : "Dismiss";
        BySelector dismiss = threads ? By.desc(labels(close,true)) : By.desc(close);
        click(dismiss,false);
        return new JSONObject().put("handles",new JSONArray(observed)).put("complete",complete);
    }
}
