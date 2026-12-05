package local.matrih.plus.test;

import java.util.ArrayList;
import java.util.Arrays;
import java.util.List;
import local.matrih.plus.test.SelectedComments.Node;

public final class ThreadsDirectMessageTest {
    private static Node node(String id,Node... children){
        return new Node(id,"","",-1,null,null,null,Arrays.asList(children));
    }
    private static Node field(String id,String value){
        return new Node(id,value,"",-1,null,null,null,List.of());
    }
    private static Node tap(String id,SelectedComments.Tap action,Node... children){
        return new Node(id,"","",-1,action,null,null,Arrays.asList(children));
    }
    private static Node edit(String id,String value,SelectedComments.Input input){
        return new Node(id,value,"",-1,null,null,input,List.of());
    }
    private static final class Fixture implements ThreadsDirectMessage.Screen, ThreadsDirectMessage.Journal {
        final String body="Первая строка\n\nВторая строка";
        String peer="recipient", resultHandle="recipient", query="", sender="sender", draft="";
        String takeoverPeer, takeoverDialog, replacementDialog, receiptStatus, overridePermit;
        String dialogId="thread-1";
        final List<String> events=new ArrayList<>();
        int stage,taps,opened;
        boolean differentDisplayClaim,duplicateSearch,competingSend,oldHidden,sent,foreignReceipt,unsafeClick,clearedOnly,incoming,makeStale;
        boolean loseSenderOnPermit, hideSender, hideOnOpen, hideUntilReady;
        boolean group;
        @Override public Node root(){
            Node owner=hideUntilReady?node("inactive"):field("current_account_username",sender);
            if(stage==0)return node("app",owner,
                tap("barcelona_tab_messaging",()->{stage=1;return true;}));
            if(stage==1)return node("app",owner,node("messaging_inbox_screen",
                tap("messaging_create_chat_icon",()->{stage=2;return true;})));
            if(stage==2){
                Node target=tap("messaging_search_result_row_"+resultHandle,()->{stage=3;opened++;hideSender=hideOnOpen;return true;},
                    field("ig_text","recipient"),
                    field("messaging_search_result_username",differentDisplayClaim?"other":resultHandle));
                Node search=edit("messaging_create_chat_search_bar",query,val->{query=val;return true;});
                Node rows=duplicateSearch ? node("messaging_search_results",target,target) : node("messaging_search_results",target);
                return node("app",owner,node("messaging_create_chat_screen",search,rows));
            }
            Node header=node("thread_view_header",field("messaging_thread_id",dialogId),
                node("BdsPeopleCell",field("messaging_thread_header_username",peer)));
            Node editor=edit("messaging_message_box",draft,value->{draft=value;return true;});
            Node button=tap("messaging_send_button",()->{
                if (makeStale) throw new SelectedComments.StaleScreen();
                taps++;
                if (unsafeClick) return false;
                draft="";
                sent=true;
                if(replacementDialog!=null) dialogId=replacementDialog;
                return true;
            });
            List<Node> messages=new ArrayList<>();
            if(sent && !clearedOnly){
                List<Node> fields=new ArrayList<>();
                fields.add(field("messaging_message_id",oldHidden?"old":"created"));
                fields.add(field("messaging_message_text",body));
                fields.add(field("messaging_message_recipient",foreignReceipt?"other":peer));
                if(receiptStatus!=null) fields.add(field("messaging_message_status",receiptStatus));
                messages.add(node(incoming?"messaging_incoming_message":"messaging_outgoing_message",fields.toArray(new Node[0])));
            }
            Node count=field("messaging_message_count",oldHidden?"1":String.valueOf(messages.size()));
            Node list=node("IgLazyColumn",messages.toArray(new Node[0]));
            Node composer=competingSend && !draft.isEmpty() ? node("messaging_composer",editor,button,button)
                : node("messaging_composer",editor,button);
            Node chat=group?node("messaging_thread_screen",header,count,list,composer,
                node("messaging_group_participants",field("messaging_recipient_username","other"))):
                node("messaging_thread_screen",header,count,list,composer);
            return hideSender || hideUntilReady && draft.isEmpty() ? node("app",chat) :
                node("app",field("current_account_username",sender),chat);
        }
        @Override public void pause(long millis){}
        @Override public boolean back(){stage=0;return true;}
        @Override public String permit(String owner,String recipient){
            events.add("permit:"+owner+":"+recipient);
            if(takeoverPeer!=null)peer=takeoverPeer;
            if(takeoverDialog!=null)dialogId=takeoverDialog;
            if(loseSenderOnPermit)hideSender=true;
            return overridePermit==null?"00000000-0000-4000-8000-000000000001":overridePermit;
        }
        @Override public void result(String permit,String outcome){events.add(outcome);}
        String run() throws Exception{
            return new ThreadsDirectMessage(this,this,"sender","recipient",body).run();
        }
    }
    private static void check(boolean ok,String name){if(!ok)throw new AssertionError(name);}
    public static void main(String[] args)throws Exception{
        Fixture good=new Fixture();
        check(good.run().equals("confirmed") && good.taps==1 && good.events.equals(List.of("permit:sender:recipient","confirmed")),"correct dialog and multiline");
        Fixture falseResult=new Fixture();falseResult.resultHandle="recipient2";
        check(falseResult.run().equals("recipient_not_found") && falseResult.opened==0 && falseResult.events.isEmpty(),"display name cannot replace row ID");
        Fixture claim=new Fixture();claim.differentDisplayClaim=true;
        check(claim.run().equals("recipient_not_found") && claim.opened==0,"search username contradicts row ID");
        Fixture duplicate=new Fixture();duplicate.duplicateSearch=true;
        check(duplicate.run().equals("recipient_not_found") && duplicate.taps==0,"ambiguous search row");
        Fixture wrongChat=new Fixture();wrongChat.peer="other";
        check(wrongChat.run().equals("dialog_mismatch") && wrongChat.taps==0 && wrongChat.events.isEmpty(),"wrong dialog");
        Fixture persistedDraft=new Fixture();persistedDraft.draft="Existing draft";
        check(persistedDraft.run().equals("existing_draft") && persistedDraft.taps==0,"preserve draft");
        Fixture otherSender=new Fixture();otherSender.sender="another";
        check(otherSender.run().equals("owner_mismatch") && otherSender.events.isEmpty(),"wrong sender");
        Fixture afterPermit=new Fixture();afterPermit.takeoverPeer="other";
        check(afterPermit.run().equals("not_tapped") && afterPermit.taps==0 && afterPermit.events.contains("not_tapped"),"changed after permit");
        Fixture wrongId=new Fixture();wrongId.takeoverDialog="thread-2";
        check(wrongId.run().equals("not_tapped") && wrongId.taps==0,"same handle in a changed explicit dialog");
        Fixture receiptId=new Fixture();receiptId.replacementDialog="thread-2";
        check(receiptId.run().equals("uncertain") && receiptId.taps==1,"changed explicit dialog cannot confirm");
        Fixture ownerHidden=new Fixture();ownerHidden.loseSenderOnPermit=true;
        check(ownerHidden.run().equals("not_tapped") && ownerHidden.taps==0,"previously visible sender vanished after permit");
        Fixture senderGoneAtOpen=new Fixture();senderGoneAtOpen.hideOnOpen=true;
        check(senderGoneAtOpen.run().equals("owner_mismatch") && senderGoneAtOpen.events.isEmpty(),"search sender disappeared in dialog");
        Fixture senderGoneAfterReady=new Fixture();senderGoneAfterReady.hideUntilReady=true;senderGoneAfterReady.loseSenderOnPermit=true;
        check(senderGoneAfterReady.run().equals("not_tapped") && senderGoneAfterReady.taps==0,"newly visible sender disappeared");
        Fixture competing=new Fixture();competing.competingSend=true;
        check(competing.run().equals("composer_unavailable") && competing.taps==0 && competing.events.isEmpty(),"duplicate send action");
        Fixture reused=new Fixture();reused.makeStale=true;
        check(reused.run().equals("not_tapped") && reused.taps==0 && reused.draft.isEmpty(),"recycled control and own staged cleanup");
        reused.makeStale=false;
        check(reused.run().equals("confirmed") && reused.taps==1,"retry after cleaning our staged draft");
        Fixture explicit=new Fixture();explicit.unsafeClick=true;
        check(explicit.run().equals("uncertain") && explicit.taps==1,"false terminal API response is ambiguous");
        Fixture historical=new Fixture();historical.oldHidden=true;
        check(historical.run().equals("uncertain") && historical.taps==1,"old bubble becoming visible");
        Fixture clear=new Fixture();clear.clearedOnly=true;
        check(clear.run().equals("uncertain") && clear.taps==1,"cleared composer");
        Fixture wrongReceipt=new Fixture();wrongReceipt.foreignReceipt=true;
        check(wrongReceipt.run().equals("uncertain") && wrongReceipt.taps==1,"receipt directed to other user");
        Fixture incomingReceipt=new Fixture();incomingReceipt.incoming=true;
        check(incomingReceipt.run().equals("uncertain") && incomingReceipt.taps==1,"incoming echo");
        Fixture failed=new Fixture();failed.receiptStatus="Failed";
        check(failed.run().equals("uncertain") && failed.taps==1,"failed delivery tag");
        Fixture expired=new Fixture();expired.overridePermit="held";
        check(expired.run().equals("held") && expired.taps==0,"duplicate not resolved");
        Fixture repeated=new Fixture();repeated.overridePermit="already_sent";
        check(repeated.run().equals("already_sent") && repeated.taps==0,"previously sent target");
        System.out.println("Threads direct messages: 24 JVM cases passed");
        Fixture strict=new Fixture();strict.receiptStatus="sent";
        check(new ThreadsDirectMessage(strict,strict,"sender","recipient",strict.body,false,true).run().equals("confirmed")&&strict.taps==1,"Threads follow-back optional DM");
        Fixture strictMissing=new Fixture();
        check(new ThreadsDirectMessage(strictMissing,strictMissing,"sender","recipient",strictMissing.body,false,true).run().equals("uncertain")&&strictMissing.taps==1,"Threads optional DM requires sent status");
        Fixture strictGroup=new Fixture();strictGroup.group=true;strictGroup.receiptStatus="sent";
        check(new ThreadsDirectMessage(strictGroup,strictGroup,"sender","recipient",strictGroup.body,false,true).run().equals("dialog_mismatch")&&strictGroup.taps==0,"Threads group marker outside header");
        System.out.println("Threads follow-back optional DM: 3 JVM cases passed");
    }
}
