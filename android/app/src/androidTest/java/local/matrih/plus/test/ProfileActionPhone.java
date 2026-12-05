package local.matrih.plus.test;

import android.accessibilityservice.AccessibilityServiceInfo;
import android.app.UiAutomation;
import android.os.SystemClock;
import android.view.accessibility.AccessibilityNodeInfo;
import android.view.accessibility.AccessibilityWindowInfo;
import androidx.test.uiautomator.UiDevice;
import java.io.IOException;
import java.util.LinkedHashSet;
import java.util.List;
import java.util.function.Predicate;
import org.json.JSONArray;
import org.json.JSONObject;

import local.matrih.plus.test.SelectedComments.Node;
import local.matrih.plus.test.ProfileAction.Profile;
import local.matrih.plus.test.ProfileAction.State;

final class ProfileActionPhone {
    private final UiAutomation ui;
    private final UiDevice device;
    private final FeedPost.Host host;
    private final JSONObject request;
    private final AccountSwitch accounts;
    private final String pkg, owner, target, operation;
    private final boolean threads, follow, verify;
    private boolean actorWasVisible;

    private ProfileActionPhone(UiAutomation ui, UiDevice device, JSONObject request, FeedPost.Host host) throws Exception {
        this.ui=ui; this.device=device; this.request=request; this.host=host;
        pkg=request.getString("package"); owner=request.getString("username"); target=request.getString("recipient");
        operation=request.getString("operation");
        threads=request.getString("platform").equals("threads");
        follow=operation.equals("follow"); verify=request.getBoolean("verify");
        if (!follow && !operation.equals("unfollow") || owner.equals(target) || !target.equals(ProfileAction.handle(target)) || target.isEmpty())
            throw new IOException("Incorrect Purpose for Follow or Unfollow");
        accounts=new AccountSwitch(ui,request,this::accountEvent);
    }

    static String run(UiAutomation ui, UiDevice device, JSONObject request, FeedPost.Host host) throws Exception {
        AccessibilityServiceInfo service=ui.getServiceInfo();
        if (service==null) return "profile_unavailable";
        int oldFlags=service.flags;
        if ((oldFlags&AccessibilityServiceInfo.FLAG_RETRIEVE_INTERACTIVE_WINDOWS)!=0)
            return new ProfileActionPhone(ui,device,request,host).run();
        service.flags|=AccessibilityServiceInfo.FLAG_RETRIEVE_INTERACTIVE_WINDOWS;
        ui.setServiceInfo(service);
        try {return new ProfileActionPhone(ui,device,request,host).run();}
        finally {service.flags=oldFlags; ui.setServiceInfo(service);}
    }

    private String event(String name,String permit,String outcome) throws Exception {
        JSONObject frame=new JSONObject().put("event","profile_action_"+name).put("owner",owner)
            .put("recipient",target).put("operation",operation);
        if (permit!=null) frame.put("permit",permit);
        if (outcome!=null) frame.put("outcome",outcome);
        return host.query(frame);
    }

    private void ack(String name,String permit,String outcome) throws Exception {
        if (!"ok".equals(event(name,permit,outcome))) throw new IOException("Mac confirms step of task");
    }

    private void active() throws Exception {ack("continue",null,null);}

    private String accountEvent(JSONObject fields) throws IOException {
        try {
            if (fields.getString("event").equals("switch_account_candidate"))
                return owner.equals(fields.getString("username"))&&!verify?event("switch",null,null):"denied";
            active();
            return "ok";
        } catch (Exception error) {throw new IOException("Perpetrator no longer confirmed",error);}
    }

    private static final class Scope {
        final String component;
        final AccessibilityNodeInfo root;
        final int window;
        Scope(String component,AccessibilityNodeInfo root) {this.component=component;this.root=root;window=root.getWindowId();}
        boolean sameWindow(Scope other) {return other!=null && window==other.window && component.equals(other.component);}
        boolean same(Scope other) {return sameWindow(other) && root.equals(other.root);}
    }

