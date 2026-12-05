package local.matrih.plus.test;

import android.app.UiAutomation;
import android.os.SystemClock;
import android.view.accessibility.AccessibilityNodeInfo;
import android.view.accessibility.AccessibilityWindowInfo;
import java.util.ArrayList;
import java.util.List;
import org.json.JSONArray;
import org.json.JSONObject;

public final class PostActionsAdapterTest {
    private static final String PKG="fixture.app";
    private static final String POST="ABC123";
    private static final String PERMIT="00000000-0000-0000-0000-000000000001";

    private static AccessibilityNodeInfo node(boolean th,String id,String value,AccessibilityNodeInfo... children) {
        AccessibilityNodeInfo node=new AccessibilityNodeInfo(th?id:PKG+":id/"+id,children);
        node.label=value;
        return node;
    }

    private static AccessibilityNodeInfo root(boolean th,AccessibilityNodeInfo... children) {
        AccessibilityNodeInfo root=node(th,"root","",children);
        root.window=new AccessibilityWindowInfo();
        return root;
    }

    private static AccessibilityNodeInfo profile(boolean th) {
        AccessibilityNodeInfo tab=node(th,th?"barcelona_tab_profile":"profile_tab","");
        tab.clickable=true;
        tab.selected=true;
        AccessibilityNodeInfo bar=node(th,th?"tabs_bottom_bar":"tab_bar","",tab);
        AccessibilityNodeInfo name=node(th,th?"ig_text":"action_bar_title","owner");
        if (th) return root(true,bar,node(true,"ProfileScreen","",node(true,"Username","",name),
            node(true,"profile_screen_profile_settings","")));
        return root(false,bar,node(false,"profile_header_edit_profile",""),name);
    }

    private static AccessibilityNodeInfo post(boolean th,String code,AccessibilityNodeInfo... children) {
        AccessibilityNodeInfo[] full=new AccessibilityNodeInfo[children.length+1];
        full[0]=node(th,"post_shortcode",code);
        System.arraycopy(children,0,full,1,children.length);
        return node(th,th?"PermalinkScreen":"post_permalink_screen","",full);
    }

    private static AccessibilityNodeInfo click(boolean th,String id,String label) {
        AccessibilityNodeInfo control=node(th,id,label);
        control.clickable=true;
        return control;
    }

    private static JSONObject request(boolean th,String op,boolean verify) {
        return new JSONObject().put("platform",th?"threads":"instagram").put("package",PKG)
            .put("username","owner").put("android_user",10).put("verify",verify)
            .put("post",POST).put("operation",op).put("view_seconds",2L).put("comment","A###B");
    }

    private static final class Log {
        final List<String> events=new ArrayList<>();
        final List<Long> intervals=new ArrayList<>();
        String receipt;
        String commentId;
        int permits;
        long clock;
        String reply(JSONObject event) {
            if (!event.optString("post").equals(POST)||!event.optString("owner").equals("owner")) throw new AssertionError("Wrong job");
            String kind=event.getString("event").substring("post_action_".length());
            events.add(kind);
            if (kind.equals("permit")) {permits++;return PERMIT;}
            if (kind.equals("result")||kind.equals("readback")) {
                if (receipt!=null) throw new AssertionError("Repeated receipt");
                receipt=event.optString("outcome");
                commentId=event.optString("comment_id");
            }
            if (kind.equals("view_ready")) clock=SystemClock.elapsedRealtime();
            if (kind.equals("view")) intervals.add(event.getLong("viewed_ms"));
            return "ok";
        }
    }

    private static void result(boolean th,String scenario,String actual,String expected,boolean checks,Log log) {
        if (!actual.equals(expected)||!checks) throw new AssertionError(scenario+" "+actual+" "+log.events+" "+log.receipt);
        System.out.printf("%s %s %s permits=%d receipt=%s%n",th?"Threads":"Instagram",scenario,actual,log.permits,log.receipt);
    }

