package local.matrih.plus.test;

import android.app.UiAutomation;
import android.view.accessibility.AccessibilityNodeInfo;
import android.view.accessibility.AccessibilityWindowInfo;
import java.util.ArrayList;
import java.util.List;
import java.util.Set;
import org.json.JSONObject;
import local.matrih.plus.test.SelectedComments.Node;

public final class UnfollowAllTest {
    private static final String PKG = "fixture.app";

    private static void require(boolean condition, String message) {
        if (!condition) throw new AssertionError(message);
    }

    private static Node node(String id, String text, boolean selected, Node... children) {
        return new Node(id,text,"",-1,null,null,null,List.of(children),selected);
    }

    private static FollowingList.Page page(int count, int index, String... names) {
        List<FollowingList.Entry> entries = new ArrayList<>();
        for (String name:names) entries.add(new FollowingList.Entry(name,index<0?-1:index++));
        return new FollowingList.Page(null,null,entries,count,names.length==0);
    }

    private static void coverage() {
        for (int offset:new int[]{-1,0}) {
            FollowingList.Coverage linked=new FollowingList.Coverage();
            require(linked.append(page(3,offset,"zoe","alice"))&&!linked.complete(),"partial");
            require(linked.append(page(3,offset<0?-1:1,"alice","bob"))&&linked.complete(),"full");
            require(linked.names().equals(List.of("zoe","alice","bob")),"list order");
            require(!linked.append(page(2,offset<0?-1:1,"alice"))&&!linked.complete(),"changed total");
        }
        FollowingList.Coverage gap=new FollowingList.Coverage();
        require(gap.append(page(3,0,"a"))&&gap.append(page(3,2,"c"))&&!gap.complete(),"missing index");
        require(!gap.append(page(3,2,"x"))&&!gap.complete(),"different occupant");
        FollowingList.Coverage unrelated=new FollowingList.Coverage();
        require(unrelated.append(page(2,-1,"a"))&&!unrelated.append(page(2,-1,"b")),"unrelated lists");
        FollowingList.Coverage empty=new FollowingList.Coverage();
        require(empty.append(page(0,0))&&empty.complete(),"empty");
        require(!new FollowingList.Coverage().append(new FollowingList.Page(null,null,List.of(),0,false)),"empty without marker");
        require(page(2,0,"alice","bob").sameEntries(page(2,0,"alice","bob")),"unchanged final proof");
        require(!page(2,0,"alice","bob").sameEntries(page(2,0,"alice")),"final proof rejects missing indexed row");
        require(!page(2,0,"alice","bob").sameEntries(page(2,0,"bob","alice")),"final proof rejects rows in changed positions");
        FollowingList.Coverage firstPage=new FollowingList.Coverage();
        firstPage.observeRecommendations(Set.of("suggested"));
        require(!firstPage.append(page(2,-1,"alice","suggested"))&&!firstPage.complete(),"evidence before readiness stays in scope");
        FollowingList.Coverage lastPage=new FollowingList.Coverage();
        require(lastPage.append(page(2,-1,"alice","suggested"))&&lastPage.complete(),"initial proof");
        lastPage.observeRecommendations(Set.of("suggested"));
        require(!lastPage.complete()&&lastPage.names().equals(List.of("alice")),"new exclusion revokes an older proof");
    }

    private static void collectionMetadata() {
        Node alice=new Node("follow_list_row","","",0,null,null,null,
            List.of(node("follow_list_username","alice",false)));
        Node zoe=new Node("follow_list_row","","",1,null,null,null,
            List.of(node("follow_list_username","zoe",false)));
        for (boolean ownCount:new boolean[]{false,true}) {
            Node rows=new Node("recycler_view","","",-1,null,null,null,List.of(alice,zoe),false,"",false,new Object(),ownCount?2:-1);
            Node wrapper=new Node("following_list","","",-1,null,null,null,List.of(rows),false,"",false,new Object(),ownCount?-1:2);
            Node graph=node("FollowListScreen","",false,node("follow_list_owner_username","owner",false),wrapper);
            var parsed=new FollowingList(false,"owner").page(graph,null);
            var coverage=new FollowingList.Coverage();
            require(parsed!=null,"the list is readable");
            coverage.append(parsed);
            require(coverage.complete()==ownCount,"only the rows' own collection can prove their total");
        }
    }