    private Scope scope() throws IOException {
        String component=accounts.currentComponent();
        if (component.isEmpty() || component.matches(".*\\.(?:ChallengeActivity|ModalActivity|LoginActivity|BloksSignedOutFragmentActivity)$")) return null;
        AccessibilityNodeInfo root=ui.getRootInActiveWindow();
        if (root==null || !root.isVisibleToUser() || root.getWindowId()<0 || !pkg.contentEquals(root.getPackageName()==null?"":root.getPackageName())) return null;
        AccessibilityWindowInfo window=root.getWindow();
        return window!=null && window.getType()==AccessibilityWindowInfo.TYPE_APPLICATION && window.isActive()?new Scope(component,root):null;
    }

    private boolean same(Scope expected) {
        try {return expected.same(scope());}
        catch (IOException changed) {return false;}
    }

    private boolean sameActivity(Scope expected) {
        try {return expected.component.equals(accounts.currentComponent());}
        catch (IOException changed) {return false;}
    }

    private static final class View {
        final Scope scope;
        final Node tree;
        View(Scope scope,Node tree) {this.scope=scope;this.tree=tree;}
    }

    private View view() throws IOException {
        Scope current=scope();
        if (current==null) return null;
        if (!same(current)) return null;
        Node tree=new SelectedCommentsPhone(ui,pkg,current.window,()->same(current),()->sameActivity(current)).root();
        if (tree==null || !ProfileAction.local(tree,n->n.is("challenge_webview","challenge_screen",
            "security_challenge_screen","two_factor_authentication_input","two_factor_authentication_code","login_username","login_password"),n->false).isEmpty()) return null;
        if (!ProfileAction.actorAgrees(tree,owner,actorWasVisible)) return null;
        actorWasVisible|=ProfileAction.actorVisible(tree);
        return new View(current,tree);
    }

    private View waitFor(Predicate<View> expected,int polls) throws Exception {
        return waitFor(expected, polls, null);
    }

    private View waitFor(Predicate<View> expected, int polls, Scope continuity) throws Exception {
        for (int i=0;i<polls;i++) {
            active();
            View current=view();
            if (continuity != null && (current == null || !continuity.sameWindow(current.scope))) return null;
            if (current!=null && expected.test(current)) return current;
            if (i+1<polls) SystemClock.sleep(450);
        }
        return null;
    }

    private Node ownNode(Node root,Predicate<Node> condition) {
        return ProfileAction.unique(ProfileAction.local(root,condition,n->n.id.toLowerCase(java.util.Locale.ROOT).matches(".*(?:recommend|suggested).*")));
    }

    private Node searchButton(View view) {
        if (!threads) return ownNode(view.tree,n->n.is("search_tab"));
        Node home=ownNode(view.tree,n->n.is("MainFeedScreen"));
        return home==null?null:ownNode(home,n->n.is("main_feed_search_button"));
    }

    private boolean nav(Node control) throws Exception {
        if (control==null || control.tap==null) return false;
        active();
        try {return control.tap.click();}
        catch (SelectedComments.StaleScreen changed) {return false;}
    }

    private static boolean accountsTab(Node control) {
        return control.is("accounts_tab","search_accounts_tab","search_tab_accounts","people_tab","search_people_tab") ||
            control.is("TabHeaderItem","search_tab_button") && (control.text+" "+control.description).trim()
                .matches("(?iu)accounts|people|аккаунты|люди|профілі|akun|账号|帳號");
    }

    private enum Search { OPENED, ANSWERED, UNANSWERED, UNAVAILABLE }

