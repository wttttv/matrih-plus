package local.matrih.plus.test;

import android.accessibilityservice.AccessibilityServiceInfo;
import android.app.UiAutomation;
import android.os.SystemClock;
import android.view.accessibility.AccessibilityNodeInfo;
import android.view.accessibility.AccessibilityWindowInfo;
import java.io.IOException;
import java.util.LinkedHashSet;
import java.util.Set;
import java.util.function.Predicate;
import org.json.JSONArray;
import org.json.JSONObject;
import local.matrih.plus.test.PostActions.Choice;
import local.matrih.plus.test.PostActions.Editor;
import local.matrih.plus.test.PostActions.History;
import local.matrih.plus.test.SelectedComments.Node;

final class PostActionsPhone {
    private static final long VIEW_POLL_MS=450;
    private static final long MAX_VIEW_OBSERVATION_GAP_MS=1250;

    private final UiAutomation ui;
    private final FeedPost.Host host;
    private final JSONObject request;
    private final AccountSwitch accounts;
    private final PostActions post;
    private final String pkg,owner,code,operation;
    private final boolean verify;
    private boolean actorWasVisible;

    private PostActionsPhone(UiAutomation ui,JSONObject req,FeedPost.Host host) throws Exception {
        this.ui=ui;this.host=host;request=req;
        pkg=req.getString("package");owner=req.getString("username");code=req.getString("post");
        operation=req.getString("operation");verify=req.getBoolean("verify");
        String platform=req.getString("platform");
        if (!code.matches("[A-Za-z0-9_-]{1,80}")||!operation.matches("view|like|favorite|comment|repost")||
            !platform.matches("instagram|threads")||operation.equals("repost")&&!platform.equals("threads"))
            throw new IOException("Incorrect publication or action");
        post=new PostActions(platform.equals("threads"),code,owner);
        accounts=new AccountSwitch(ui,req,this::accountEvent);
    }

    static String run(UiAutomation ui,JSONObject request,FeedPost.Host host) throws Exception {
        AccessibilityServiceInfo service=ui.getServiceInfo();
        if (service==null) return "post_unavailable";
        int flags=service.flags;
        if ((flags&AccessibilityServiceInfo.FLAG_RETRIEVE_INTERACTIVE_WINDOWS)!=0)
            return new PostActionsPhone(ui,request,host).run();
        service.flags|=AccessibilityServiceInfo.FLAG_RETRIEVE_INTERACTIVE_WINDOWS;
        ui.setServiceInfo(service);
        try {return new PostActionsPhone(ui,request,host).run();}
        finally {service.flags=flags;ui.setServiceInfo(service);}
    }

    static JSONObject campaignContext(UiAutomation ui, JSONObject request, FeedPost.Host host) throws Exception {
        AccessibilityServiceInfo service = ui.getServiceInfo();
        if (service == null) return new JSONObject().put("status", "post_unavailable");
        int flags = service.flags;
        service.flags |= AccessibilityServiceInfo.FLAG_RETRIEVE_INTERACTIVE_WINDOWS;
        ui.setServiceInfo(service);
        try {
            PostActionsPhone phone = new PostActionsPhone(ui, request, host);
            if (!phone.owner()) return new JSONObject().put("status", "wrong_owner");
            phone.ack("navigate", new JSONObject());
            View view = phone.waitFor(frame -> phone.post.post(frame.tree) != null, 24);
            if (view == null) return new JSONObject().put("status", "post_unavailable");
            String text = phone.post.campaignCaption(view.tree);
            if (!phone.sameScope(view.scope)) return new JSONObject().put("status", "post_unavailable");
            int length = Math.min(text.codePointCount(0, text.length()), 2000);
            return new JSONObject().put("status", "observed").put("text", text.substring(0, text.offsetByCodePoints(0, length)));
        } finally {
            service.flags = flags;
            ui.setServiceInfo(service);
        }
    }

    private String event(String name,JSONObject data) throws Exception {
        return host.query(data.put("event","post_action_"+name).put("owner",owner).put("post",code).put("operation",operation));
    }

    private void ack(String name,JSONObject data) throws Exception {
        if (!"ok".equals(event(name,data))) throw new IOException("Mac confirms step of task");
    }

    private void active() throws Exception {ack("continue",new JSONObject());}

    private String accountEvent(JSONObject fields) throws IOException {
        try {
            if (fields.getString("event").equals("switch_account_candidate"))
                return owner.equals(fields.getString("username"))&&!verify?event("switch",new JSONObject()):"denied";
            active();
            return "ok";
        } catch (Exception stopped) {throw new IOException("Perpetrator no longer confirmed",stopped);}
    }

    private static final class Scope {
        final AccessibilityNodeInfo root;
        final String component;
        final int window;
        Scope(AccessibilityNodeInfo root,String component) {this.root=root;this.component=component;window=root.getWindowId();}
        boolean sameWindow(Scope other) {return other!=null&&window==other.window&&component.equals(other.component);}
        boolean same(Scope other) {return sameWindow(other)&&root.equals(other.root);}
    }