    private static AccessibilityNodeInfo view(boolean threads,String id,String label,AccessibilityNodeInfo... children) {
        AccessibilityNodeInfo node=new AccessibilityNodeInfo(threads?id:PKG+":id/"+id,children);
        node.label=label;
        return node;
    }

    private static AccessibilityNodeInfo root(boolean threads,AccessibilityNodeInfo... children) {
        AccessibilityNodeInfo root=view(threads,"root","",children);
        root.window=new AccessibilityWindowInfo();
        return root;
    }

    private static AccessibilityNodeInfo row(boolean threads,String name) {
        if (threads) return view(true,"FollowingGraphUserCellRow","",
            view(true,"BdsPeopleCell","",view(true,"ig_text",name),view(true,"ig_text","Display name")));
        return view(false,"follow_list_row","",view(false,"follow_list_username",name));
    }

    private static void adapter(boolean threads,String scenario,boolean complete,List<String> expected) throws Exception {
        UiAutomation ui=new UiAutomation();
        AccessibilityNodeInfo profileTab=view(threads,threads?"barcelona_tab_profile":"profile_tab","");
        profileTab.selected=true;
        profileTab.clickable=true;
        AccessibilityNodeInfo bar=view(threads,threads?"tabs_bottom_bar":"tab_bar","",profileTab);
        boolean scrolls=List.of("scroll", "stalled", "wrong-owner-after-scroll", "changed-count").contains(scenario);
        String count=scenario.equals("exact-zero")?"0":scenario.equals("unknown")?"1.2K":
            scenario.equals("partial")||scrolls?"3":"2";
        String name=scenario.equals("wrong-account")?"visitor":"owner";
        AccessibilityNodeInfo open=view(threads,threads?"":"row_profile_header_following_container","Following");
        open.clickable=true;
        AccessibilityNodeInfo exact=view(threads,"profile_header_following_count",count);
        if (threads) ui.root=root(true,bar,view(true,"ProfileScreen","",
            view(true,"Username","",view(true,"ig_text",name)),view(true,"profile_screen_profile_settings",""),
            view(true,"ProfileBioFollowerCount","",open),exact));
        else ui.root=root(false,bar,view(false,"profile_header_edit_profile",""),view(false,"action_bar_title",name),open,exact);

        AccessibilityNodeInfo followers=view(threads,threads?"TabHeaderItem":"tab_followers","Followers");
        AccessibilityNodeInfo following=view(threads,threads?"TabHeaderItem":"tab_following",count+" Following");
        if (scenario.equals("wrong-tab-caption")) following.description="Posts";
        following.selected=!threads;
        followers.selected=threads||scenario.equals("both-selected");
        following.clickable=true;
        AccessibilityNodeInfo list;
        if (scenario.equals("exact-zero")) {
            list=view(threads,"following_list","",view(threads,"follow_list_empty","No results"));
        } else if (scenario.equals("partial")) {
            list=view(threads,"following_list","",row(threads,"zoe"));
        } else {
            list=view(threads,"following_list","",row(threads,"zoe"),row(threads,"alice"),
                view(threads,"recommendations","",row(threads,"foreign")));
        }
        if (scenario.equals("wrong-pane")) list.id=threads?"followers_list":PKG+":id/followers_list";
        if (scenario.equals("nested-followers")) list.children=new AccessibilityNodeInfo[]{row(threads,"zoe"),
            view(threads,"followers_list","",row(threads,"foreign"))};
        if (scenario.equals("nested-recycler")) list.children=new AccessibilityNodeInfo[]{view(threads,"recycler_view","",
            row(threads,"zoe"),row(threads,"alice"))};
        if (scenario.equals("parallel-recyclers")) list.children=new AccessibilityNodeInfo[]{view(threads,"recycler_view","",
            row(threads,"zoe")),view(threads,"recycler_view","",row(threads,"alice"))};
        if (scenario.equals("row-outside-recycler")) list.children=new AccessibilityNodeInfo[]{view(threads,"recycler_view","",
            row(threads,"zoe")),row(threads,"alice")};
        if (scenario.equals("conflicting-row-owner")) list.children[1].description="@foreign";
        if (scenario.equals("suggestion-section")) list.children=new AccessibilityNodeInfo[]{row(threads,"zoe"),
            view(threads,"section_header","Suggested accounts"),row(threads,"foreign")};
        if (scenario.equals("nested-suggestion-section")) list.children=new AccessibilityNodeInfo[]{row(threads,"zoe"),
            view(threads,"","",view(threads,"section_header","Рекомендуемые аккаунты"),row(threads,"foreign"))};
        if (scenario.equals("suggestion-after-wrapper")) list.children=new AccessibilityNodeInfo[]{row(threads,"zoe"),
            view(threads,"heading_layout","",view(threads,"section_header","Suggested accounts")),row(threads,"foreign")};
        if (scenario.equals("suggestion-with-icon")) list.children=new AccessibilityNodeInfo[]{row(threads,"zoe"),
            view(threads,"heading_layout","Suggested accounts",view(threads,"icon","")),row(threads,"foreign")};
        if (scenario.equals("two-suggestion-labels")) {
            AccessibilityNodeInfo label=view(threads,"","Рекомендации");
            label.description="Рекомендации";
            list.children=new AccessibilityNodeInfo[]{row(threads,"zoe"),label,row(threads,"foreign")};
        }
        if (scenario.equals("suggestions-stop-scroll")) {
            list.children=new AccessibilityNodeInfo[]{row(threads,"zoe"),view(threads,"section_header","Suggested accounts")};
            list.scroll=true;
            list.onAction=action->{throw new AssertionError("Scrolled into the recommendations");};
        }
        if (scenario.startsWith("recommendation-group-")) {
            AccessibilityNodeInfo candidate=row(threads,"@suggested");
            if (scenario.endsWith("conflict")) candidate.children=new AccessibilityNodeInfo[]{candidate.children[0],
                view(threads,"follow_list_username","@different")};
            if (scenario.endsWith("foreign")) candidate=view(threads,"SearchScreen","",candidate);
            list.children=new AccessibilityNodeInfo[]{row(threads,"zoe"),
                view(threads,"heading_layout","Suggested accounts",view(threads,"recycler_view","",candidate)),
                row(threads,scenario.endsWith("valid")?"alice":"foreign")};
        }
        if (scenario.equals("suggestions-after-full-list")) list.children=new AccessibilityNodeInfo[]{row(threads,"zoe"),
            row(threads,"alice"),view(threads,"section_header","Suggested accounts"),row(threads,"foreign")};
        if (scenario.equals("unknown-container")) list.children=new AccessibilityNodeInfo[]{row(threads,"zoe"),
            view(threads,"opaque_panel","",row(threads,"foreign"))};
        if (scenario.equals("contradicting-status")) {
            AccessibilityNodeInfo peer=row(threads,"alice");
            peer.children=new AccessibilityNodeInfo[]{peer.children[0],view(threads,"follow_list_button","Requested")};
            list.children=new AccessibilityNodeInfo[]{row(threads,"zoe"),peer};
        }
        if (scenario.equals("loading")) {
            list=view(threads,"following_list","",row(threads,"zoe"),row(threads,"alice"),
                view(threads,"loading_spinner",""));
        }
        String graphOwner=scenario.equals("wrong-graph")?"another":scenario.equals("no-graph-owner")?"":"owner";
        List<AccessibilityNodeInfo> children=new ArrayList<>(List.of(followers,following,list));
        if (scenario.equals("followers-title")) {
            children=new ArrayList<>(List.of(list));
            children.add(view(threads,"action_bar_title","Followers"));
        }
        if (scenario.equals("nested-tab")) {
            AccessibilityNodeInfo nested=view(threads,"tab_followers","Followers");
            nested.selected=true;
            following.children=new AccessibilityNodeInfo[]{nested};
        }
        AccessibilityNodeInfo graphName=view(threads,"follow_list_owner_username",graphOwner);
        if (!graphOwner.isEmpty()) children.add(0,graphName);
        AccessibilityNodeInfo sheet=view(threads,threads?"ProfileFollowersSheet":"FollowListScreen","",
            children.toArray(AccessibilityNodeInfo[]::new));
        AccessibilityNodeInfo graph=scenario.equals("contradicting-owner")?
            root(threads,view(threads,"profile_header_username","foreign"),sheet):root(threads,sheet);
        int[] taps={0,0};
        open.onAction=ignored->{taps[0]++;ui.root=graph;return true;};
        int[] swipes={0};
        if (scrolls) {
            AccessibilityNodeInfo collection=list;
            collection.scroll=true;
            collection.onAction=action->{
                require(action==AccessibilityNodeInfo.ACTION_SCROLL_FORWARD,"unexpected mutation");
                swipes[0]++;
                if (scenario.equals("stalled")) return true;
                if (scenario.equals("wrong-owner-after-scroll")) graphName.label="other";
                if (scenario.equals("changed-count")) following.label="2 Following";
                collection.children=new AccessibilityNodeInfo[]{row(threads,"alice"),row(threads,"bob")};
                return true;
            };
        }
        following.onAction=ignored->{
            taps[1]++;
            following.selected=true;
            if (!scenario.equals("both-selected")) followers.selected=false;
            return true;
        };
        JSONObject request=new JSONObject().put("platform",threads?"threads":"instagram").put("package",PKG)
            .put("username","owner").put("android_user",10).put("method","profile");
        List<String> names=new ArrayList<>();
        JSONObject result=UnfollowAllPhone.run(ui,request,event->{
            String eventName=event.getString("event");
            if (eventName.equals("unfollow_all_names")) {
                org.json.JSONArray chunk=event.getJSONArray("names");
                for (int at=0;at<chunk.length();at++) names.add(chunk.getString(at));
            } else require(eventName.equals("unfollow_all_continue"),"Unexpected event "+eventName);
            return "ok";
        });
        require(complete==result.getBoolean("complete")&&names.equals(expected),
            (threads?"threads ":"instagram ")+scenario+" -> "+result+" "+names);
        if (scenario.equals("wrong-account")||scenario.equals("unknown")) require(taps[0]==0,"unsafe profile button");
        if (complete) require(taps[0]==1&&taps[1]==(threads?1:0),"normal navigation");
        if (scrolls) require(swipes[0]==(scenario.equals("stalled")?2:1),"incorrect scroll count: "+scenario);
    }

