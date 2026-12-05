package local.matrih.plus.test;

import android.accessibilityservice.AccessibilityServiceInfo;
import android.app.UiAutomation;
import android.os.SystemClock;
import android.view.accessibility.AccessibilityNodeInfo;
import android.view.accessibility.AccessibilityWindowInfo;
import java.io.IOException;
import java.util.List;
import java.util.function.Predicate;
import org.json.JSONArray;
import org.json.JSONObject;
import local.matrih.plus.test.SelectedComments.Node;

/** The preview only visits the account's profile and reads its Following collection. */
final class UnfollowAllPhone {
    private static final long POLL_MS=450;
    private final UiAutomation ui;
    private final JSONObject request;
    private final FeedPost.Host host;
    private final AccountSwitch accounts;
    private final FollowingList following;
    private final String owner,pkg;
    private Scope graphScope;
    private boolean graphScopeLost;

    private UnfollowAllPhone(UiAutomation ui,JSONObject request,FeedPost.Host host) throws Exception {
        this.ui=ui;
        this.request=request;
        this.host=host;
        owner=request.getString("username");
        pkg=request.getString("package");
        String platform=request.getString("platform");
        if (!platform.matches("instagram|threads")||!owner.equals(ScrapeUsers.handle(owner))||owner.isEmpty())
            throw new IOException("Unconfirmed account");
        following=new FollowingList(platform.equals("threads"),owner);
        accounts=new AccountSwitch(ui,request,this::accountEvent);
    }

    static JSONObject run(UiAutomation ui,JSONObject request,FeedPost.Host host) throws Exception {
        AccessibilityServiceInfo service=ui.getServiceInfo();
        if (service==null) return new JSONObject().put("complete",false).put("reason","unavailable");
        int old=service.flags;
        service.flags|=AccessibilityServiceInfo.FLAG_RETRIEVE_INTERACTIVE_WINDOWS;
        ui.setServiceInfo(service);
        try {
            return new UnfollowAllPhone(ui,request,host).read();
        } finally {
            service.flags=old;
            ui.setServiceInfo(service);
        }
    }

    private String event(String event,JSONObject data) throws Exception {
        return host.query(data.put("event","unfollow_all_"+event).put("username",owner));
    }

    private void active() throws Exception {
        if (!"ok".equals(event("continue",new JSONObject()))) throw new IOException("Gathering stopped");
    }

    private String accountEvent(JSONObject fields) throws IOException {
        try {
            if (fields.getString("event").equals("switch_account_candidate"))
                return owner.equals(fields.getString("username"))?event("switch",new JSONObject()):"denied";
            active();
            return "ok";
        } catch (Exception stopped) {
            throw new IOException("Gathering stopped",stopped);
        }
    }

    private static final class Scope {
        final AccessibilityNodeInfo root;
        final String activity;
        final int window;

        Scope(AccessibilityNodeInfo root,String activity) {
            this.root=root;
            this.activity=activity;
            window=root.getWindowId();
        }

        boolean same(Scope other) {
            return other!=null&&window==other.window&&activity.equals(other.activity)&&root.equals(other.root);
        }
    }

    private Scope scope() throws IOException {
        String activity=accounts.currentComponent();
        if (activity.isEmpty()||activity.matches(".*\\.(?:ChallengeActivity|ModalActivity|LoginActivity|BloksSignedOutFragmentActivity)$"))
            return null;
        AccessibilityNodeInfo root=ui.getRootInActiveWindow();
        if (root==null||root.getWindowId()<0||!root.isVisibleToUser()||root.getPackageName()==null||
            !pkg.contentEquals(root.getPackageName())) return null;
        AccessibilityWindowInfo window=root.getWindow();
        return window!=null&&window.isActive()&&window.getType()==AccessibilityWindowInfo.TYPE_APPLICATION?
            new Scope(root,activity):null;
    }

    private boolean sameScope(Scope expected) {
        try {return expected.same(scope());}
        catch (IOException changed) {return false;}
    }