    private Search search() throws Exception {
        View start=view();
        if (start==null) return Search.UNAVAILABLE;
        if (threads && ProfileAction.searchInput(start.tree,true)==null && searchButton(start)==null) {
            if (!nav(ownNode(start.tree,n->n.is("barcelona_tab_main_feed")))) return Search.UNAVAILABLE;
        }
        View initial=waitFor(frame->ProfileAction.searchInput(frame.tree,threads)!=null||searchButton(frame)!=null,20);
        if (initial==null) return Search.UNAVAILABLE;
        if (ProfileAction.searchInput(initial.tree,threads)==null && !nav(searchButton(initial))) return Search.UNAVAILABLE;
        View typing=waitFor(frame->ProfileAction.searchInput(frame.tree,threads)!=null,20);
        if (typing==null) return Search.UNAVAILABLE;
        Node editor=ProfileAction.searchInput(typing.tree,threads);
        if (!target.equals(ProfileAction.handle(editor.text))) {
            active();
            if (editor.input==null || !editor.input.set(target)) return Search.UNAVAILABLE;
        }
        if (!threads) {
            active();
            View typed=view();
            Node field=typed==null?null:ProfileAction.searchInput(typed.tree,false);
            if (field==null || !target.equals(ProfileAction.handle(field.text)) || !device.pressEnter()) return Search.UNAVAILABLE;
        }
        boolean selected=false, answered=false;
        for (int attempt=0;attempt<(threads?8:24);attempt++) {
            if (threads) SystemClock.sleep(2000);
            active();
            View ready=view();
            if (ready!=null) {
                Node input=ProfileAction.searchInput(ready.tree,threads);
                Node result=ProfileAction.searchRow(ready.tree,input,target,threads);
                if (result!=null) return nav(result)?Search.OPENED:Search.UNAVAILABLE;
                answered|=threads && ProfileAction.searchAnswered(ready.tree,input,target);
                Node tabs=ownNode(ready.tree,n->n.is("search_filter_tabs","search_results_tabs","search_tabs","TabHeader"));
                if (!selected && input!=null && target.equals(ProfileAction.handle(input.text)) && tabs!=null) {
                    Node people=ownNode(tabs,ProfileActionPhone::accountsTab);
                    if (people!=null) selected=nav(people);
                }
            }
            if (!threads) SystemClock.sleep(450);
        }
        return answered?Search.ANSWERED:Search.UNANSWERED;
    }

    private Profile target(View view) {
        Profile profile=ProfileAction.profile(view.tree,threads);
        return profile!=null && profile.handle.equals(target)?profile:null;
    }

    private String changed(Profile profile) {
        if (profile==null) return null;
        if (follow && profile.state==State.REQUESTED) return "requested";
        return profile.state==(follow?State.FOLLOWING:State.FOLLOW)?"confirmed":null;
    }

    private String readback(View opened) throws Exception {
        for (int poll=0;poll<16;poll++) {
            active();
            View fresh=view();
            if (fresh==null || !opened.scope.sameWindow(fresh.scope)) return null;
            Profile profile=target(fresh);
            if (profile==null || profile.state==null) return null;
            if (!ProfileAction.hasDialog(fresh.tree)) {
                String outcome=changed(profile);
                if (outcome!=null) return outcome;
            }
            if (poll+1<16) SystemClock.sleep(450);
        }
        return null;
    }

    private String afterTap(View opened,String permit) throws Exception {
        for (int poll=0;poll<16;poll++) {
            active();
            View fresh=view();
            if (fresh==null || !opened.scope.sameWindow(fresh.scope)) return "uncertain";
            Profile profile=target(fresh);
            if (profile==null || profile.state==null) return "uncertain";
            if (ProfileAction.hasDialog(fresh.tree)) {
                Node confirmation=follow || profile.state!=State.FOLLOWING?null:ProfileAction.confirmation(fresh.tree,profile,target);
                if (confirmation==null) return "uncertain";
                ack("confirm",permit,null);
                active();
                try {if (!confirmation.tap.click()) return "uncertain";}
                catch (SelectedComments.StaleScreen changed) {return "uncertain";}
                String outcome=readback(opened);
                if (outcome==null) return "uncertain";
                ack("result",permit,outcome);
                return "done";
            }
            String outcome=changed(profile);
            if (outcome!=null) {
                ack("result",permit,outcome);
                return "done";
            }
            if (poll+1<16) SystemClock.sleep(450);
        }
        return "uncertain";
    }

