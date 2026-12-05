package local.matrih.plus.test;

import java.util.List;

public final class ScrapeUsersTest {
    private static ScrapeUsers.Node node(String id,String text,ScrapeUsers.Node... children) {
        return field(id,text,"",false,false,children);
    }

    private static ScrapeUsers.Node field(String id,String text,String desc,boolean click,boolean selected,ScrapeUsers.Node... children) {
        return new ScrapeUsers.Node(id,text,desc,click,false,selected,false,List.of(children));
    }

    private static void check(boolean condition,String message) {
        if (!condition) throw new AssertionError(message);
    }

    public static void main(String[] args) {
        var igFollowers=node("recycler_view","",
            node("fixture.ig:id/follow_list_username","@ALICE"),
            node("fixture.ig:id/follow_list_username","alice"),
            node("fixture.ig:id/follow_list_username","bad space"),
            field("fixture.ig:id/follow_list_username","first","second",false,false),
            node("suggested_profiles","",node("fixture.ig:id/follow_list_username","outside")),
            node("fixture.ig:id/follow_list_username","next"));
        var ig=node("root","",node("fixture.ig:id/action_bar_title","target"),
            field("tab_bar_button","Followers","",true,true),igFollowers);
        check(ScrapeUsers.profile(ig,"target",false),"IG target evidence");
        check(!ScrapeUsers.profile(ig,"different",false),"IG wrong target");
        check(ScrapeUsers.sameListOwner(ig,"target",false),"IG owner");
        check(!ScrapeUsers.sameListOwner(ig,"different",false),"IG different owner");
        check(ScrapeUsers.pane(ig,"followers",false)==igFollowers,"IG followers scope");
        check(ScrapeUsers.correctMode(ig,igFollowers,"followers",false),"IG selected Followers");
        check(!ScrapeUsers.correctMode(ig,igFollowers,"following",false),"IG unproved Following");
        check(ScrapeUsers.names(igFollowers,"followers",false).equals(List.of("alice","next")),"IG exact IDs, conflict, recommendation, normalized ordered dedup");

        var igPeople=node("row_search_user_list","",node("fixture.ig:id/row_search_user_username","found"));
        var igSearch=node("root","",node("fixture.ig:id/action_bar_search_edit_text","rain coats"),
            field("search_accounts_tab","Accounts","",true,true),igPeople);
        check(ScrapeUsers.searchValue(igSearch,"rain coats",false),"IG literal query");
        check(!ScrapeUsers.searchValue(igSearch,"rain",false),"IG wrong query");
        check(ScrapeUsers.correctMode(igSearch,igPeople,"keyword",false),"IG committed accounts");
        check(ScrapeUsers.names(igPeople,"keyword",false).equals(List.of("found")),"IG account result");
        var modernAccounts=field("","Accounts","",true,true);
        var modernBar=node("view_switcher_container","",node("search_tab_bar_layout","",
            node("scrollable_tab_layout","",node("","",node("","",modernAccounts)))));
        var modernIg=node("root","",node("action_bar_search_edit_text","rain coats"),
            node("","",modernBar,node("tabbed_pager","",igPeople)));
        check(ScrapeUsers.tab(modernIg,"keyword",false)==modernAccounts,"IG live Accounts tab has an anonymous resource ID in the search bar");
        check(ScrapeUsers.correctMode(modernIg,igPeople,"keyword",false),"IG selected live Accounts tab");
        var modernTop=node("root","",node("action_bar_search_edit_text","rain coats"),
            node("tabbed_pager","",igPeople),node("view_switcher_container","",node("search_tab_bar_layout","",
                node("scrollable_tab_layout","",field("","For you","",true,true),modernAccounts))));
        check(!ScrapeUsers.correctMode(modernTop,igPeople,"keyword",false),"IG opposite live tab blocks reading");
        var unrelatedIg=node("root","",node("other_screen","",modernBar),node("tabbed_pager","",igPeople));
        check(!ScrapeUsers.correctMode(unrelatedIg,igPeople,"keyword",false),"IG requires a tab bar attached to the result pager");
        var conflictingIgTab=field("","Accounts","For you",true,true);
        var conflictingIg=node("root","",node("tabbed_pager","",igPeople),node("view_switcher_container","",
            node("search_tab_bar_layout","",node("scrollable_tab_layout","",conflictingIgTab))));
        check(ScrapeUsers.tab(conflictingIg,"keyword",false)==null&&!ScrapeUsers.correctMode(conflictingIg,igPeople,"keyword",false),
            "IG rejects a tab with opposing visible and accessibility labels");
        var zeroMetric=node("profile_header_followers_stacked_familiar","",node("profile_header_familiar_followers_value","0"));
        var zeroIg=node("user_detail_fragment","",node("action_bar_title","target"),node("profile_header_container","",zeroMetric));
        check(ScrapeUsers.zeroProfileCount(zeroIg,"target","followers",false),"IG proved zero in own count field");
        check(!ScrapeUsers.zeroProfileCount(zeroIg,"different","followers",false),"IG other profile zero unavailable");
        check(!ScrapeUsers.zeroProfileCount(node("root","",zeroIg,node("loading_spinner","")),"target","followers",false),"IG loading cannot prove zero");
        var unrelatedIgZero=node("root","",node("user_detail_fragment","",node("action_bar_title","target")),
            node("recommendations","",node("profile_header_container","",zeroMetric)));
        check(!ScrapeUsers.zeroProfileCount(unrelatedIgZero,"target","followers",false),"IG ignores another region's zero count");
        var deepTitle=node("profile_action_bar","",node("action_bar_title","target"));
        var deepHeader=node("coordinator_root_layout","",node("profile_header_container","",zeroMetric));
        var deepProfile=node("layout_container_main","",node("","",deepTitle,deepHeader));
        check(ScrapeUsers.zeroProfileCount(deepProfile,"target","followers",false),"IG direct profile owns the zero count");
        check(!ScrapeUsers.zeroProfileCount(node("layout_container_main","",node("","",deepTitle),node("","",deepHeader)),
            "target","followers",false),"IG direct profile count belongs to a different panel");
        var zeroTh=node("ProfileScreen","",node("Username","",node("ig_text","target")),
            node("ProfileBioFollowerCount","",node("","",node("ig_text","0 followers"))));
        check(ScrapeUsers.zeroProfileCount(zeroTh,"target","followers",true),"TH merged zero count in live profile");
        check(!ScrapeUsers.zeroProfileCount(zeroTh,"target","following",true),"TH follower count does not prove following");
        var unrelatedThZero=node("root","",node("Username","",node("ig_text","target")),
            node("ProfileScreen","",node("ProfileBioFollowerCount","",node("ig_text","0 followers"))));
        check(!ScrapeUsers.zeroProfileCount(unrelatedThZero,"target","followers",true),"TH requires the profile and count in the same row");
        check(ScrapeUsers.more(field("fixture.ig:id/row_load_more_button","","",true,false)),"IG load-more button");

        var user=node("BdsPeopleCell","",node("ig_text","@FIRST"),node("ig_text","profile_display_name"));
        var thList=node("IgLazyColumn","",user,node("recommendations","",node("BdsPeopleCell","",node("ig_text","stranger"))));
        var thRelation=node("ProfileFollowersSheet","",node("Username","",node("ig_text","target")),
            field("TabHeaderItem","Following","",true,true),thList);
        check(ScrapeUsers.profile(thRelation,"target",true),"TH Username field");
        check(ScrapeUsers.correctMode(thRelation,ScrapeUsers.pane(thRelation,"following",true),"following",true),"TH selected Following");
        check(!ScrapeUsers.sameListOwner(thRelation,"different",true),"TH other owner");
        check(ScrapeUsers.names(thList,"following",true).equals(List.of("first")),"TH first direct ig_text");
        var modernThList=node("IgLazyColumn","",node("FollowingGraphUserCellRow","",user),
            node("BdsPeopleCell","",node("ig_text","outside_graph")));
        var modernTh=node("","",node("navigation_bar_title","",node("ig_text","target")),
            node("","",field("TabHeaderItem","","",true,false,node("","",node("ig_text","Followers"))),
                field("TabHeaderItem","","",false,true,node("","",node("ig_text","Following")))),
            node("IgLazyRow","",modernThList));
        check(ScrapeUsers.sameListOwner(modernTh,modernThList,"target",true),"TH live relationship header belongs to the shown list");
        check(!ScrapeUsers.sameListOwner(modernTh,modernThList,"different",true),"TH live header cannot authorize another owner");
        check(ScrapeUsers.correctMode(modernTh,modernThList,"following",true),"TH live sibling tab scope");
        check(!ScrapeUsers.correctMode(modernTh,modernThList,"followers",true),"TH live selected Following excludes Followers");
        check(ScrapeUsers.names(modernTh,modernThList,"following",true).equals(List.of("first")),"TH only exports rows of the bound graph");
        var conflictingTh=node("","",node("navigation_bar_title","",node("ig_text","target")),
            node("","",field("TabHeaderItem","Followers","Following",false,true),field("TabHeaderItem","Other","",true,false)),
            node("IgLazyRow","",modernThList));
        check(!ScrapeUsers.correctMode(conflictingTh,modernThList,"followers",true)&&
            !ScrapeUsers.correctMode(conflictingTh,modernThList,"following",true),"TH rejects a tab that claims both relationship modes");
        var suggestion=field("TypeaheadKeywordSearchRow","","",true,false,node("ig_text","rain coats"));
        var thTyping=node("SearchScreen","",node("BdsSearchBarInput","rain coats"),suggestion,thList);
        check(ScrapeUsers.keywordRow(thTyping,"rain coats")==suggestion,"TH exact persisted keyword option");
        var properScope=node("SearchScreen","",node("BdsSearchBarInput","rain coats"),node("search_suggestions","",suggestion));
        check(ScrapeUsers.keywordRow(properScope,"rain coats")==suggestion,"TH accepts the own search suggestions");
        var wrongScope=node("root","",node("SearchScreen","",node("BdsSearchBarInput","rain coats")),
            node("recommendations","",suggestion));
        check(ScrapeUsers.keywordRow(wrongScope,"rain coats")==null,"TH ignores suggestion outside current search area");
        var unscoped=node("root","",node("typing_header","",node("BdsSearchBarInput","rain coats")),
            node("other_app_surface","",suggestion));
        check(ScrapeUsers.keywordRow(unscoped,"rain coats")==null,"TH only searches a proved search container");
        var unrelatedChild=node("SearchScreen","",node("BdsSearchBarInput","rain coats"),
            node("other_app_surface","",suggestion));
        check(ScrapeUsers.keywordRow(unrelatedChild,"rain coats")==null,"TH unrelated child is not a suggestions container");
        check(ScrapeUsers.keywordRow(thTyping,"rain")==null,"TH rejects partial query");
        var conflictingSuggestion=field("TypeaheadKeywordSearchRow","other","rain coats",true,false,
            node("ig_text","other"));
        check(!ScrapeUsers.exactKeywordRow(conflictingSuggestion,"rain coats"),
            "accessibility description cannot override a conflicting visible keyword");
        var anonymousLabel=field("TypeaheadKeywordSearchRow","","",true,false,
            node("","other"),node("ig_text","rain coats"));
        check(!ScrapeUsers.exactKeywordRow(anonymousLabel,"rain coats"),
            "a conflicting visible label without a resource ID blocks the suggestion");
        check(!ScrapeUsers.correctMode(thTyping,ScrapeUsers.pane(thTyping,"keyword",true),"keyword",true),"TH excludes typeahead");
        var thResults=node("SearchResultsScreen","",node("BdsSearchBarInput","rain coats"),node("search_people_results","",thList));
        check(ScrapeUsers.searchValue(thResults,"rain coats",true),"TH confirmed query");
        check(!ScrapeUsers.searchValue(node("root","",thResults,node("search_results_query","different")),"rain coats",true),
            "TH explicit query from previous results blocks extraction");
        check(ScrapeUsers.correctMode(thResults,ScrapeUsers.pane(thResults,"keyword",true),"keyword",true),"TH committed results");
        check(ScrapeUsers.names(thList,"keyword",true).equals(List.of("first")),"TH scoped result");
        var scroller=new ScrapeUsers.Node("recycler_view","","",false,false,false,true,List.of());
        check(ScrapeUsers.navigable(node("pane","",scroller,node("recommendations","",scroller)),n->n.scrollable).size()==1,
            "recommendations do not participate in scrolling");
        check(ScrapeUsers.loading(node("relationships_list","",node("BdsSpinner",""))),"loading is not end of a list");
        var wrongMode=node("following_list","",node("fixture.ig:id/follow_list_username","wrong_ig"));
        var wrongIg=node("root","",field("tab_bar_button","Followers","",true,true),wrongMode);
        check(!ScrapeUsers.correctMode(wrongIg,wrongMode,"followers",false),"IG list role beats mismatched tab");
        var unbound=node("ProfileFollowersSheet","",field("TabHeaderItem","Followers","",true,true),thList);
        check(!ScrapeUsers.sameListOwner(unbound,"target",true),"TH owner proof required on all pages");
        var posts=node("SearchResultsScreen","",field("TabHeaderItem","Posts","",true,true),
            node("search_people_results","",thList));
        check(!ScrapeUsers.correctMode(posts,thList,"keyword",true),"TH skips people suggestions inside Posts");
        check(ScrapeUsers.hasSearchResults(posts,true,true),"a cached result exists even when its tab is not selected");
        check(ScrapeUsers.hasSearchResults(node("SearchResultsScreen","",node("BdsSearchBarInput",""),
            node("search_people_results","",node("search_results_query","bob"),node("search_results_loading",""))),true,false),
            "loading prior results remain prior when the editor is already empty");
        check(!ScrapeUsers.hasSearchResults(node("SearchScreen","",node("BdsSearchBarInput",""),
            node("search_suggestions","",thList)),true,false),"initial suggestions do not count as a previous result");
        var explicit=node("BdsPeopleCell","",node("ig_text","Alice"),node("user_name","actual_handle"));
        check(ScrapeUsers.names(explicit,"keyword",true).equals(List.of("actual_handle")),"TH explicit handle beats display name");
        check(ScrapeUsers.empty(node("relationships_list","",node("follow_list_empty",""))),"explicit empty state");
        check(ScrapeUsers.pane(node("root","",igFollowers,node("recycler_view","")),"followers",false)==null,"ambiguous panes rejected");
        System.out.println("Scrape users JVM parsing and scope tests passed");
    }
}