    private static void like(boolean th,String mode) throws Exception {
        UiAutomation ui=new UiAutomation();
        ui.root=profile(th);
        String id=th?"feed_post_ufi_like_button":"like_button";
        AccessibilityNodeInfo like=click(th,id,"Like");
        if (mode.equals("already")||mode.equals("verify")) {
            like.id=th?"feed_post_ufi_unlike_button":PKG+":id/unlike_button";
            like.label="Unlike";
        }
        AccessibilityNodeInfo pane=post(th,mode.equals("redirect")?"WRONG1":POST,like);
        AccessibilityNodeInfo shown=root(th,pane);
        if (mode.equals("duplicate")) pane.children=new AccessibilityNodeInfo[]{pane.children[0],like,node(th,id,"Like")};
        if (mode.equals("quoted")) pane.children=new AccessibilityNodeInfo[]{pane.children[0],node(th,"quoted_thread","",like)};
        if (mode.equals("sibling")) pane.children=new AccessibilityNodeInfo[]{pane.children[0],
            node(th,"feed_post_row",""),node(th,"feed_post_row","",like)};
        if (mode.equals("single-card")) pane.children=new AccessibilityNodeInfo[]{pane.children[0],node(th,"feed_post_row","",like)};
        like.onAction=action->{
            if (mode.equals("false")) return false;
            like.id=th?"feed_post_ufi_unlike_button":PKG+":id/unlike_button";
            like.label="Unlike";
            if (mode.equals("changed-window")) {
                AccessibilityNodeInfo replacement=root(th,pane);
                replacement.windowId=2;
                ui.root=replacement;
            }
            return true;
        };
        Log log=new Log();
        String actual=PostActionsPhone.run(ui,request(th,"like",mode.equals("verify")),event->{
            if (event.optString("event").equals("post_action_navigate")) ui.root=shown;
            if (event.optString("event").equals("post_action_permit")&&mode.equals("recycled"))
                like.onRefresh=()->pane.children[0].label="WRONG1";
            return log.reply(event);
        });
        switch (mode) {
            case "single-card":case "ok": result(th,mode,actual,"done",like.taps==1&&log.permits==1&&"confirmed".equals(log.receipt),log);break;
            case "already": result(th,mode,actual,"done",like.taps==0&&log.permits==0&&log.events.contains("already"),log);break;
            case "verify": result(th,mode,actual,"done",like.taps==0&&log.permits==0&&"confirmed".equals(log.receipt),log);break;
            case "redirect":case "quoted":case "duplicate":case "sibling":
                result(th,mode,actual,"post_unavailable",like.taps==0&&log.permits==0,log);break;
            case "recycled": result(th,mode,actual,"screen_changed",like.taps==0&&"not_tapped".equals(log.receipt),log);break;
            default: result(th,mode,actual,"uncertain",like.taps==1&&log.permits==1&&log.receipt==null,log);
        }
    }

    private static void menu(boolean th,String op,boolean wrongPost,boolean already,boolean fakeControl) throws Exception {
        UiAutomation ui=new UiAutomation();
        ui.root=profile(th);
        boolean repost=op.equals("repost");
        AccessibilityNodeInfo open=click(th,repost?"feed_post_ufi_repost_button":"media_option_button",repost?"Repost":"More options");
        AccessibilityNodeInfo pane=post(th,POST,open);
        AccessibilityNodeInfo shown=root(th,pane);
        AccessibilityNodeInfo identity=node(th,"menu_post_shortcode",wrongPost?"WRONG1":POST);
        AccessibilityNodeInfo change=click(th,repost?"repost_menu_repost_button":fakeControl?"generic_panel_action":"save_menu_item",repost?"Repost":"Save");
        AccessibilityNodeInfo done=click(th,repost?"repost_menu_undo_repost_button":"unsave_menu_item",repost?"Remove repost":"Unsave");
        AccessibilityNodeInfo quote=click(th,"repost_menu_quote_button","Quote");
        AccessibilityNodeInfo menu=node(th,repost?"repost_menu":"post_options_menu","",identity,already?done:change,quote);
        open.onAction=action->{shown.children=new AccessibilityNodeInfo[]{pane,menu};return true;};
        change.onAction=action->{menu.children=new AccessibilityNodeInfo[]{identity,done,quote};return true;};
        Log log=new Log();
        String actual=PostActionsPhone.run(ui,request(th,op,false),event->{
            if (event.optString("event").equals("post_action_navigate")) ui.root=shown;
            return log.reply(event);
        });
        boolean blocked=wrongPost||fakeControl;
        result(th,op+(fakeControl?" generic action":wrongPost?" foreign menu":already?" already":" confirmed"),actual,blocked?"post_unavailable":"done",
            open.taps==1&&change.taps==(blocked||already?0:1)&&quote.taps==0&&done.taps==0&&log.permits==change.taps&&
                (blocked||already?log.receipt==null:"confirmed".equals(log.receipt)),log);
    }

