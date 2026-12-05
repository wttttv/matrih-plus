package local.matrih.plus.test;

import android.accessibilityservice.AccessibilityServiceInfo;
import android.app.UiAutomation;
import android.graphics.Rect;
import android.os.SystemClock;
import android.view.accessibility.AccessibilityNodeInfo;
import android.view.accessibility.AccessibilityWindowInfo;
import androidx.test.uiautomator.UiDevice;
import java.io.IOException;
import java.util.ArrayList;
import java.util.HashMap;
import java.util.HashSet;
import java.util.IdentityHashMap;
import java.util.List;
import java.util.Map;
import java.util.Set;
import org.json.JSONArray;
import org.json.JSONObject;

final class FollowBackPhone implements FollowBack.Screen {
    private final UiAutomation automation;
    private final UiDevice device;
    private final FeedPost.Host host;
    private final JSONObject request;
    private final String pkg, owner;
    private final boolean threads;
    private final AccountSwitch profile;
    private Frame last;
    private FollowBack.Page lastPage;
    private boolean actorWasVisible;

    private FollowBackPhone(UiAutomation automation,UiDevice device,JSONObject request,FeedPost.Host host) throws Exception {
        this.automation=automation; this.device=device; this.request=request; this.host=host;
        pkg=request.getString("package"); owner=request.getString("username");
        threads=request.getString("platform").equals("threads");
        profile=new AccountSwitch(automation,request,this::profileEvent);
    }

    static String run(UiAutomation automation,UiDevice device,JSONObject request,FeedPost.Host host) throws Exception {
        AccessibilityServiceInfo service=automation.getServiceInfo();
        if (service==null) return "list_unavailable";
        int previous=service.flags;
        service.flags|=AccessibilityServiceInfo.FLAG_RETRIEVE_INTERACTIVE_WINDOWS;
        automation.setServiceInfo(service);
        try {
            FollowBackPhone screen=new FollowBackPhone(automation,device,request,host);
            int limit=request.getInt("limit");
            if (limit<1 || limit>10000) throw new IOException("Incorrect limit of response follow");
            return new FollowBack(screen,host,screen.owner,screen.threads,limit,request.getBoolean("send_message"),request.getJSONObject("state")).run();
        } finally {
            service.flags=previous;
            automation.setServiceInfo(service);
        }
    }

    static String campaignMessage(UiAutomation automation, UiDevice device, JSONObject request, FeedPost.Host host) throws Exception {
        AccessibilityServiceInfo service = automation.getServiceInfo();
        if (service == null) return "dialog_mismatch";
        int previous = service.flags;
        service.flags |= AccessibilityServiceInfo.FLAG_RETRIEVE_INTERACTIVE_WINDOWS;
        automation.setServiceInfo(service);
        try {
            FollowBackPhone phone = new FollowBackPhone(automation, device, request, host);
            String failure = ProfileActionPhone.prepareCampaignMessage(automation, device, request, host);
            if (failure != null) return failure;
            String recipient = request.getString("recipient");
            JSONObject held = request.optJSONObject("held");
            String outcome = phone.messageInConversation(recipient, held);
            if (held != null && outcome.equals("confirmed"))
                FollowBack.ack(host, "readback", new JSONObject().put("operation", "message").put("recipient", recipient).put("outcome", outcome));
            return outcome;
        } finally {
            service.flags = previous;
            automation.setServiceInfo(service);
        }
    }

    private String profileEvent(JSONObject fields) throws IOException {
        try {
            if (fields.getString("event").equals("switch_account_candidate"))
                return FollowBack.event(host,"switch",new JSONObject().put("username",fields.getString("username")));
            return FollowBack.event(host,"continue",new JSONObject());
        } catch (Exception stopped) {throw new IOException("Mac has not confirmed the switching",stopped);}
    }

    private void active() throws Exception { FollowBack.ack(host,"continue",new JSONObject()); }
    private static String text(CharSequence value) {return value==null?"":value.toString();}

