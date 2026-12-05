package local.matrih.plus.test;

import java.util.Arrays;
import java.util.Collections;
import java.util.HashSet;
import java.util.Set;

final class AccountMatchTest {
    private static AccountMatch.Node node(String id, String text, String description, boolean clickable,
                                         int row, int total, AccountMatch.Node... children) {
        return new AccountMatch.Node(id,text,description,clickable,false,row,total,Arrays.asList(children));
    }
    private static AccountMatch.Node plain(String id, AccountMatch.Node... children) {
        return node(id,"","",false,-1,-1,children);
    }
    private static AccountMatch.Node text(String id, String text) {
        return node(id,text,"",false,-1,-1);
    }
    private static AccountMatch.Node ig(String label, int row) {
        return node("","",label,true,row,-1);
    }
    private static void check(boolean result, String detail) {
        if (!result) throw new AssertionError(detail);
    }

    private static AccountMatch.Node control(String label) {
        return node("","",label,true,-1,-1,text("",label));
    }

    private static AccountMatch.Node metaList(String pkg, AccountMatch.Node own, String add, String otherPlatform) {
        return plain(pkg+":id/recycler_view_container_id",plain("",
            plain("",plain("",own)),plain("",plain("",control(add))),
            plain("",text("","Other profile")),plain("",plain("",control("alice, "+otherPlatform+" account"))),
            plain("",plain("",control("Go to Meta Account settings"))),
            plain("",plain("",node("","","Meta logo",false,-1,-1)))));
    }

    private static void checkMetaPicker(String pkg, boolean threads) {
        String add=threads ? "Add Threads profile" : "Add Instagram";
        String oppositeAdd=threads ? "Add Instagram" : "Add Threads profile";
        String opposite=threads ? "INSTAGRAM" : "THREADS";
        AccountMatch.Node close=ig("Dismiss",-1);
        AccountMatch.Node own=control("alice");
        AccountMatch.Node list=metaList(pkg,own,add,opposite);
        AccountMatch.Node panel=plain("",close,plain("",plain("",list)));
        check("alice".equals(AccountMatch.metaPickerHandle(panel,pkg,threads,"alice")),"Meta chooser reads only its own platform section");
        check(AccountMatch.scope(panel,pkg,threads,true)==null,"legacy selector does not acquire the new chooser for account-changing actions");
        check(AccountMatch.metaPickerHandle(panel,pkg,threads,"")==null,"Meta chooser requires the profile observed before the hold");
        check(AccountMatch.metaPickerHandle(panel,pkg,threads,"bob")==null,"Meta chooser rejects different observed owner");
        check(AccountMatch.metaPickerHandle(panel,"other.pkg",threads,"alice")==null,"Meta chooser binds full resource package");
        check(AccountMatch.metaPickerHandle(plain("",plain("",close),list),pkg,threads,"alice")==null,
            "Meta chooser rejects Dismiss in another panel");
        AccountMatch.Node wrong=metaList(pkg,own,oppositeAdd,opposite);
        check(AccountMatch.metaPickerHandle(plain("",close,wrong),pkg,threads,"alice")==null,"Meta chooser requires its platform marker");
        AccountMatch.Node conflict=node("","","alice",true,-1,-1,text("","bob"));
        check(AccountMatch.metaPickerHandle(plain("",close,metaList(pkg,conflict,add,opposite)),pkg,threads,"alice")==null,
            "Meta row's label and description must agree");
        check(AccountMatch.metaPickerHandle(plain("",close,metaList(pkg,control("alice, "+opposite+" account"),add,opposite)),
            pkg,threads,"alice")==null,"explicit foreign platform stays excluded even before Add");
        check(AccountMatch.metaPickerHandle(plain("",close,metaList(pkg,plain("suggested_profiles",own),add,opposite)),
            pkg,threads,"alice")==null,"Meta chooser cannot read nested recommendations");
    }