    public static void main(String[] args) throws Exception {
        for (String good : List.of("0","1,234 Following","Following 1 234","1.234","4 567"))
            require(FollowingList.exactCount(good)!=null,"valid "+good);
        for (String bad : List.of("1,2","1.2K","-1","1,000.000","2147483648","Followers 10"))
            require(FollowingList.exactCount(bad)==null,"invalid "+bad);
        coverage();
        collectionMetadata();
        for (boolean threads : new boolean[]{false,true}) {
            adapter(threads,"complete",true,List.of("zoe","alice"));
            adapter(threads,"nested-recycler",true,List.of("zoe","alice"));
            adapter(threads,"suggestions-after-full-list",true,List.of("zoe","alice"));
            adapter(threads,"recommendation-group-valid",true,List.of("zoe","alice"));
            adapter(threads,"exact-zero",true,List.of());
            adapter(threads,"partial",false,List.of("zoe"));
            adapter(threads,"scroll",true,List.of("zoe","alice","bob"));
            for (String bad : List.of("stalled","wrong-owner-after-scroll","changed-count"))
                adapter(threads,bad,false,List.of("zoe","alice"));
            for (String bad : List.of("suggestion-section","nested-suggestion-section","suggestion-after-wrapper",
                "suggestion-with-icon","two-suggestion-labels","suggestions-stop-scroll"))
                adapter(threads,bad,false,List.of("zoe"));
            for (String bad : List.of("recommendation-group-conflict","recommendation-group-foreign"))
                adapter(threads,bad,false,List.of("zoe"));
            for (String bad : List.of("wrong-account","wrong-graph","no-graph-owner","unknown","loading","wrong-pane",
                "wrong-tab-caption","nested-followers","unknown-container","contradicting-status","contradicting-owner",
                "parallel-recyclers","row-outside-recycler","conflicting-row-owner","followers-title","nested-tab"))
                adapter(threads,bad,false,List.of());
            if (!threads) adapter(false,"both-selected",false,List.of());
        }
        System.out.println("UnfollowAllTest 69 Android-adapter cases and coverage");
    }
}