    private static final class Scope {
        final String component;
        final AccessibilityNodeInfo root;
        final int window;
        Scope(String component,AccessibilityNodeInfo root) {this.component=component;this.root=root;window=root.getWindowId();}
        boolean same(Scope other) { return other!=null && window==other.window && component.equals(other.component) && root.equals(other.root); }
    }

    private Scope scope() throws IOException {
        String component=profile.currentComponent();
        if (component.isEmpty() || component.endsWith(".ChallengeActivity") || component.endsWith(".ModalActivity") || component.endsWith(".LoginActivity") ||
                component.endsWith(".BloksSignedOutFragmentActivity")) return null;
        return window(component);
    }

    private Scope window(String component) {
        AccessibilityNodeInfo root=automation.getRootInActiveWindow();
        if (root==null || !root.isVisibleToUser() || root.getWindowId()<0 || !pkg.equals(text(root.getPackageName()))) return null;
        AccessibilityWindowInfo window=root.getWindow();
        return window!=null && window.isActive() && window.getType()==AccessibilityWindowInfo.TYPE_APPLICATION
            ?new Scope(component,root):null;
    }

    private static final class Frame {
        final Scope scope;
        final Map<ScrapeUsers.Node,String> paths=new IdentityHashMap<>();
        final Map<String,AccessibilityNodeInfo> nodes=new HashMap<>();
        final StringBuilder proof=new StringBuilder();
        ScrapeUsers.Node tree;
        int visited;
        Frame(Scope scope) {this.scope=scope;}
        AccessibilityNodeInfo live(ScrapeUsers.Node node) {return nodes.get(paths.get(node));}
    }

    private static void field(StringBuilder proof,String value) {proof.append(':').append(value.length()).append(':').append(value);}

    private ScrapeUsers.Node tree(AccessibilityNodeInfo live,Frame frame,String path,int depth) throws IOException {
        if (live==null || !live.isVisibleToUser() || live.getWindowId()!=frame.scope.window || !pkg.equals(text(live.getPackageName()))) return null;
        if (depth>52 || ++frame.visited>2300) throw new IOException("The subscriber list tree is incomplete");
        String id=text(live.getViewIdResourceName()), label=text(live.getText()), desc=text(live.getContentDescription());
        if (!threads && !id.isEmpty() && !id.startsWith(pkg+":id/")) return null;
        if (id.contains(":id/") && !id.startsWith(pkg+":id/")) return null;
        Rect bounds=new Rect(); live.getBoundsInScreen(bounds);
        boolean enabled=live.isEnabled();
        boolean clickable=enabled && !bounds.isEmpty() && live.isClickable();
        boolean scrollable=enabled && !bounds.isEmpty() && live.isScrollable();
        boolean selected=live.isSelected() || live.isChecked();
        String kind=text(live.getClassName());
        AccessibilityNodeInfo.CollectionInfo collection=live.getCollectionInfo();
        AccessibilityNodeInfo.CollectionItemInfo item=live.getCollectionItemInfo();
        frame.proof.append(path).append(':').append(bounds).append(':').append(enabled).append(':').append(clickable)
            .append(':').append(scrollable).append(':').append(selected).append(':').append(live.isEditable())
            .append(':').append(collection==null?-1:collection.getRowCount()).append(':').append(item==null?-1:item.getRowIndex());
        field(frame.proof,id); field(frame.proof,label); field(frame.proof,desc); field(frame.proof,kind); frame.proof.append('\n');
        List<ScrapeUsers.Node> children=new ArrayList<>();
        for (int i=0;i<live.getChildCount();i++) {
            ScrapeUsers.Node child=tree(live.getChild(i),frame,path+"/"+i,depth+1);
            if (child!=null) children.add(child);
        }
        ScrapeUsers.Node node=new ScrapeUsers.Node(id,label,desc,clickable,live.isEditable(),selected,scrollable,
            kind.equals("android.widget.Button"),children);
        frame.nodes.put(path,live); frame.paths.put(node,path);
        return node;
    }

    private Frame frame() throws IOException {
        Scope scope=scope();
        if (scope==null) return null;
        Frame result=frame(scope);
        return result!=null && scope.same(scope())?result:null;
    }

