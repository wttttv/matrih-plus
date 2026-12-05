package local.matrih.plus.test;

import android.app.UiAutomation;
import android.view.accessibility.AccessibilityNodeInfo;
import android.view.accessibility.AccessibilityWindowInfo;
import androidx.test.uiautomator.UiDevice;
import java.io.IOException;
import org.json.JSONObject;

public final class ProfileActionAdapterTest {
    private static final String PKG="fixture.app";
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

    private static AccessibilityNodeInfo own(boolean th) {
        AccessibilityNodeInfo tab=node(th,th?"barcelona_tab_profile":"profile_tab","");
        tab.clickable=true;tab.selected=true;
        AccessibilityNodeInfo bar=node(th,th?"tabs_bottom_bar":"tab_bar","",tab);
        AccessibilityNodeInfo name=node(th,th?"ig_text":"action_bar_title","owner");
        if (th) return root(true,bar,node(true,"ProfileScreen","",node(true,"Username","",name),
            node(true,"profile_screen_profile_settings","")));
        return root(false,bar,node(false,"profile_header_edit_profile",""),name);
    }

    private static void run(boolean th,String mode,String expected,String outcome,int taps,int confirms) throws Exception {
        class Transition extends UiAutomation {
            int rootReadsBeforeChallenge;
            @Override public AccessibilityNodeInfo getRootInActiveWindow() {
                AccessibilityNodeInfo current=super.getRootInActiveWindow();
                if (rootReadsBeforeChallenge>0 && --rootReadsBeforeChallenge==0)
                    foreground=i->"topResumedActivity= ActivityRecord {obj u10 fixture.app/.ChallengeActivity t1}";
                return current;
            }
        }
        Transition ui=new Transition();
        ui.root=own(th);
        boolean unfollow=mode.startsWith("unfollow"), verify=mode.startsWith("verify");
        String initial=unfollow || mode.equals("already") || verify?"Following":mode.equals("pending")?"Requested":"Follow";
        AccessibilityNodeInfo name=node(th,th?"ig_text":"action_bar_title","alice");
        AccessibilityNodeInfo button=node(th,th?"profile_screen_follow_button":"profile_header_follow_button",initial);
        button.clickable=true;
        AccessibilityNodeInfo pane=node(th,th?"ProfileScreen":"profile_screen","",
            th?node(th,"Username","",name):name,button);
        AccessibilityNodeInfo visit=root(th,pane);
        AccessibilityNodeInfo yes=node(th,"primary_button","Unfollow");
        yes.clickable=true;
        AccessibilityNodeInfo title=node(th,"dialog_title",mode.equals("unfollow-wrong-dialog")?"Unfollow @bob?":"Unfollow @alice?");
        AccessibilityNodeInfo dialog=node(th,"dialog_container","",title,yes);
        button.onAction=i->{
            if (unfollow && !mode.equals("unfollow-direct")) visit.children=new AccessibilityNodeInfo[]{pane,dialog};
            else button.label=unfollow?"Follow":mode.equals("requested")?"Requested":"Following";
            if (mode.equals("wrong-readback")) name.label="bob";
            if (mode.equals("challenge-on-readback")) ui.rootReadsBeforeChallenge=3;
            return !mode.equals("returns-false");
        };
        yes.onAction=i->{visit.children=new AccessibilityNodeInfo[]{pane};button.label="Follow";return true;};
        JSONObject req=new JSONObject().put("platform",th?"threads":"instagram").put("package",PKG).put("username","owner")
            .put("android_user",10).put("access_method","direct").put("verify",verify).put("recipient","alice")
            .put("operation",unfollow?"unfollow":"follow");
        String[] saved={null};
        int[] grants={0};
        String result;
        try {
            result=ProfileActionPhone.run(ui,new UiDevice(PKG),req,event->{
                if (!event.optString("recipient").equals("alice") || !event.optString("owner").equals("owner")) throw new AssertionError("wrong event identity");
                switch (event.optString("event")) {
                    case "profile_action_navigate": ui.root=visit;return "ok";
                    case "profile_action_permit":
                        if (verify) throw new AssertionError("verify requested a permit");
                        grants[0]++;
                        if (mode.equals("refresh-drift")) button.onRefresh=()->name.label="bob";
                        if (mode.equals("android-user-drift")) ui.foreground=i->"topResumedActivity= ActivityRecord {obj u0 fixture.app/.Activity t1}";
                        if (mode.equals("duplicate-on-refresh")) button.onRefresh=()->pane.children=new AccessibilityNodeInfo[]{pane.children[0],button,
                            node(th,th?"profile_screen_follow_button":"profile_header_follow_button","Follow")};
                        if (mode.equals("lost-grant")) throw new IOException("bus closed");
                        return PERMIT;
                    case "profile_action_continue":
                        if (grants[0]>0 && mode.equals("stop")) throw new IOException("stopped");
                        return "ok";
                    case "profile_action_confirm":
                        if (mode.equals("unfollow-dialog-drift")) yes.onRefresh=()->title.label="Unfollow @bob?";
                        if (mode.equals("unfollow-confirm-loss")) throw new IOException("confirm reply lost");
                        return "ok";
                    case "profile_action_observe":case "profile_action_result":case "profile_action_readback":
                        if (saved[0]!=null) throw new AssertionError("multiple results");
                        saved[0]=event.optString("outcome");
                        return "ok";
                    default: throw new AssertionError(event.optString("event"));
                }
            });
        } catch (IOException transport) {
            if (!mode.equals("stop") && !mode.equals("lost-grant") && !mode.equals("unfollow-confirm-loss")) throw transport;
            result="lost";
        }
        if (!expected.equals(result) || !java.util.Objects.equals(saved[0],outcome) || button.taps!=taps || yes.taps!=confirms)
            throw new AssertionError(mode+" "+result+" outcome="+saved[0]+" clicks="+button.taps+"/"+yes.taps);
        System.out.println((th?"Threads":"Instagram")+" "+mode+" "+result+" "+button.taps+"/"+yes.taps+" "+saved[0]);
    }