    private boolean verifyOwner() throws Exception {
        active();
        AccountSwitch.ProfileObservation actual=accounts.readActiveProfile(true);
        if (actual!=null && !owner.equals(actual.handle) && !verify) {
            JSONObject response=AccountSwitch.run(ui,request,this::accountEvent);
            if (!response.optString("status").matches("switched|already")) return false;
            actual=accounts.readActiveProfile(true);
        }
        if (actual==null || !owner.equals(actual.handle)) return false;
        Scope actor=scope();
        return actor!=null && actual.matchesWindow(actor.component,actor.window);
    }

    private String openProfile() throws Exception {
        if (request.getString("access_method").equals("direct")) ack("navigate",null,null);
        else {
            Search found=search();
            if (found==Search.UNANSWERED && threads && !verify) {
                ack("restart",null,null);
                actorWasVisible=false;
                if (!verifyOwner()) return "wrong_owner";
                found=search();
            }
            if (found!=Search.OPENED) return "profile_unavailable";
        }
        return null;
    }

    static String prepareCampaignMessage(UiAutomation ui, UiDevice device, JSONObject request, FeedPost.Host host) throws Exception {
        ProfileActionPhone phone = new ProfileActionPhone(ui, device, request, host);
        if (!phone.verifyOwner()) return "wrong_owner";
        String failure = phone.openProfile();
        if (failure != null) return failure;
        View opened = phone.waitFor(view -> phone.target(view) != null && !ProfileAction.hasDialog(view.tree), 23);
        if (opened == null) return "profile_unavailable";
        if (!phone.threads && !phone.nav(ProfileAction.messageButton(phone.target(opened)))) return "dialog_mismatch";
        return null;
    }

    static JSONObject campaignPosts(UiAutomation ui, UiDevice device, JSONObject request, FeedPost.Host host) throws Exception {
        AccessibilityServiceInfo service = ui.getServiceInfo();
        if (service == null) return new JSONObject().put("status", "profile_unavailable");
        int flags = service.flags;
        service.flags |= AccessibilityServiceInfo.FLAG_RETRIEVE_INTERACTIVE_WINDOWS;
        ui.setServiceInfo(service);
        try {
            return new ProfileActionPhone(ui, device, request, host).scanCampaignPosts();
        } finally {
            service.flags = flags;
            ui.setServiceInfo(service);
        }
    }