    private Scope scope() throws IOException {
        String component=accounts.currentComponent();
        if (component.isEmpty()||component.matches(".*\\.(?:ChallengeActivity|ModalActivity|LoginActivity|BloksSignedOutFragmentActivity)$")) return null;
        AccessibilityNodeInfo root=ui.getRootInActiveWindow();
        if (root==null||!root.isVisibleToUser()||root.getWindowId()<0||root.getPackageName()==null||!pkg.contentEquals(root.getPackageName())) return null;
        AccessibilityWindowInfo window=root.getWindow();
        return window!=null&&window.isActive()&&window.getType()==AccessibilityWindowInfo.TYPE_APPLICATION?new Scope(root,component):null;
    }

    private boolean sameScope(Scope expected) {
        try {return expected.same(scope());} catch (IOException changed) {return false;}
    }

    private boolean sameActivity(Scope expected) {
        try {return expected.component.equals(accounts.currentComponent());} catch (IOException changed) {return false;}
    }

    private static final class View {
        final Scope scope;
        final Node tree;
        View(Scope scope,Node tree) {this.scope=scope;this.tree=tree;}
    }

    private View view() throws IOException {
        Scope scope=scope();
        if (scope==null||!sameScope(scope)||!sameActivity(scope)) return null;
        Node tree=new SelectedCommentsPhone(ui,pkg,scope.window,()->sameScope(scope),()->sameActivity(scope)).root();
        if (tree==null||PostActions.blocked(tree)||!post.actorAgrees(tree,actorWasVisible)) return null;
        AccessibilityWindowInfo window=scope.root.getWindow();
        if (window==null||!window.isActive()||window.getType()!=AccessibilityWindowInfo.TYPE_APPLICATION) return null;
        actorWasVisible|=PostActions.actorVisible(tree);
        return new View(scope,tree);
    }

    private View waitFor(Predicate<View> ready,int polls) throws Exception {
        for (int i=0;i<polls;i++) {
            active();
            View current=view();
            if (current!=null&&ready.test(current)) return current;
            if (i+1<polls) SystemClock.sleep(450);
        }
        return null;
    }

    private boolean navigate(Node node) throws Exception {
        if (node==null||node.tap==null) return false;
        active();
        try {return node.tap.click();} catch (SelectedComments.StaleScreen changed) {return false;}
    }

    private boolean owner() throws Exception {
        active();
        AccountSwitch.ProfileObservation observed=accounts.readActiveProfile(true);
        if (observed!=null&&!owner.equals(observed.handle)&&!verify) {
            JSONObject switched=AccountSwitch.run(ui,request,this::accountEvent);
            if (!switched.optString("status").matches("switched|already")) return false;
            observed=accounts.readActiveProfile(true);
        }
        Scope current=scope();
        return observed!=null&&owner.equals(observed.handle)&&current!=null&&observed.matchesWindow(current.component,current.window);
    }

    private String run() throws Exception {
        if (!owner()) return "wrong_owner";
        ack("navigate",new JSONObject());
        View opened=waitFor(frame->post.post(frame.tree)!=null,24);
        if (opened==null) return "post_unavailable";
        switch (operation) {
            case "view": return watch(opened);
            case "comment": return comment(opened);
            default: return changeState(opened);
        }
    }

    private String watch(View opened) throws Exception {
        long seconds=request.getLong("view_seconds");
        if (verify||seconds<1||seconds>Long.MAX_VALUE/1000||!post.viewing(opened.tree)) return "post_unavailable";
        ack("view_ready",new JSONObject());
        View first=view();
        if (first==null||!opened.scope.sameWindow(first.scope)||!post.viewing(first.tree)) return "view_interrupted";
        long started=SystemClock.elapsedRealtime(),goal=seconds*1000,last=started,saved=0;
        while (saved<goal) {
            long remaining=goal-Math.min(goal,last-started);
            SystemClock.sleep(Math.min(VIEW_POLL_MS,Math.max(1,remaining)));
            active();
            View current=view();
            long now=SystemClock.elapsedRealtime();
            if (current==null||!first.scope.sameWindow(current.scope)||!post.viewing(current.tree)||
                now<last||now-last>MAX_VIEW_OBSERVATION_GAP_MS) return "view_interrupted";
            last=now;
            long elapsed=Math.min(goal,now-started);
            if (elapsed==goal||elapsed-saved>=1000) {
                ack("view",new JSONObject().put("viewed_ms",elapsed));
                saved=elapsed;
            }
        }
        return "done";
    }

    private Choice menu(View current) throws Exception {
        if (!post.hasMenu(current.tree)&&!navigate(post.openMenu(current.tree,operation))) return null;
        View sheet=waitFor(frame->post.menu(frame.tree,operation)!=null,14);
        return sheet==null?null:post.menu(sheet.tree,operation);
    }

    private void closeMenu() throws Exception {
        View current=view();
        if (current!=null) navigate(post.closeMenu(current.tree));
    }