    private static void search(boolean th,String mode,int targets,int restarts) throws Exception {
        UiAutomation ui=new UiAutomation();
        AccessibilityNodeInfo start=own(th);
        AccessibilityNodeInfo opener=node(th,th?"main_feed_search_button":"search_tab","");opener.clickable=true;
        AccessibilityNodeInfo home=node(th,"barcelona_tab_main_feed","");home.clickable=true;
        home.onAction=i->{ui.root=root(th,node(th,"MainFeedScreen","",opener));return true;};
        AccessibilityNodeInfo[] tabs=start.children;
        start.children=java.util.Arrays.copyOf(tabs,tabs.length+1);
        start.children[tabs.length]=th?home:opener;
        AccessibilityNodeInfo input=node(th,th?"BdsSearchBarInput":"action_bar_search_edit_text","");input.editable=true;
        AccessibilityNodeInfo alice=node(th,th?"BdsPeopleCell":"row_search_user_username",th?"":"@Alice",
            th?new AccessibilityNodeInfo[]{node(true,"ig_text","@Alice")}:new AccessibilityNodeInfo[0]);alice.clickable=true;
        AccessibilityNodeInfo bob=node(th,th?"BdsPeopleCell":"row_search_user_username",th?"":"@Bob",
            th?new AccessibilityNodeInfo[]{node(true,"ig_text","@Bob")}:new AccessibilityNodeInfo[0]);bob.clickable=true;
        AccessibilityNodeInfo search=node(th,"SearchScreen","",input);
        opener.onAction=i->{ui.root=root(th,search);return true;};
        int[] restart={0};
        input.onAction=i->{
            if (mode.equals("retry") && restart[0]==0) return true;
            search.children=mode.equals("missing")?new AccessibilityNodeInfo[]{input,bob}:new AccessibilityNodeInfo[]{input,bob,alice};
            return true;
        };
        AccessibilityNodeInfo label=node(th,th?"ig_text":"action_bar_title","alice");
        AccessibilityNodeInfo button=node(th,th?"profile_screen_follow_button":"profile_header_follow_button","Follow");
        button.clickable=true;
        alice.onAction=i->{ui.root=root(th,node(th,th?"ProfileScreen":"profile_screen","",
            th?node(th,"Username","",label):label,button));return true;};
        button.onAction=i->{button.label="Following";return true;};
        ui.root=start;
        JSONObject req=new JSONObject().put("platform",th?"threads":"instagram").put("package",PKG).put("username","owner")
            .put("android_user",10).put("access_method","search").put("verify",false).put("recipient","alice").put("operation","follow");
        String result=ProfileActionPhone.run(ui,new UiDevice(PKG),req,event->{
            if (event.optString("event").equals("profile_action_restart")) {restart[0]++;input.label="";ui.root=start;}
            if (event.optString("event").equals("profile_action_navigate")) throw new AssertionError("unexpected direct fallback");
            return event.optString("event").equals("profile_action_permit")?PERMIT:"ok";
        });
        if (!result.equals(targets==1?"done":"profile_unavailable") || button.taps!=targets || alice.taps!=targets || bob.taps!=0 || restart[0]!=restarts)
            throw new AssertionError(mode+" "+result+" clicks="+alice.taps+"/"+button.taps+" restart="+restart[0]);
        System.out.println((th?"Threads":"Instagram")+" search "+mode+" "+result+" "+alice.taps+"/"+button.taps+" restart="+restart[0]);
    }

    public static void main(String[] args) throws Exception {
        for (boolean th:new boolean[]{false,true}) {
            run(th,"follow","done","confirmed",1,0);
            run(th,"requested","done","requested",1,0);
            run(th,"pending","done","pending_before",0,0);
            run(th,"already","done","already",0,0);
            run(th,"unfollow-direct","done","confirmed",1,0);
            run(th,"unfollow-dialog","done","confirmed",1,1);
            run(th,"unfollow-wrong-dialog","uncertain",null,1,0);
            run(th,"unfollow-dialog-drift","uncertain",null,1,0);
            run(th,"unfollow-confirm-loss","lost",null,1,0);
            run(th,"refresh-drift","screen_changed","not_tapped",0,0);
            run(th,"duplicate-on-refresh","screen_changed","not_tapped",0,0);
            run(th,"android-user-drift","screen_changed","not_tapped",0,0);
            run(th,"wrong-readback","uncertain",null,1,0);
            run(th,"challenge-on-readback","uncertain",null,1,0);
            run(th,"returns-false","uncertain",null,1,0);
            run(th,"lost-grant","lost",null,0,0);
            run(th,"stop","lost",null,0,0);
            run(th,"verify","done","confirmed",0,0);
            search(th,"exact",1,0);
            search(th,"missing",0,0);
        }
        search(true,"retry",1,1);
    }
}