    private boolean sameActivity(Scope expected) {
        try {return expected.activity.equals(accounts.currentComponent());}
        catch (IOException changed) {return false;}
    }

    private static final class Frame {
        final Scope scope;
        final Node tree;

        Frame(Scope scope,Node tree) {
            this.scope=scope;
            this.tree=tree;
        }
    }

    private Frame frame() throws IOException {
        Scope captured=scope();
        if (captured==null||!sameScope(captured)) return null;
        SelectedCommentsPhone screen=new SelectedCommentsPhone(ui,pkg,captured.window,()->sameScope(captured),()->sameActivity(captured));
        Node tree=screen.root();
        if (tree==null||PostActions.blocked(tree)||!following.accountAgrees(tree)) return null;
        Node graph=following.ownedGraph(tree);
        Node ownership=screen.root(FollowingList::rowResource);
        if (ownership==null||PostActions.blocked(ownership)||!following.accountAgrees(ownership)||
            graph!=null&&!sameGraphLayout(graph,following.ownedGraph(ownership))) return null;
        for (Node evidence:following.ownerEvidence(ownership)) {
            if (!(evidence.identity instanceof AccessibilityNodeInfo)) return null;
            AccessibilityNodeInfo node=(AccessibilityNodeInfo)evidence.identity;
            if (!node.refresh()||!node.isVisibleToUser()||
                node.getWindowId()!=captured.window||!pkg.contentEquals(text(node.getPackageName()))||
                !evidence.text.equals(text(node.getText()))||!evidence.description.equals(text(node.getContentDescription()))) return null;
        }
        if (!sameScope(captured)||!sameActivity(captured)) return null;
        return new Frame(captured,tree);
    }

    private static String text(CharSequence value) {
        return value==null?"":value.toString();
    }

    private Frame waitFor(Predicate<Frame> ready,int polls,FollowingList.Coverage coverage) throws Exception {
        for (int attempt=0;attempt<polls;attempt++) {
            active();
            Frame frame=frame();
            if (observeGraph(frame,coverage)&&ready.test(frame)) return frame;
            if (graphScopeLost) return null;
            if (attempt+1<polls) SystemClock.sleep(POLL_MS);
        }
        return null;
    }

    private boolean observeGraph(Frame frame,FollowingList.Coverage coverage) {
        boolean own=frame!=null&&following.ownsGraph(frame.tree);
        if (graphScope!=null&&(!own||!graphScope.same(frame.scope))) graphScopeLost=true;
        if (graphScopeLost||!own) return false;
        if (graphScope==null) graphScope=frame.scope;
        coverage.observeRecommendations(following.recommendedInWindow(frame.tree));
        return true;
    }

    private boolean click(Node target) throws Exception {
        if (target==null||target.tap==null) return false;
        active();
        try {return target.tap.click();}
        catch (SelectedComments.StaleScreen changed) {return false;}
    }

    private static boolean samePane(FollowingList.Page start,FollowingList.Page current) {
        return current!=null&&sameNode(start.area,current.area)&&sameNode(start.pane,current.pane)&&
            sameNode(start.collection,current.collection);
    }

    private static boolean sameNode(Node before,Node after) {
        return after!=null&&before.id.equals(after.id)&&before.identity!=null&&before.identity.equals(after.identity);
    }

    private boolean sameGraphLayout(Node graph,Node fresh) {
        if (!sameNode(graph,fresh)) return false;
        List<Node> before=following.layoutEvidence(graph), after=following.layoutEvidence(fresh);
        if (before.size()!=after.size()) return false;
        for (int i=0;i<before.size();i++) {
            Node previous=before.get(i), live=after.get(i);
            if (!sameNode(previous,live)||previous.selected!=live.selected||previous.collectionRows!=live.collectionRows||
                (previous.scroll==null)!=(live.scroll==null)||
                !previous.text.equals(live.text)||!previous.description.equals(live.description)) return false;
        }
        return true;
    }