    private Frame frame(Scope scope) throws IOException {
        Scope window=window(scope.component);
        if (!scope.same(window)) return null;
        Frame frame=new Frame(window);
        frame.tree=tree(window.root,frame,"",0);
        boolean blocked=!ScrapeUsers.find(frame.tree,n->n.is("challenge_webview","challenge_screen","security_challenge_screen",
            "two_factor_authentication_code","two_factor_authentication_input","login_username","login_password")).isEmpty();
        return frame.tree!=null && !blocked?frame:null;
    }

    private boolean act(Frame before,ScrapeUsers.Node target,int operation) throws Exception {
        if (before==null || target==null) throw new SelectedComments.StaleScreen();
        active();
        AccessibilityNodeInfo original=before.live(target);
        if (original==null || !original.refresh()) throw new SelectedComments.StaleScreen();
        Frame after=frame();
        if (after==null || !before.scope.same(after.scope) || !before.proof.toString().contentEquals(after.proof))
            throw new SelectedComments.StaleScreen();
        Scope readyScope=scope();
        if (!before.scope.same(readyScope)) throw new SelectedComments.StaleScreen();
        Frame ready=frame(readyScope);
        if (ready==null || !before.proof.toString().contentEquals(ready.proof)) throw new SelectedComments.StaleScreen();
        AccessibilityNodeInfo control=ready.nodes.get(before.paths.get(target));
        if (control==null || !original.equals(control) || !control.isEnabled() ||
                (operation==AccessibilityNodeInfo.ACTION_CLICK && !control.isClickable()) ||
                (operation==AccessibilityNodeInfo.ACTION_SCROLL_FORWARD && !control.isScrollable()))
            throw new SelectedComments.StaleScreen();
        return control.performAction(operation);
    }

    private boolean navigate(Frame frame,ScrapeUsers.Node target) throws Exception {
        if (target==null) return false;
        try {return act(frame,target,AccessibilityNodeInfo.ACTION_CLICK);}
        catch (SelectedComments.StaleScreen changed) {return false;}
    }

    private boolean back(boolean fromFollowerList) throws Exception {
        Frame frame=frame();
        if (frame==null) return false;
        if (fromFollowerList) {
            if (FollowBack.list(frame.tree,owner,threads)==null) return false;
        } else if (ScrapeUsers.unique(frame.tree,n->n.is("direct_thread_screen","direct_thread_container","direct_thread_root",
            "thread_view_screen","messaging_thread_screen","messaging_conversation_screen","messaging_create_chat_screen","ProfileScreen",
            "profile_header","profile_screen","direct_inbox_screen","messaging_inbox_screen"))==null) return false;
        active();
        return frame.scope.same(scope()) && device.pressBack();
    }

    @Override public boolean open(boolean verifyOnly) throws Exception {
        active();
        if (page()!=null) back(true);
        AccountSwitch.ProfileObservation actual=profile.readActiveProfile(true);
        for (int retry=0;actual==null && retry<3 && back(false);retry++) {
            pause(350);
            actual=profile.readActiveProfile(true);
        }
        if (actual!=null && !owner.equals(actual.handle) && !verifyOnly) {
            JSONObject response=AccountSwitch.run(automation,request,this::profileEvent);
            if (!(response.optString("status").equals("switched") || response.optString("status").equals("already"))) return false;
            actual=profile.readActiveProfile(true);
        }
        if (actual==null || !owner.equals(actual.handle)) return false;
        Frame frame=frame();
        if (frame==null || !actual.matchesWindow(frame.scope.component,frame.scope.window)) return false;
        if (!navigate(frame,FollowBack.followersControl(frame.tree,owner,threads))) return false;
        for (int attempt=0;attempt<28;attempt++) {
            if (page()!=null) return true;
            if (last!=null) {
                ScrapeUsers.Node pane=ScrapeUsers.pane(last.tree,"followers",threads);
                if (pane==null) pane=ScrapeUsers.pane(last.tree,"following",threads);
                if (pane!=null && ScrapeUsers.sameListOwner(last.tree,pane,owner,threads)) {
                    ScrapeUsers.Node followers=ScrapeUsers.tab(ScrapeUsers.area(last.tree,pane,false),pane,"followers",threads);
                    if (followers!=null && !ScrapeUsers.selected(followers)) navigate(last,followers);
                }
            }
            pause(400);
        }
        return false;
    }