    private String changeState(View opened) throws Exception {
        Choice choice=operation.equals("repost")||operation.equals("favorite")&&post.threads?null:post.direct(opened.tree,operation);
        boolean usingMenu=choice==null&&!operation.equals("like");
        if (usingMenu) choice=menu(opened);
        if (choice==null) return verify?"uncertain":"post_unavailable";
        if (choice.done) {
            if (verify) ack("readback",new JSONObject().put("outcome","confirmed"));
            else ack("already",new JSONObject());
            if (usingMenu) closeMenu();
            return "done";
        }
        if (verify) {if (usingMenu) closeMenu();return "uncertain";}
        if (choice.node.tap==null) return "post_unavailable";
        String permit=event("permit",new JSONObject());
        String tapped=apply(choice.node,permit);
        if (!tapped.equals("tapped")) return tapped;

        boolean reopened=false;
        for (int poll=0;poll<16;poll++) {
            SystemClock.sleep(450);
            active();
            View fresh=view();
            if (fresh==null||!usingMenu&&!opened.scope.sameWindow(fresh.scope)) return "uncertain";
            Choice observation=usingMenu?post.menu(fresh.tree,operation):post.direct(fresh.tree,operation);
            if (usingMenu&&!reopened&&!post.hasMenu(fresh.tree)&&post.post(fresh.tree)!=null) {
                reopened=true;
                observation=menu(fresh);
            }
            if (observation!=null&&observation.done) {
                result(permit,"confirmed");
                if (usingMenu) closeMenu();
                return "done";
            }
            if (post.post(fresh.tree)==null&&observation==null) return "uncertain";
        }
        return "uncertain";
    }

    private void result(String permit,String outcome) throws Exception {
        ack("result",new JSONObject().put("permit",permit).put("outcome",outcome));
    }

    private String apply(Node control,String permit) throws Exception {
        if (permit==null||!permit.matches("[a-f0-9-]{36}")) return "screen_changed";
        active();
        try {return control.tap.click()?"tapped":"uncertain";}
        catch (SelectedComments.StaleScreen changed) {result(permit,"not_tapped");return "screen_changed";}
    }

    private String comment(View opened) throws Exception {
        String text=request.getString("comment");
        if (text.trim().isEmpty()) return "post_unavailable";
        if (verify) {
            JSONObject stored=request.optJSONObject("baseline");
            if (stored==null||stored.isNull("count")) return "uncertain";
            JSONArray ids=stored.getJSONArray("ids");
            Set<String> before=new LinkedHashSet<>();
            for (int i=0;i<ids.length();i++) before.add(ids.getString(i));
            Long count=stored.getLong("count");
            if (post.history(opened.tree).count==null) navigate(post.openComments(opened.tree));
            return readComment(before,count,text,null);
        }

        if (post.composer(opened.tree)==null&&!navigate(post.openComments(opened.tree))) return "post_unavailable";
        View editing=waitFor(frame->post.composer(frame.tree)!=null,21);
        if (editing==null) return "post_unavailable";
        Editor editor=post.composer(editing.tree);
        if (!editor.empty()) return "existing_draft";
        active();
        if (!editor.field.input.set(text)) return "screen_changed";
        View ready=waitFor(frame->{Editor current=post.composer(frame.tree);return current!=null&&current.send!=null&&
            current.send.tap!=null&&editor.sameField(current)&&current.contains(text)&&editing.scope.sameWindow(frame.scope);},12);
        if (ready==null) {clearDraft(editing,text);return "screen_changed";}
        // The list observed before opening an editor may change while the editor covers it.
        History before=post.history(ready.tree);
        if (before.count==null) {
            clearDraft(editing,text);
            return "comment_history_unavailable";
        }
        JSONObject baseline=new JSONObject().put("ids",new JSONArray(before.ids())).put("count",before.count);
        String permit=event("permit",new JSONObject().put("text",text).put("baseline",baseline));
        String tapped=apply(post.composer(ready.tree).send,permit);
        if (tapped.equals("screen_changed")) clearDraft(editing,text);
        return tapped.equals("tapped")?readComment(before.ids(),before.count,text,permit):tapped;
    }

    private void clearDraft(View editing,String text) throws Exception {
        active();
        View fresh=view();
        if (fresh==null||!editing.scope.same(fresh.scope)) return;
        Editor current=post.composer(fresh.tree);
        Editor original=post.composer(editing.tree);
        if (original!=null&&original.sameField(current)&&current.contains(text)) current.field.input.set("");
    }

    private String readComment(Set<String> before,Long count,String text,String permit) throws Exception {
        if (count==null) return "uncertain";
        String previous=null;
        for (int poll=0;poll<20;poll++) {
            SystemClock.sleep(450);
            active();
            View fresh=view();
            if (fresh==null) return "uncertain";
            String id=post.newComment(fresh.tree,before,count,text);
            if (id!=null&&id.equals(previous)) {
                JSONObject receipt=new JSONObject().put("outcome","confirmed").put("comment_id",id).put("count",count+1).put("text",text);
                if (permit!=null) receipt.put("permit",permit);
                ack(verify?"readback":"result",receipt);
                return "done";
            }
            previous=id;
        }
        return "uncertain";
    }
}