    private JSONObject read() throws Exception {
        FollowingList.Coverage coverage=new FollowingList.Coverage();
        active();
        AccountSwitch.ProfileObservation profile=accounts.readActiveProfile(true);
        if (profile!=null&&!owner.equals(profile.handle)) {
            JSONObject result=AccountSwitch.run(ui,request,this::accountEvent);
            if (!result.optString("status").matches("switched|already")) return finish(coverage,false,"wrong_owner");
            profile=accounts.readActiveProfile(true);
        }
        if (profile==null||!owner.equals(profile.handle)) return finish(coverage,false,"wrong_owner");
        Frame profileFrame=frame();
        if (profileFrame==null||!profile.matchesWindow(profileFrame.scope.activity,profileFrame.scope.window))
            return finish(coverage,false,"scope");
        if (following.graphVisible(profileFrame.tree)) return finish(coverage,false,"scope");
        Integer expected=following.profileCount(profileFrame.tree);
        active();
        if (!profile.sameProfile(accounts.readActiveProfile(false))) return finish(coverage,false,"wrong_owner");
        Node button=following.profileButton(profileFrame.tree);
        if (expected!=null&&expected<0||!click(button))
            return finish(coverage,false,"unavailable");
        Frame opened=waitFor(f->following.page(f.tree,expected)!=null||following.tabButton(f.tree)!=null,24,coverage);
        if (opened==null) return finish(coverage,false,graphScopeLost?"scope":"unavailable");
        if (following.page(opened.tree,expected)==null&&!click(following.tabButton(opened.tree)))
            return finish(coverage,false,"unavailable");

        Frame current=waitFor(f->following.page(f.tree,expected)!=null,24,coverage);
        if (current==null) return finish(coverage,false,graphScopeLost?"scope":"unavailable");
        FollowingList.Page initial=following.page(current.tree,expected);
        int stalled=0;
        while (current!=null) {
            FollowingList.Page page=following.page(current.tree,expected);
            if (!samePane(initial,page)) return finish(coverage,false,"scope");
            int previous=coverage.size();
            if (!coverage.append(page)) return finish(coverage,false,"incomplete");
            if (coverage.complete()) return confirmLastPage(page,expected,coverage);
            if (coverage.size()==previous) stalled++;
            else stalled=0;
            if (page.sectionEnd||page.scroller==null||stalled>=2) break;
            active();
            try {
                if (!page.scroller.scroll.click()) break;
            } catch (SelectedComments.StaleScreen changed) {
                return finish(coverage,false,"scope");
            }
            SystemClock.sleep(POLL_MS);
            current=waitFor(f->following.page(f.tree,expected)!=null,12,coverage);
        }
        return finish(coverage,false,graphScopeLost?"scope":"incomplete");
    }

    private JSONObject confirmLastPage(FollowingList.Page expectedPage,Integer total,FollowingList.Coverage coverage) throws Exception {
        for (int check=0;check<2;check++) {
            active();
            Frame captured=frame();
            if (!observeGraph(captured,coverage)) return finish(coverage,false,"scope");
            FollowingList.Page current=following.page(captured.tree,total);
            if (!coverage.complete()||!samePane(expectedPage,current)||!expectedPage.sameEntries(current))
                return finish(coverage,false,"changed");
        }
        return finish(coverage,true,"");
    }

    private JSONObject finish(FollowingList.Coverage coverage,boolean complete,String reason) throws Exception {
        List<String> names=coverage.names();
        for (int at=0;at<names.size();at+=100) {
            JSONObject chunk=new JSONObject().put("names",new JSONArray(names.subList(at,Math.min(at+100,names.size()))));
            if (!"ok".equals(event("names",chunk))) throw new IOException("Mac did not accept the read list");
        }
        JSONObject result=new JSONObject().put("complete",complete).put("reason",reason);
        if (coverage.total()!=null) result.put("total",coverage.total().longValue());
        return result;
    }
}