    @Override public FollowBack.Page page() throws Exception {
        last=frame();
        lastPage=last==null || !actorAgrees(last.tree)?null:FollowBack.list(last.tree,owner,threads);
        return lastPage;
    }

    private boolean actorAgrees(ScrapeUsers.Node tree) {
        List<ScrapeUsers.Node> actors=ScrapeUsers.navigable(tree,n->n.is("current_account_username","active_account_username"));
        if (actors.isEmpty()) return !actorWasVisible;
        if (actors.stream().anyMatch(node->!owner.equals(FollowBack.ownHandle(node)))) return false;
        actorWasVisible=true;
        return true;
    }

    @Override public boolean click(FollowBack.Page page,FollowBack.Row row) throws Exception {
        if (page!=lastPage || page.loading || page.rows.get(row.handle)!=row || !row.state.equals("follow_back"))
            throw new SelectedComments.StaleScreen();
        return act(last,row.control,AccessibilityNodeInfo.ACTION_CLICK);
    }

    @Override public boolean advance(FollowBack.Page page) throws Exception {
        if (page!=lastPage || page.loading) return false;
        List<ScrapeUsers.Node> scrollers=FollowBack.local(page.list,n->n.scrollable && n.is("IgLazyColumn","recycler_view","follow_list_recycler"),FollowBack::listLayout);
        if (page.list.scrollable) scrollers.add(page.list);
        if (scrollers.size()!=1) return false;
        ScrapeUsers.Node scroller=scrollers.get(0);
        try {return act(last,scroller,AccessibilityNodeInfo.ACTION_SCROLL_FORWARD);}
        catch (SelectedComments.StaleScreen changed) {return false;}
    }

    @Override public boolean end(FollowBack.Page page) {
        if (page!=lastPage || page.loading) return false;
        if (FollowBack.local(page.list,n->n.is("followers_list_end","follow_list_end","relationships_list_end"),FollowBack::listLayout).size()==1) return true;
        AccessibilityNodeInfo live=last.live(page.list);
        AccessibilityNodeInfo.CollectionInfo collection=live.getCollectionInfo();
        if (collection==null || collection.getRowCount()<1 || page.rows.isEmpty()) return false;
        int lastIndex=collection.getRowCount()-1;
        return page.rows.values().stream().anyMatch(row->{
            AccessibilityNodeInfo.CollectionItemInfo item=last.live(row.identity).getCollectionItemInfo();
            return item!=null && item.getRowIndex()==lastIndex;
        });
    }

    @Override public void pause(long millis) {SystemClock.sleep(millis);}

    private boolean openInstagramChat(String recipient) throws Exception {
        for (int attempt=0;attempt<30;attempt++) {
            FollowBack.Page page=page();
            if (page==null) return false;
            FollowBack.Row row=page.rows.get(recipient);
            if (row!=null && !page.loading) {
                ScrapeUsers.Node label=ScrapeUsers.unique(row.identity,n->n.is("follow_list_username") && recipient.equals(FollowBack.ownHandle(n)));
                ScrapeUsers.Node target=label!=null&&label.clickable?label:row.identity.clickable?row.identity:null;
                if (!navigate(last,target)) return false;
                for (int read=0;read<20;read++) {
                    Frame view=frame();
                    if (view!=null && ScrapeUsers.profile(view.tree,recipient,false)) {
                        ScrapeUsers.Node action=ScrapeUsers.unique(view.tree,n->n.clickable &&
                            n.is("profile_header_message_button","row_profile_header_message_button","profile_header_message_container",
                                "profile_header_direct_message_button") && exactMessage(n));
                        if (action!=null) return navigate(view,action);
                    }
                    pause(400);
                }
                return false;
            }
            if (!page.loading && !advance(page)) return false;
            pause(650);
        }
        return false;
    }

