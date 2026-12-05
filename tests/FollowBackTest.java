package local.matrih.plus.test;

import java.util.ArrayList;
import java.util.Arrays;
import java.util.Collections;
import java.util.List;
import org.json.JSONArray;
import org.json.JSONObject;

public final class FollowBackTest {
    private static ScrapeUsers.Node node(String id, String text, boolean clickable, ScrapeUsers.Node... children) {
        return new ScrapeUsers.Node(id,text,"",clickable,false,false,false,Arrays.asList(children));
    }
    private static ScrapeUsers.Node row(boolean threads,String handle,String state,boolean clickable) {
        ScrapeUsers.Node button=node(threads?"BdsButton":"follow_list_row_large_follow_button",state,clickable);
        if (threads) return node("FollowingGraphUserCellRow","",false,
            node("BdsPeopleCell","",false,node("ig_text",handle,false),node("ig_text","Display Name",false),button));
        return node("follow_list_row","",true,node("follow_list_username",handle,false),button);
    }
    private static ScrapeUsers.Node sheet(boolean threads,String owner,ScrapeUsers.Node... rows) {
        return node(threads?"ProfileFollowersSheet":"follow_list_container","",false,
            node("follow_list_header","",false,node("follow_list_owner_username",owner,false)),
            node("followers_list","",false,rows));
    }
    private static void check(boolean value, String label) {
        if (!value) throw new AssertionError(label);
    }

    private static final class Screen implements FollowBack.Screen {
        final boolean threads;
        boolean stale, disappear, requested, tapFalse, draft;
        int taps, messages;
        String body="Follow back";
        Screen(boolean threads) {this.threads=threads;}
        @Override public boolean open(boolean verifyOnly) {return true;}
        @Override public FollowBack.Page page() {
            ScrapeUsers.Node observed=disappear && taps>0?row(threads,"another","Following",true):row(threads,"alice",body,true);
            return FollowBack.list(sheet(threads,"owner",observed),"owner",threads);
        }
        @Override public boolean click(FollowBack.Page page,FollowBack.Row row) {
            if(stale) throw new SelectedComments.StaleScreen();
            taps++;
            if (!tapFalse) body=requested?"Requested":"Following";
            return !tapFalse;
        }
        @Override public boolean advance(FollowBack.Page page) {return false;}
        @Override public boolean end(FollowBack.Page page) {return true;}
        @Override public String message(String recipient,JSONObject held) {messages++;return draft?"existing_draft":"confirmed";}
        @Override public void pause(long millis) {}
    }

    private static final class Run {
        final Screen screen;
        final List<String> steps=new ArrayList<>();
        Run(boolean threads) {screen=new Screen(threads);}
        String run(JSONObject held) throws Exception {
            JSONObject state=new JSONObject().put("seen",new JSONArray()).put("used",0).put("held",held)
                .put("pending_messages",new JSONArray());
            return new FollowBack(screen,event->{
                String name=event.getString("event");
                steps.add(name+"/"+event.optString("outcome"));
                return "follow_back_permit".equals(name)?"00000000-0000-0000-0000-000000000001":"ok";
            },"owner",screen.threads,1,true,state).run();
        }
    }

    private static void route(boolean threads) throws Exception {
        FollowBack.Page allowed=FollowBack.list(sheet(threads,"owner",row(threads,"alice","Follow back",true)),"owner",threads);
        check(allowed!=null&&allowed.rows.size()==1,"bound follower");
        check(FollowBack.list(sheet(threads,"foreign",row(threads,"alice","Follow back",true)),"owner",threads)==null,"foreign list");
        FollowBack.Page duplicate=FollowBack.list(sheet(threads,"owner",row(threads,"alice","Follow back",true),
            row(threads,"ALICE","Follow back",false)),"owner",threads);
        check(duplicate.rows.isEmpty(),"disabled duplicate remains ambiguous");
        FollowBack.Page recommendation=FollowBack.list(sheet(threads,"owner",node("recommendations","",false,
            row(threads,"alice","Follow back",true))),"owner",threads);
        check(recommendation.rows.isEmpty(),"recommendation branch");
        Run confirmed=new Run(threads);
        check(confirmed.run(null).equals("limit")&&confirmed.screen.taps==1&&confirmed.screen.messages==1,"confirmed follows and sends");
        Run requested=new Run(threads);
        requested.screen.requested=true;
        check(requested.run(null).equals("limit")&&requested.screen.messages==0&&requested.steps.contains("follow_back_result/requested"),"request is not follow");
        Run already=new Run(threads);
        already.screen.body="Following";
        check(already.run(null).equals("end")&&already.screen.taps==0&&already.screen.messages==0,"existing relationship");
        Run disappeared=new Run(threads);
        disappeared.screen.disappear=true;
        check(disappeared.run(null).equals("uncertain")&&disappeared.screen.messages==0,"vanishing row");
        Run rejected=new Run(threads);
        rejected.screen.tapFalse=true;
        check(rejected.run(null).equals("uncertain")&&rejected.screen.messages==0,"false tap");
        Run stale=new Run(threads);
        stale.screen.stale=true;
        check(stale.run(null).equals("limit")&&stale.screen.taps==0&&stale.steps.contains("follow_back_result/not_tapped"),"stale frame");
        Run verify=new Run(threads);
        verify.screen.body="Following";
        check(verify.run(new JSONObject().put("operation","follow").put("recipient","alice")).equals("verified")&&
            verify.screen.taps==0&&verify.screen.messages==0,"readback only");
        Run draft=new Run(threads);
        draft.screen.draft=true;
        check(draft.run(null).equals("limit")&&draft.steps.contains("follow_back_message_skip/"),"message skip is separate");
        System.out.println((threads?"Threads":"Instagram")+" follower routes: 12 passed");
    }