    private static void view(boolean th,boolean interrupted,boolean timeout) throws Exception {
        UiAutomation ui=new UiAutomation();
        ui.root=profile(th);
        AccessibilityNodeInfo pane=post(th,POST);
        AccessibilityNodeInfo shown=root(th,pane);
        Log log=new Log();
        String actual=PostActionsPhone.run(ui,request(th,"view",false),event->{
            if (event.optString("event").equals("post_action_navigate")) ui.root=shown;
            if (timeout&&log.events.contains("view_ready")) SystemClock.sleep(10_000);
            if (interrupted&&log.events.contains("view_ready")&&SystemClock.elapsedRealtime()-log.clock>=1400)
                pane.children[0].label="WRONG1";
            return log.reply(event);
        });
        result(th,timeout?"view gap":interrupted?"view interrupted":"view completed",actual,interrupted||timeout?"view_interrupted":"done",
            log.permits==0&&log.intervals.equals(timeout?List.of():interrupted?List.of(1350L):List.of(1350L,2000L)),log);
    }

    private static AccessibilityNodeInfo row(boolean th,String id,String author,String text) {
        return node(th,"comment_row","",node(th,"comment_id",id),node(th,"comment_author_username",author),
            node(th,"comment_body",text),node(th,"comment_publish_status","posted"));
    }