    private static boolean exactMessage(ScrapeUsers.Node node) {
        String label=node.text.trim(), desc=node.description.trim();
        return (!label.isEmpty()||!desc.isEmpty()) && (label.isEmpty()||messageLabel(label)) && (desc.isEmpty()||messageLabel(desc));
    }

    private static boolean messageLabel(String value) {return value.matches("(?iu)message|сообщение|повідомлення|kirim pesan|发消息|發訊息");}

    private boolean sameScope(Scope expected) {
        try {return expected.same(scope());}
        catch (IOException changed) {return false;}
    }

    private boolean safeDm(Scope expected) {
        try {
            active();
            return sameScope(expected);
        } catch (Exception changed) {return false;}
    }

    private SelectedComments.Node guardDm(SelectedComments.Node node,Scope expected) {
        if (node==null) return null;
        List<SelectedComments.Node> children=new ArrayList<>();
        for (SelectedComments.Node child:node.children) children.add(guardDm(child,expected));
        SelectedComments.Tap tap=node.tap==null?null:()->{
            if (!safeDm(expected)) throw new SelectedComments.StaleScreen();
            return node.tap.click();
        };
        SelectedComments.Input input=node.input==null?null:value->safeDm(expected)&&node.input.set(value);
        return new SelectedComments.Node(node.id,node.text,node.description,node.rowIndex,tap,null,input,children);
    }

    @Override public String message(String recipient,JSONObject held) throws Exception {
        if (threads) {
            if (!back(true)) return "dialog_mismatch";
        } else if (!openInstagramChat(recipient)) return "dialog_mismatch";
        return messageInConversation(recipient, held);
    }

    private String messageInConversation(String recipient, JSONObject held) throws Exception {
        String payload=held!=null?held.getString("payload"):new JSONObject(FollowBack.event(host,"message_text",
            new JSONObject().put("recipient",recipient))).getString("text");
        ThreadsDirectMessage.Screen screen=new ThreadsDirectMessage.Screen() {
            @Override public SelectedComments.Node root() throws Exception {
                Scope view=scope();
                if (view==null) return null;
                SelectedComments.Node tree=new SelectedCommentsPhone(automation,pkg,view.window,()->sameScope(view)).root();
                return view.same(scope())?guardDm(tree,view):null;
            }
            @Override public void pause(long millis) {FollowBackPhone.this.pause(millis);}
            @Override public boolean back() {
                try {return FollowBackPhone.this.back(false);}
                catch (Exception stopped) {return false;}
            }
        };
        ThreadsDirectMessage.Journal journal=new ThreadsDirectMessage.Journal() {
            @Override public String permit(String ignoredOwner,String ignoredRecipient) throws IOException {throw new IOException("There's no copy of the correspondence");}
            @Override public String permitWithProof(String actor,String peer,String dialog,Set<String> ids,String body) throws Exception {
                JSONObject proof=new JSONObject().put("dialog",dialog).put("ids",new JSONArray(new ArrayList<>(ids)));
                JSONObject permit=new JSONObject().put("event","follow_back_permit").put("operation","message").put("owner",actor)
                    .put("recipient",peer).put("proof",proof).put("payload",body);
                if (permit.toString().getBytes(java.nio.charset.StandardCharsets.UTF_8).length>=16384 || ids.size()>240)
                    return "not_tapped";
                return FollowBack.event(host,"permit",permit);
            }
            @Override public void result(String permit,String outcome) throws Exception {
                FollowBack.ack(host,"result",new JSONObject().put("operation","message").put("recipient",recipient)
                    .put("permit",permit).put("outcome",outcome));
            }
        };
        ThreadsDirectMessage action=new ThreadsDirectMessage(screen,journal,owner,recipient,payload,!threads,true);
        if (held==null) return action.run();
        JSONObject proof=held.optJSONObject("proof");
        if (proof==null) return "uncertain";
        Set<String> ids=new HashSet<>();
        JSONArray array=proof.getJSONArray("ids");
        for (int i=0;i<array.length();i++) ids.add(array.getString(i));
        return action.verify(proof.getString("dialog"),ids);
    }
}
