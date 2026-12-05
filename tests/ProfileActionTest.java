package local.matrih.plus.test;

import java.util.Arrays;
import local.matrih.plus.test.SelectedComments.Node;
import local.matrih.plus.test.ProfileAction.Profile;
import local.matrih.plus.test.ProfileAction.State;

public final class ProfileActionTest {
    private static Node node(String id,String text,String desc,boolean tap,Node... children) {
        return new Node(id,text,desc,-1,tap?()->true:null,null,null,Arrays.asList(children));
    }

    private static Node group(String id,Node... children) {return node(id,"","",false,children);}
    private static Node text(String id,String text) {return node(id,text,"",false);}
    private static Node button(String id,String title) {return node(id,title,"",true);}
    private static String scope(boolean th) {return th?"ProfileScreen":"profile_screen";}
    private static String control(boolean th) {return th?"profile_screen_follow_button":"profile_header_follow_button";}
    private static Node identity(boolean th,String handle) {return th?group("Username",text("ig_text",handle)):text("action_bar_title",handle);}

    private static void check(boolean value,String description) {if (!value) throw new AssertionError(description);}

    private static void profile(boolean th) {
        for (String label:new String[]{"Follow","Follow back","Following","Requested"}) {
            Node root=group("root",group(scope(th),identity(th,"@alice"),group("",button(control(th),label))));
            Profile profile=ProfileAction.profile(root,th);
            State state=label.equals("Following")?State.FOLLOWING:label.equals("Requested")?State.REQUESTED:State.FOLLOW;
            check(profile!=null && profile.handle.equals("alice") && profile.state==state,label);
        }
        Node blocked=group(scope(th),group("suggested_profiles",identity(th,"alice")),button(control(th),"Follow"));
        check(ProfileAction.profile(blocked,th)==null,"no identity from recommendations");
        Node foreign=group(scope(th),group("other_profile_card",identity(th,"alice")),button(control(th),"Follow"));
        check(ProfileAction.profile(foreign,th)==null,"no identity from another profile card");
        Node contradiction=group(scope(th),identity(th,"alice"),group("metadata",identity(th,"bob")),button(control(th),"Follow"));
        check(ProfileAction.profile(contradiction,th)==null,"conflicting name vetoes any result");
        Node stale=group(scope(th),identity(th,"alice"),group("unknown_card",button(control(th),"Follow")));
        check(ProfileAction.profile(stale,th).state==null,"action must belong to profile header");
        Node duplicate=group(scope(th),identity(th,"alice"),button(control(th),"Following"),text(control(th),"Following"));
        check(ProfileAction.profile(duplicate,th).state==null,"disabled copy makes control ambiguous");
        Node badState=group(scope(th),identity(th,"alice"),node(control(th),"Follow","Following",true));
        check(ProfileAction.profile(badState,th).state==null,"contradicting visible status");

        Node profile=group(scope(th),identity(th,"alice"),button(control(th),"Following"));
        Node correct=button("primary_button","Unfollow");
        Node positive=group("root",profile,group("dialog_container",group("dialog_header",text("dialog_title","Unfollow @alice?")),correct));
        check(ProfileAction.confirmation(positive,ProfileAction.profile(positive,th),"alice")==correct,"owned confirmation");
        for (Node wrong:new Node[]{
            group("root",profile,group("dialog_container",text("dialog_title","Unfollow @bob?"),correct)),
            group("root",profile,group("dialog_container",text("dialog_title","Unfollow?"),correct)),
            group("root",profile,group("dialog_container",text("dialog_title","Unfollow @alice?")),correct),
            group("root",profile,group("dialog_container",text("dialog_title","Unfollow @alice?"),correct,text("primary_button","Unfollow"))),
            group("root",profile,group("dialog_container",group("other_card",text("dialog_title","Unfollow @alice?")),correct)),
            group("root",profile,group("dialog_container",text("dialog_title","Unfollow @alice?"),group("",text("dialog_target_username","bob")),correct)),
            group("root",profile,group("dialog_container",text("dialog_title","Unfollow Bob?"),text("dialog_target_username","Alice"),correct))
        }) check(ProfileAction.confirmation(wrong,ProfileAction.profile(wrong,th),"alice")==null,"unproven confirmation");
        for (String[] captions:new String[][]{
            {"Unfollow\u00a0Alice?","Unfollow\u00a0Bob?"}, {"Unfollow  Alice?","Unfollow  Bob?"},
            {"Unfollow “Alice”?","Unfollow “Bob”?"}, {"Batal mengikuti Alice?","Batal mengikuti Bob?"},
            {"取消关注Alice？","取消关注 Bob？"}, {"取消追蹤 Alice？","取消追蹤 Bob？"},
            {"Відписатися від Alice?","Відписатися від Bob?"}, {"Unfollow: Alice?","Unfollow: Bob?"},
            {"Do you want to unfollow Alice?","Do you want to unfollow Bob?"},
        }) {
            for (String caption:captions) {
                Node dialog=group("root",profile,group("dialog_container",text("dialog_title",caption),text("dialog_target_username","alice"),correct));
                check((ProfileAction.confirmation(dialog,ProfileAction.profile(dialog,th),"alice")==correct)==caption.equals(captions[0]),caption);
                Node header=group("root",profile,group("dialog_container",group("dialog_header",text("ig_text",caption)),text("dialog_target_username","alice"),correct));
                check((ProfileAction.confirmation(header,ProfileAction.profile(header,th),"alice")==correct)==caption.equals(captions[0]),"Header: "+caption);
            }
        }
        for (String caption:new String[]{"Bob", "Remove bob from following", "Alice? Later?"}) {
            Node unknown=group("root",profile,group("dialog_container",group("dialog_header",group("header_caption_container",text("ig_text",caption))),
                text("dialog_target_username","alice"),correct));
            check(ProfileAction.confirmation(unknown,ProfileAction.profile(unknown,th),"alice")==null,"unrecognized heading "+caption);
        }
        for (String caption:new String[]{"Dialog", "Confirm unfollow", "Confirm unfollow Alice?", "Confirm unfollow Bob?", "Unknown operation on Bob"}) {
            boolean expected=caption.equals("Dialog")||caption.equals("Confirm unfollow")||caption.endsWith("Alice?");
            Node participant=text("dialog_target_username","alice");
            Node ownCaption=group("root",profile,node("dialog_container","",caption,false,participant,correct));
            check((ProfileAction.confirmation(ownCaption,ProfileAction.profile(ownCaption,th),"alice")==correct)==expected,caption);
            Node contentCaption=group("root",profile,group("dialog_container",node("dialog_content","",caption,false),participant,correct));
            check((ProfileAction.confirmation(contentCaption,ProfileAction.profile(contentCaption,th),"alice")==correct)==expected,caption);
            Node unknownWrapper=group("root",profile,group("dialog_container",node("custom_surface","",caption,false),participant,correct));
            check((ProfileAction.confirmation(unknownWrapper,ProfileAction.profile(unknownWrapper,th),"alice")==correct)==expected,caption);
        }
        for (String nested:new String[]{"alice","bob"}) {
            Node field=node("dialog_target_username","alice","",false,group("",text("ig_text",nested)));
            Node dialog=group("root",profile,group("dialog_container",field,correct));
            check((ProfileAction.confirmation(dialog,ProfileAction.profile(dialog,th),"alice")==correct)==nested.equals("alice"),"target field: "+nested);
        }
        for (String role:new String[]{"dialog_description","dialog_body"}) {
            for (String[] copy:new String[][]{
                {"You are about to unfollow Alice.","You are about to unfollow Bob."},
                {"You can follow this account again at any time.","The account Bob will be unfollowed."},
                {"You are about to unfollow this account.","About to unfollow Alice. Confirm unfollow Bob."},
                {"Unfollow Alice. You can follow this account again at any time.","Unfollow Alice. This removes the connection with Bob."},
            }) {
                for (String message:copy) {
                    Node dialog=group("root",profile,group("dialog_container",text("dialog_title","Unfollow Alice?"),
                        text("dialog_target_username","alice"),group(role,group("wrapper",text("ig_text",message))),correct));
                    check((ProfileAction.confirmation(dialog,ProfileAction.profile(dialog,th),"alice")==correct)==message.equals(copy[0]),message);
                }
            }
        }
        for (String caption:new String[]{"Unfollow Alice?","Do you want to unfollow Alice?","Do not unfollow Alice.",
            "You previously unfollowed Alice.","If you don't want to unfollow Alice, leave.","Unfollow Alice? Do not unfollow Alice."}) {
            for (boolean typed:new boolean[]{false,true}) {
                Node targetField=typed?text("dialog_target_username","alice"):group("");
                Node dialog=group("root",profile,group("dialog_container",text("dialog_title",caption),targetField,correct));
                boolean expected=caption.equals("Unfollow Alice?")||caption.equals("Do you want to unfollow Alice?");
                check((ProfileAction.confirmation(dialog,ProfileAction.profile(dialog,th),"alice")==correct)==expected,caption);
            }
        }
    }