    public static void main(String[] args) {
        String pkg="com.fixture.instagram";
        checkMetaPicker(pkg,false);
        checkMetaPicker("com.fixture.threads",true);
        String id=pkg+":id/recycler_view_container_id";
        AccountMatch.Node collection=node(id,"","",false,-1,2,
            ig("Alice, Instagram",0),ig("faceBook.collective, Instagram",1));
        Set<String> known=new HashSet<>(Arrays.asList("alice","facebook.collective"));
        check(AccountMatch.scope(plain("root",collection),"other.pkg",false)==null,"wrong package");
        AccountMatch.Node menu=node("", "","Dismiss",true,-1,-1);
        AccountMatch.Node igSheet=plain("account_switcher_bottom_sheet",menu,collection);
        check(AccountMatch.scope(plain("root",igSheet),pkg,false)==igSheet,"account selector scope");
        AccountMatch.Node suggestion=node(id,"","",false,-1,1,ig("Bob, Suggested for you",0));
        check(AccountMatch.scope(plain("root",suggestion),pkg,false)==null,"regular recycler is not a selector");
        check(AccountMatch.handles(suggestion,false).isEmpty(),"arbitrary comma metadata is not an Instagram handle");
        check(AccountMatch.handles(collection,false).equals(known),"valid handles and Facebook substring in first segment");
        check(AccountMatch.complete(collection,false,known),"two distinct declared rows cover entire collection");
        AccountMatch.Node partial=node(id,"","",false,-1,3,
            ig("Alice, Instagram",0),ig("name, FACEBOOK",1),ig("NameOnly",2));
        check(AccountMatch.handles(partial,false).equals(Collections.singleton("alice")),"Facebook and untyped display name ignored");
        check(!AccountMatch.complete(partial,false,Collections.singleton("alice")),"partial or non-account rows cannot prove absence");
        check(!AccountMatch.complete(collection,false,Collections.singleton("alice")),"recheck compares observed set");
        check(AccountMatch.handle(" @Thirty.Cases_  ").equals("thirty.cases_"),"normalization");
        check(AccountMatch.handle("123456789012345678901234567890").length()==30,"30 bytes");
        check(AccountMatch.handle("1234567890123456789012345678901").isEmpty(),"31 bytes");

        AccountMatch.Node row=plain("profile_cell",text("ig_text","Username"),text("ig_text","Different"));
        AccountMatch.Node tooMany=plain("profile_cell",text("ig_text","unproven"),text("ig_text","display"),text("ig_text","extra"));
        AccountMatch.Node close=node("","","Закрыть панель",true,-1,-1);
        AccountMatch.Node sheet=plain("switch_accounts_sheet",close,row,tooMany);
        check(AccountMatch.scope(plain("root",row),pkg,true)==null,"ordinary two ig_text on feed ignored");
        check(AccountMatch.scope(plain("root",plain("feed_post_header",row),sheet),pkg,true)==sheet,"scope is the sheet");
        check(AccountMatch.handles(sheet,true).equals(Collections.singleton("username")),"first direct text only");
        AccountMatch.Node invalid=plain("switch_accounts_sheet",close,plain("profile_cell",
            node("ig_text","conflicting","other",false,-1,-1),text("ig_text","not_a_fallback")));
        check(AccountMatch.handles(invalid,true).isEmpty(),"conflicting text and description");
        AccountMatch.Node exactRow=node("profile_cell","","",false,0,-1,
            text("ig_text","alice"),text("ig_text","Alice"));
        AccountMatch.Node profiles=node("list","","",false,-1,1,exactRow);
        AccountMatch.Node completeSheet=plain("switch_accounts_sheet",close,profiles);
        Set<String> alice=Collections.singleton("alice");
        check(AccountMatch.complete(completeSheet,true,alice),"complete collection covers the whole sheet");
        AccountMatch.Node twoGroups=plain("switch_accounts_sheet",close,profiles,plain("other_profiles",plain("loading")));
        check(!AccountMatch.complete(twoGroups,true,alice),"loaded favorites are not full profiles list");
        AccountMatch.Node meta=node("","Go to Accounts Center","",true,-1,-1);
        check(AccountMatch.scope(plain("SettingsScreen",meta,collection),pkg,false)==null,"Accounts Center link is not a selector");
        check(AccountMatch.scope(plain("SettingsScreen",menu,meta,collection),pkg,false,true)==null,"navigating cannot turn Settings into a selector");
        AccountMatch.Node authenticIg=node("account_switcher_username","alice","bob, Instagram",true,0,-1);
        check(AccountMatch.instagramHandle(authenticIg).isEmpty(),"conflicting username sources");
        AccountMatch.Node incompleteProfileList=node("list","","",false,-1,1,exactRow,text("unknown_action","View more profiles"));
        check(!AccountMatch.complete(plain("switch_accounts_sheet",close,incompleteProfileList),true,alice),"unclassified action within collection blocks completeness");
        AccountMatch.Node extraModal=node("recycler_view","View more profiles","",true,-1,-1);
        AccountMatch.Node misleadingList=node("list","","",false,-1,1,exactRow,extraModal);
        check(!AccountMatch.complete(plain("switch_accounts_sheet",close,misleadingList),true,alice),"a clickable wrapper is a control");
        AccountMatch.Node add=node("add_profile_button","","Add profile",true,-1,-1,text("ig_text","Add"),text("ig_text","Profile"));
        AccountMatch.Node withAdd=plain("switch_accounts_sheet",close,profiles,add);
        check(AccountMatch.handles(withAdd,true).equals(alice),"two labels on Add profile are not a username");
        check(AccountMatch.complete(withAdd,true,alice),"known Add control does not hide accounts");
        AccountMatch.Node unreadPane=new AccountMatch.Node("recycler_view","","",false,true,-1,-1,Collections.emptyList());
        check(!AccountMatch.complete(plain("switch_accounts_sheet",close,profiles,unreadPane),true,alice),"extra uninspected scroll area blocks completeness");
        AccountMatch.Node compound=node("footer","","Add profile",true,-1,-1,text("ig_text","Add profile"),
            node("additional_accounts","Other profiles","",true,-1,-1));
        AccountMatch.Node continued=node("list","","",false,-1,1,exactRow,compound);
        check(!AccountMatch.complete(plain("switch_accounts_sheet",close,continued),true,alice),"known parent control does not cover a second action");
        check(AccountMatch.handles(plain("switch_accounts_sheet",close,continued),true).equals(alice),"compound footer does not create a profile");
        AccountMatch.Node scrollProfiles=new AccountMatch.Node("list","","",false,true,-1,1,Collections.singletonList(exactRow));
        check(AccountMatch.complete(plain("switch_accounts_sheet",close,scrollProfiles),true,alice),"only the covered collection may scroll");
        AccountMatch.Node scrollAdd=new AccountMatch.Node("add_profile_button","","Add profile",true,true,-1,-1,add.children);
        check(!AccountMatch.complete(plain("switch_accounts_sheet",close,scrollProfiles,scrollAdd),true,alice),"extra scrolling control blocks completeness");
        AccountMatch.Node scrollRow=new AccountMatch.Node("profile_cell","","",true,true,0,-1,exactRow.children);
        AccountMatch.Node scrollNested=new AccountMatch.Node("list","","",false,true,-1,1,Collections.singletonList(scrollRow));
        check(!AccountMatch.complete(plain("switch_accounts_sheet",close,scrollNested),true,alice),"a covered row is not a second collection");
        System.out.println("Account match: legacy and shared chooser controls passed");
    }
}