    private static SelectedComments.Node dm(String id,String value,SelectedComments.Tap tap,SelectedComments.Input input,SelectedComments.Node... children) {
        return new SelectedComments.Node(id,value,"",-1,tap,null,input,Arrays.asList(children));
    }

    private static final class InstagramChat implements ThreadsDirectMessage.Screen,ThreadsDirectMessage.Journal {
        final String body="one\n###\nthree";
        String draft="",peer="alice",dialog="chat_1",outcome;
        int sends,permits,writes;
        boolean sent,old,replaceOnPermit,noNew;
        @Override public SelectedComments.Node root() {
            List<SelectedComments.Node> messages=new ArrayList<>();
            if (old) messages.add(message("old"));
            if (sent && !noNew) messages.add(message("new"));
            return dm("app","",null,null,dm("direct_thread_screen","",null,null,
                dm("direct_thread_header","",null,null,dm("direct_thread_username",peer,null,null),dm("direct_thread_id",dialog,null,null)),
                dm("direct_thread_message_count",String.valueOf(messages.size()),null,null),
                dm("direct_message_list","",null,null,messages.toArray(new SelectedComments.Node[0])),
                dm("direct_thread_composer","",null,null,dm("row_thread_composer_edittext",draft,null,text->{writes++;draft=text;return true;}),
                    dm("row_thread_composer_send_button_container","",()->{sends++;sent=true;draft="";return true;},null))));
        }
        private SelectedComments.Node message(String id) {
            return dm("direct_outgoing_message","",null,null,dm("direct_message_id",id,null,null),dm("direct_message_text",body,null,null),
                dm("direct_message_status","sent",null,null));
        }
        @Override public void pause(long duration) {}
        @Override public boolean back(){return false;}
        @Override public String permit(String owner,String peer){throw new AssertionError("baseline required");}
        @Override public String permitWithProof(String owner,String peer,String id,java.util.Set<String> ids,String text) {
            check(text.equals(body)&&id.equals(dialog)&&ids.contains("old")==old,"exact frozen baseline");
            permits++;
            if (replaceOnPermit) this.peer="mallory";
            return "00000000-0000-0000-0000-000000000001";
        }
        @Override public void result(String permit,String result) {outcome=result;}
        ThreadsDirectMessage worker() {return new ThreadsDirectMessage(this,this,"owner","alice",body,true,true);}
    }

    private static void message() throws Exception {
        InstagramChat normal=new InstagramChat(); normal.old=true;
        check(normal.worker().run().equals("confirmed")&&normal.sends==1,"IG fresh outgoing record");
        int writes=normal.writes;
        check(normal.worker().verify("chat_1",Collections.singleton("old")).equals("confirmed")&&normal.writes==writes&&normal.sends==1,"IG positive readback");
        InstagramChat reused=new InstagramChat(); reused.old=true; reused.noNew=true;
        check(reused.worker().run().equals("uncertain")&&reused.sends==1,"IG same old text and cleared draft");
        InstagramChat foreign=new InstagramChat(); foreign.replaceOnPermit=true;
        check(foreign.worker().run().equals("not_tapped")&&foreign.sends==0,"IG changed recipient");
        InstagramChat draft=new InstagramChat(); draft.draft="existing draft";
        check(draft.worker().run().equals("existing_draft")&&draft.permits==0&&draft.writes==0,"IG leaves draft");
        check(normal.worker().verify("chat_2",Collections.singleton("old")).equals("uncertain")&&normal.writes==writes,"IG wrong dialogue readback");
        System.out.println("Instagram optional DM: 6 passed");
    }

    public static void main(String... args) throws Exception { route(false);route(true);message(); }
}