    private static void search(boolean th) {
        Node input=text(th?"BdsSearchBarInput":"action_bar_search_edit_text","alice");
        Node first=th?node("BdsPeopleCell","","",true,text("ig_text","bob")):button("row_search_user_username","bob");
        Node target=th?node("BdsPeopleCell","","",true,text("ig_text","@Alice"),text("ig_text","Display Name")):button("row_search_user_username","@Alice");
        Node area=group("SearchScreen",input,first,target);
        check(ProfileAction.searchInput(area,th)==input,"scoped input");
        check(ProfileAction.searchRow(area,input,"alice",th)==target,"exact result with Bob first");
        check(ProfileAction.searchRow(group("root",group("SearchScreen",input,first),target),input,"alice",th)==null,"no sibling result");
        check(ProfileAction.searchInput(group("root",input,target),th)==null,"no search scope");
        check(ProfileAction.searchRow(group("SearchScreen",input,first,target,text("search_results_query","bob")),input,"alice",th)==null,"old query");
        check(ProfileAction.searchRow(group("SearchScreen",input,target,target),input,"alice",th)==null,"duplicate results");
        check(ProfileAction.searchRow(group("SearchScreen",input,group("recommended_profiles",target)),input,"alice",th)==null,"recommendation result");
    }

    public static void main(String[] args) {
        for (boolean threads:new boolean[]{false,true}) {profile(threads);search(threads);}
        System.out.println("Profile action matcher: both platforms, exact search, stale evidence, and localized or quoted dialog names");
    }
}