    private JSONObject scanCampaignPosts() throws Exception {
        int skip = request.getInt("skip"), max = request.getInt("max");
        if (skip < 0 || skip > 8 || max < 1 || max > 50) throw new IOException("Incorrect boundaries of the list of publications");
        if (!verifyOwner()) return new JSONObject().put("status", "wrong_owner");
        String failure = openProfile();
        if (failure != null) return new JSONObject().put("status", failure);
        View opened = waitFor(view -> target(view) != null && !ProfileAction.hasDialog(view.tree)
            && PostActions.campaignProfileOnly(view.tree), 23);
        if (opened == null) return new JSONObject().put("status", "profile_unavailable");
        Profile profile = target(opened);
        Predicate<Node> unrelated = n -> n.id.toLowerCase(java.util.Locale.ROOT)
            .matches(".*(?:recommend|suggested|repost|quote|reply).*" );
        if (!threads) {
            Node tab = ProfileAction.unique(ProfileAction.local(profile.scope,
                n -> n.is("profile_tab_icon_view") && (n.selected || n.text.trim().matches("(?iu)posts|публикации") ||
                    n.description.trim().matches("(?iu)posts|публикации")), unrelated));
            if (tab != null && !tab.selected && !nav(tab)) return new JSONObject().put("status", "profile_unavailable");
        }
        View ready = waitFor(view -> {
            Profile current = target(view);
            return current != null && !ProfileAction.hasDialog(view.tree) && PostActions.campaignProfileOnly(view.tree)
                && !profilePostRows(current.scope, unrelated).isEmpty();
        }, 12);
        if (ready == null) return new JSONObject().put("status", "post_unavailable");
        List<Node> rows = profilePostRows(target(ready).scope, unrelated);
        Node selected = campaignTile(rows, skip, threads);
        if (selected == null) return new JSONObject().put("status", "post_unavailable");
        String expected = PostActions.campaignRowCode(selected, threads);
        if (expected == null || !nav(selected))
            return new JSONObject().put("status", "post_unavailable");

        LinkedHashSet<String> seen = new LinkedHashSet<>();
        JSONArray posts = new JSONArray();
        Scope publicationScope = null;
        for (int position = 0; position < max; position++) {
            String expectedCode = position == 0 ? expected : "";
            View post = waitFor(view -> {
                String code = PostActions.campaignPostCode(view.tree, target, threads);
                return !code.isEmpty() && !seen.contains(code) && (expectedCode.isEmpty() || expectedCode.equals(code));
            }, 12, publicationScope);
            if (post == null) break;
            String code = PostActions.campaignPostCode(post.tree, target, threads);
            seen.add(code);
            posts.put(code);
            if (position + 1 == max) break;
            publicationScope = post.scope;
            active();
            if (!same(post.scope)) break;
            int width = device.getDisplayWidth(), height = device.getDisplayHeight();
            if (!device.swipe(width / 2, height * 3 / 4, width / 2, height / 3, 25)) break;
        }
        return new JSONObject().put("status", posts.length() > 0 ? "observed" : "post_unavailable").put("codes", posts);
    }

    static Node campaignTile(List<Node> tiles, int skip, boolean linear) {
        if (skip < 0 || skip >= tiles.size()) return null;
        int lastRow = 0, lastPosition = 0;
        for (int position = 0; position <= skip; position++) {
            int row = tiles.get(position).rowIndex;
            if (row < 0) continue;
            // Instagram collection metadata indexes grid rows, not individual tiles.
            if (linear ? row != position : row < lastRow || row - lastRow > position - lastPosition) return null;
            lastRow = row;
            lastPosition = position;
        }
        return tiles.get(skip);
    }

    private List<Node> profilePostRows(Node scope, Predicate<Node> unrelated) {
        return ProfileAction.local(scope, n -> !unrelated.test(n) && (threads ? n.is("FeedPostRow") : n.is("preview_clip_thumbnail")),
            n -> unrelated.test(n) || (threads ? n.is("FeedPostRow") : n.is("preview_clip_thumbnail")));
    }

    private String run() throws Exception {
        if (!verifyOwner()) return "wrong_owner";
        String failure = openProfile();
        if (failure != null) return failure;

        View opened=waitFor(frame->{Profile current=target(frame);return current!=null&&current.state!=null;},23);
        if (opened==null || ProfileAction.hasDialog(opened.tree)) return "profile_unavailable";
        Profile profile=target(opened);
        if (verify) {
            String outcome=readback(opened);
            if (outcome==null) return "uncertain";
            ack("readback",null,outcome);
            return "done";
        }
        if (profile.state==State.REQUESTED || changed(profile)!=null) {
            ack("observe",null,profile.state==State.REQUESTED?"pending_before":"already");
            return "done";
        }
        if (profile.control.tap==null) return "profile_unavailable";
        String permit=event("permit",null,null);
        if (permit==null || !permit.matches("[a-f0-9-]{36}")) return "screen_changed";
        active();
        try {if (!profile.control.tap.click()) return "uncertain";}
        catch (SelectedComments.StaleScreen drift) {
            ack("result",permit,"not_tapped");
            return "screen_changed";
        }
        return afterTap(opened,permit);
    }
}