    private static void comment(boolean th,String mode) throws Exception {
        UiAutomation ui=new UiAutomation();
        ui.root=profile(th);
        boolean verify=mode.startsWith("verify");
        AccessibilityNodeInfo open=click(th,th?"feed_post_ufi_reply_button":"comment_button","Comment");
        AccessibilityNodeInfo count=node(th,"top_level_comment_count","1");
        AccessibilityNodeInfo old=row(th,"old","owner","A###B");
        AccessibilityNodeInfo history=node(th,"comment_list","",count,old);
        AccessibilityNodeInfo pane=post(th,POST,open,history);
        boolean trackActor=mode.startsWith("actor-");
        AccessibilityNodeInfo actor=node(th,"active_account_username","owner");
        AccessibilityNodeInfo shown=trackActor?root(th,pane,actor):root(th,pane);
        AccessibilityNodeInfo input=node(th,th?"new_thread_screen_composer":"layout_comment_thread_edittext",mode.equals("draft")?"existing":"");
        input.editable=true;
        if (mode.equals("draft-description")) input.description="existing text";
        if (mode.equals("native-hint")) {
            input.hint="Leave a comment";
            input.description=input.hint;
            input.label=input.hint;
            input.showingHint=true;
        }
        if (mode.equals("actor-before-input")) input.onRefresh=()->actor.label="other";
        AccessibilityNodeInfo send=click(th,th?"new_thread_screen_post_button":"layout_comment_thread_post_button_icon","Post");
        AccessibilityNodeInfo context=node(th,"composer_post_shortcode",POST);
        AccessibilityNodeInfo composer=node(th,th?"new_thread_screen":"comment_composer","",context,input,send);
        if (mode.equals("reply-context"))
            composer.children=new AccessibilityNodeInfo[]{context,node(th,"reply_to_comment_id","old"),input,send};
        if (mode.equals("mode-conflict")) {
            AccessibilityNodeInfo formMode=node(th,"composer_mode","comment");
            formMode.description="reply";
            composer.children=new AccessibilityNodeInfo[]{context,formMode,input,send};
        }
        open.onAction=action->{
            if (mode.equals("stale-baseline")) {
                pane.children=new AccessibilityNodeInfo[]{pane.children[0],open};
                count.label="2";
                history.children=new AccessibilityNodeInfo[]{count,old,row(th,"preexisting","owner","A###B")};
            }
            shown.children=trackActor?new AccessibilityNodeInfo[]{pane,composer,actor}:new AccessibilityNodeInfo[]{pane,composer};
            return true;
        };
        Runnable publish=()->{
            if (mode.equals("old-only")) return;
            count.label="2";
            AccessibilityNodeInfo entry=row(th,"new",mode.equals("wrong-author")?"other":"owner","A###B");
            if (mode.equals("failed-row-description")) entry.description="Failed to post";
            if (mode.equals("id-in-body")) {
                AccessibilityNodeInfo[] fields=entry.children;
                entry.children=new AccessibilityNodeInfo[]{fields[1],node(th,"comment_body_container","",fields[0],fields[2]),fields[3]};
            }
            history.children=new AccessibilityNodeInfo[]{count,old,entry};
        };
        send.onAction=action->{
            if (mode.equals("stale-baseline")) pane.children=new AccessibilityNodeInfo[]{pane.children[0],open,history};
            else publish.run();
            shown.children=new AccessibilityNodeInfo[]{pane};
            return true;
        };
        if (verify&&mode.equals("verify-success")) publish.run();
        JSONObject req=request(th,"comment",verify);
        if (verify) req.put("baseline",new JSONObject().put("ids",new JSONArray(List.of("old"))).put("count",1L));
        Log log=new Log();
        String actual=PostActionsPhone.run(ui,req,event->{
            if (event.optString("event").equals("post_action_navigate")) ui.root=shown;
            if (event.optString("event").equals("post_action_permit")) {
                if (mode.equals("late-post-change")) send.onRefresh=()->context.label="WRONG1";
                if (mode.equals("actor-before-send")) send.onRefresh=()->actor.label="other";
            }
            return log.reply(event);
        });
        switch (mode) {
            case "native-hint":case "ok": case "verify-success":
                result(th,mode+" comment",actual,"done",send.taps==(verify?0:1)&&"new".equals(log.commentId)&&"confirmed".equals(log.receipt),log);break;
            case "draft-description":case "draft": result(th,mode,actual,"existing_draft",input.taps==0&&log.permits==0&&send.taps==0,log);break;
            case "mode-conflict":case "reply-context": result(th,mode,actual,"post_unavailable",input.taps==0&&log.permits==0&&send.taps==0,log);break;
            case "actor-before-input": result(th,mode,actual,"screen_changed",input.taps==0&&log.permits==0&&send.taps==0,log);break;
            case "actor-before-send":case "late-post-change":
                result(th,mode,actual,"screen_changed",input.taps==1&&log.permits==1&&send.taps==0,log);break;
            case "stale-baseline":
                result(th,mode,actual,"comment_history_unavailable",input.taps==2&&input.label.isEmpty()&&log.permits==0&&send.taps==0,log);break;
            default: result(th,mode,actual,"uncertain",send.taps==(verify?0:1)&&log.receipt==null,log);
        }
    }

    public static void main(String[] args) throws Exception {
        for (boolean th:new boolean[]{false,true}) {
            for (String mode:List.of("ok","already","verify","redirect","quoted","duplicate","recycled","false","changed-window","sibling","single-card")) like(th,mode);
            for (String op:th?List.of("favorite","repost"):List.of("favorite")) {
                menu(th,op,false,false,false);
                menu(th,op,false,true,false);
                menu(th,op,true,false,false);
                if (op.equals("favorite")) menu(th,op,false,false,true);
            }
            view(th,false,false);view(th,true,false);view(th,false,true);
            for (String mode:List.of("ok","draft","reply-context","mode-conflict","late-post-change","old-only","stale-baseline","wrong-author","verify-success","verify-missing","actor-before-input","actor-before-send","draft-description","native-hint","failed-row-description","id-in-body"))
                comment(th,mode);
        }
    }
}
