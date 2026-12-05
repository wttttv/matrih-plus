package local.matrih.plus.test;

import java.io.IOException;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.List;

public class SelectedCommentsTest {
    private static SelectedComments.Node node(String id, SelectedComments.Node... children) {
        return new SelectedComments.Node(id,"","",-1,null,null,null,Arrays.asList(children));
    }
    private static SelectedComments.Node field(String id,String value) {
        return new SelectedComments.Node(id,value,"",-1,null,null,null,List.of());
    }
    private static SelectedComments.Node tap(String id,String label,SelectedComments.Tap action) {
        return new SelectedComments.Node(id,"",label,-1,action,null,null,List.of());
    }
    private static class Fixture implements SelectedComments.Screen, SelectedComments.Journal {
        final boolean threads;
        String shownPost="PostA", shownTarget="123", replyTarget="123", replyPost="PostA", placed="123", typed="";
        boolean liked, composer, sent, disappear, ownReply, fakeLike, wrongButton, repeated, loseReply, actionLabel,
            inconsistentId, unrelatedList, contextButton, hiddenExisting, nestedNeighbor, ownerConflict, authorConflict, wrongReplyPost;
        int likeTaps, sendTaps, index;
        final List<String> events=new ArrayList<>();
        Fixture(boolean threads) { this.threads=threads; }
        String run(String target,boolean like,String answer) throws Exception {
            return new SelectedComments(threads,this,this,"PostA",target,"owner").run(like,answer);
        }
        private SelectedComments.Node nested() {
            SelectedComments.Node body=actionLabel ? node("reply_action_button",field("ig_text","answer")) : field("comment_body","answer");
            return node("replies_container",node("comment_row",field("comment_id","reply-result"),authorConflict ?
                new SelectedComments.Node("reply_author_username","owner","other",-1,null,null,null,List.of()) :
                field("reply_author_username","owner"),body,
                field("post_shortcode",wrongReplyPost?"PostB":"PostA")));
        }
        private SelectedComments.Node row(String comment,int position) {
            List<SelectedComments.Node> children=new ArrayList<>();
            children.add(inconsistentId
                ? new SelectedComments.Node("comment_id",comment,"other_id",-1,null,null,null,List.of())
                : field("comment_id",comment));
            children.add(field("comment_username","reader"));
            children.add(field("comment_body","Like"));
            if (comment.equals(shownTarget)) {
                if (fakeLike) children.add(tap("ig_text","Like",()->{likeTaps++;return true;}));
                else children.add(tap(threads ? liked?"feed_post_ufi_unlike_button":"feed_post_ufi_like_button"
                    : "row_feed_comment_textview_like_button",liked?"Unlike":"Like",()->{liked=true;likeTaps++;return true;}));
                children.add(tap(threads ? "feed_post_ufi_reply_button" : "row_comment_reply_button","Reply",()->{composer=true;return true;}));
            }
            boolean shownReply=sent && placed.equals(comment) && ownReply;
            if (shownReply) children.add(nested());
            children.add(field("comment_reply_count",shownReply || (hiddenExisting && placed.equals(comment)) ? "1" : "0"));
            return new SelectedComments.Node("comment_row","","",position,null,null,null,children);
        }
        @Override public SelectedComments.Node root() {
            List<SelectedComments.Node> nodes=new ArrayList<>();
            nodes.add(ownerConflict ? new SelectedComments.Node("current_account_username","owner","other",-1,null,null,null,List.of()) :
                field("current_account_username","owner"));
            SelectedComments.Node post=field("post_shortcode",shownPost);
            if (disappear) nodes.add(node("post_permalink_screen",post));
            else {
                SelectedComments.Node list=node(threads ? "permalink_replies_list" : "comment_list",
                    row(shownTarget,index), row(repeated ? shownTarget : "999",1));
                if (unrelatedList) {
                    nodes.add(node("post_permalink_screen",post));
                    nodes.add(node("other_card",list));
                } else if (nestedNeighbor) nodes.add(node("post_permalink_screen",
                    node("recommended_post_card",post),node("other_post_card",list)));
                else nodes.add(node("post_permalink_screen",post,list));
            }
            if (composer) {
                SelectedComments.Node editor=new SelectedComments.Node(
                    threads?"new_thread_screen_composer":"layout_comment_thread_edittext",typed,"",-1,null,null,
                    value->{typed=value;return true;},List.of());
                SelectedComments.Node send=tap(threads?"new_thread_screen_post_button":"layout_comment_thread_post_button_icon",
                    "Post",()->{composer=false;sent=true;typed="";sendTaps++;return true;});
                SelectedComments.Node binding=node("reply_composer_context",field("reply_context_post_shortcode",replyPost),
                    field("reply_context_comment_id",replyTarget));
                if (contextButton) {
                    binding=node("reply_composer_context",field("reply_context_post_shortcode",replyPost),
                        field("reply_context_comment_id",replyTarget),send);
                    nodes.add(node("reply_composer",binding,editor));
                } else {
                    nodes.add(wrongButton?node("reply_composer",binding,editor):node("reply_composer",binding,editor,send));
                }
                if(wrongButton)nodes.add(send);
            }
            return node("screen",nodes.toArray(new SelectedComments.Node[0]));
        }
        @Override public void pause(long millis) {}
        @Override public boolean scroll(SelectedComments.Node list) { return false; }
        @Override public String permit(String post,String comment,String operation) {
            events.add(operation+":"+comment);
            if (loseReply && "reply".equals(operation)) { replyTarget="999"; }
            return operation;
        }
        @Override public void result(String permit,String outcome) throws IOException { events.add(permit+":"+outcome); }
        @Override public void note(String code) { events.add(code); }
    }
    private static void check(boolean pass,String name) {
        if (!pass) throw new AssertionError(name);
    }
    public static void main(String[] args) throws Exception {
        for(boolean threads:new boolean[]{false,true}) {
            Fixture success=new Fixture(threads);success.ownReply=true;
            check(success.run(null,true,"answer").equals("complete"),"top success");
            check(success.likeTaps==1 && success.sendTaps==1 && success.events.equals(
                List.of("like:123","like:confirmed","reply:123","reply:confirmed")),"separate effects");
            Fixture pending=new Fixture(threads);pending.ownReply=true;pending.placed="999";
            check(pending.run("123",true,"answer").equals("uncertain") && pending.sendTaps==1 &&
                pending.events.contains("like:confirmed") && pending.events.contains("reply:uncertain"),"wrong branch does not confirm");
            Fixture repeated=new Fixture(threads);repeated.repeated=true;
            check(repeated.run("123",true,"answer").equals("skipped") && repeated.likeTaps==0,"multiple matching rows");
            Fixture adjacent=new Fixture(threads);adjacent.unrelatedList=true;
            check(adjacent.run("123",true,null).equals("skipped") && adjacent.likeTaps==0,"post and list in different cards");
            Fixture nestedConflict=new Fixture(threads);nestedConflict.nestedNeighbor=true;
            check(nestedConflict.run("123",true,null).equals("skipped") && nestedConflict.likeTaps==0,"unrelated nested cards cannot establish the owner of a list");
            Fixture wrongOwner=new Fixture(threads);wrongOwner.ownerConflict=true;
            check(wrongOwner.run("123",true,null).equals("skipped") && wrongOwner.likeTaps==0,"conflicting visible owner");
            Fixture wrongAuthor=new Fixture(threads);wrongAuthor.ownReply=true;wrongAuthor.authorConflict=true;
            check(wrongAuthor.run("123",false,"answer").equals("uncertain") && wrongAuthor.sendTaps==1,"conflicting reply author");
            Fixture preview=new Fixture(threads);preview.contextButton=true;
            check(preview.run("123",false,"answer").equals("skipped") && preview.sendTaps==0,"send in preview context is not a composer control");
            Fixture conflict=new Fixture(threads);conflict.inconsistentId=true;
            check(conflict.run("123",true,"answer").equals("skipped") && conflict.likeTaps==0,"text and description identity conflict");
            Fixture missing=new Fixture(threads);
            check(missing.run("979",true,"answer").equals("skipped") && missing.likeTaps==0,"direct does not downgrade");
            Fixture transition=new Fixture(threads);transition.loseReply=true;
            check(transition.run("123",true,"answer").equals("skipped") && transition.sendTaps==0 &&
                transition.events.contains("reply:not_tapped"),"changed recipient after permit");
            Fixture stale=new Fixture(threads);stale.replyPost="PostB";
            check(stale.run("123",false,"answer").equals("skipped") && stale.sendTaps==0,"wrong post in composer");
            Fixture click=new Fixture(threads);click.fakeLike=true;click.wrongButton=true;
            check(click.run("123",true,"answer").equals("skipped") && click.likeTaps==0 && click.sendTaps==0,"control must belong to target");
            Fixture fake=new Fixture(threads);fake.ownReply=true;fake.actionLabel=true;
            check(fake.run("123",false,"answer").equals("uncertain") && fake.sendTaps==1,"a nested action label is not an answer");
            Fixture history=new Fixture(threads);history.ownReply=true;history.hiddenExisting=true;
            check(history.run("123",false,"answer").equals("uncertain") && history.sendTaps==1,"expanding existing history does not confirm a newly sent reply");
            Fixture otherPost=new Fixture(threads);otherPost.ownReply=true;otherPost.wrongReplyPost=true;
            check(otherPost.run("123",false,"answer").equals("uncertain") && otherPost.sendTaps==1,"returned reply points to another post");
            Fixture old=new Fixture(threads);old.liked=true;
            check(old.run("123",true,null).equals("complete") && old.likeTaps==0 && old.events.equals(List.of("already_liked")),"already liked");
            Fixture scrolled=new Fixture(threads);scrolled.index=2;
            check(scrolled.run(null,true,null).equals("skipped") && scrolled.likeTaps==0,"first visible is not first actual");
            check(scrolled.run("123",true,null).equals("complete") && scrolled.likeTaps==1,"exact after scrolling");
        }
        System.out.println("SelectedComments: 38 platform and target cases passed");
    }
}
