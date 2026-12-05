package local.matrih.plus.test;

import java.util.ArrayList;
import java.util.LinkedHashSet;
import java.util.List;
import java.util.Locale;
import java.util.Set;
import java.util.function.Predicate;

final class ScrapeUsers {
    static final class Node {
        final String id, text, description;
        final boolean clickable, editable, selected, scrollable, button;
        final List<Node> children;

        Node(String id, String text, String description, boolean clickable, boolean editable,
             boolean selected, boolean scrollable, List<Node> children) {
            this(id,text,description,clickable,editable,selected,scrollable,false,children);
        }

        Node(String id, String text, String description, boolean clickable, boolean editable,
             boolean selected, boolean scrollable, boolean button, List<Node> children) {
            this.id=id;
            this.text=text;
            this.description=description;
            this.clickable=clickable;
            this.editable=editable;
            this.selected=selected;
            this.scrollable=scrollable;
            this.button=button;
            this.children=children;
        }

        boolean is(String... names) {
            for (String name:names) if (id.equals(name)||id.endsWith(":id/"+name)) return true;
            return false;
        }
    }

    static List<Node> find(Node root, Predicate<Node> test) {
        List<Node> nodes=new ArrayList<>();
        find(root,test,nodes);
        return nodes;
    }

    private static void find(Node root,Predicate<Node> test,List<Node> nodes) {
        if (root==null) return;
        if (test.test(root)) nodes.add(root);
        for (Node child:root.children) find(child,test,nodes);
    }

    static Node unique(Node root, Predicate<Node> test) {
        List<Node> candidates=find(root,test);
        return candidates.size()==1?candidates.get(0):null;
    }

    private static Node uniqueNavigable(Node root, Predicate<Node> test) {
        List<Node> candidates=navigable(root,test);
        return candidates.size()==1?candidates.get(0):null;
    }

    static String handle(String raw) {
        String value=raw.replaceAll("^[\\p{Z}\\s\\x85]+|[\\p{Z}\\s\\x85]+$","")
            .replaceFirst("^@","");
        return value.matches("[A-Za-z0-9_.]{1,30}")?value.toLowerCase(Locale.ROOT):"";
    }

    private static String handleField(Node field) {
        String text=handle(field.text);
        String desc=handle(field.description);
        if (!field.text.trim().isEmpty() && !field.description.trim().isEmpty() && !text.equals(desc)) return "";
        return !text.isEmpty()?text:desc;
    }

    static boolean loading(Node root) {
        return !find(root,n->n.is("progress_bar","loading_spinner","list_progress_bar","search_loading",
            "loading_row","BdsSpinner","search_results_loading")).isEmpty();
    }

    private static final String[][] LABELS={
        {"followers","Followers","Подписчики","Підписники","Pengikut","粉丝","追蹤者"},
        {"following","Following","Подписки","Підписки","Mengikuti","关注","追蹤中"},
        {"keyword","Accounts","Пользователи","Аккаунты","Облікові записи","Akun","帐户","账户","Profiles","Профили","People","Люди"},
        {"posts","Posts","Публикации","Посты","Публікації","Postingan","帖子","貼文"},
        {"top","Top","For you","Для вас","Лучшие","Популярное","Найкращі","热门","熱門"},
        {"tags","Tags","Теги","Метки","標籤","标签"},
    };

    static boolean label(Node node,String mode) {
        return hasLabel(node.text,mode)||hasLabel(node.description,mode);
    }

    private static boolean exactLabel(Node node,String mode) {
        return label(node,mode)&&(node.text.trim().isEmpty()||hasLabel(node.text,mode))&&
            (node.description.trim().isEmpty()||hasLabel(node.description,mode));
    }

    private static boolean hasLabel(String raw,String mode) {
        String value=raw.trim().replaceFirst("^[0-9,. ]+","");
        for (String[] set:LABELS) {
            if (!set[0].equals(mode)) continue;
            for (int i=1;i<set.length;i++) {
                if (value.equalsIgnoreCase(set[i])) return true;
            }
        }
        return false;
    }

    static Node tab(Node root,String mode,boolean threads) {
        return tab(root,pane(root,mode,threads),mode,threads);
    }

    static Node tab(Node root,Node pane,String mode,boolean threads) {
        List<Node> tabs=tabs(root,pane,mode,threads);
        return tabs.size()==1 ? tabs.get(0) : null;
    }

    static List<Node> tabs(Node root,Node pane,String mode,boolean threads) {
        if (threads && (mode.equals("followers")||mode.equals("following"))) {
            Node relation=modernThreadsList(root,pane);
            if (relation!=null) return find(relationTabs(relation),n->n.is("TabHeaderItem")&&tabLabel(n,mode));
        }
        if (!threads && mode.matches("keyword|posts|top|tags")) {
            if (hasModernInstagramSearch(root)) {
                return navigable(instagramSearchTabs(root,pane),n->n.id.isEmpty()&&n.clickable&&n.children.isEmpty()&&exactLabel(n,mode));
            }
        }
        return evidence(root,pane,n->
            (threads?n.is("TabHeaderItem","search_accounts_tab","search_profiles_tab"):
                n.is("user_list_tab_"+mode,"follow_list_tab_"+mode,"search_accounts_tab","search_tab_account",
                    "tab_"+mode,"tab_bar_button","tab_layout_item","TabHeaderItem")) &&
            (n.is("user_list_tab_"+mode,"follow_list_tab_"+mode,"tab_"+mode) ||
                mode.equals("keyword")&&n.is("search_accounts_tab","search_tab_account","search_profiles_tab") ||
                tabLabel(n,mode)));
    }

    static boolean profile(Node root, String owner,boolean threads) {
        List<Node> fields=navigable(root,n->threads?
            n.is("Username","profile_screen_username","profile_header_username","profile_username","ProfileScreenUsername"):
            n.is("action_bar_title","profile_header_username","profile_username"));
        if (fields.isEmpty()) return false;
        boolean observed=false;
        for (Node field:fields) {
            Node inner=field.is("Username")?unique(field,n->n.is("ig_text")):null;
            Node value=inner==null?field:inner;
            String identity=handleField(value);
            if (identity.isEmpty()) {
                if (!handle(value.text).isEmpty()||!handle(value.description).isEmpty()) return false;
                continue;
            }
            if (!identity.equals(owner)) return false;
            observed=true;
        }
        return observed;
    }

    static boolean zeroProfileCount(Node root,String owner,String mode,boolean threads) {
        if ((!mode.equals("followers")&&!mode.equals("following")) || loading(root)) return false;
        if (threads) {
            if (!mode.equals("followers")) return false;
            Node screen=uniqueNavigable(root,n->n.is("ProfileScreen"));
            Node row=uniqueNavigable(screen,n->n.children.stream().filter(c->c.is("Username")).count()==1&&
                n.children.stream().filter(c->c.is("ProfileBioFollowerCount")).count()==1);
            if (row==null||!profile(row,owner,true)) return false;
            Node count=row.children.stream().filter(n->n.is("ProfileBioFollowerCount")).findFirst().orElse(null);
            Node number=uniqueNavigable(count,n->n.is("ig_text"));
            if (number==null) return false;
            boolean text=zeroFollowersLabel(number.text), description=zeroFollowersLabel(number.description);
            return (text||description)&&(text||number.text.trim().isEmpty())&&
                (description||number.description.trim().isEmpty());
        }
        Node profile=uniqueNavigable(root,n->n.is("user_detail_fragment"));
        Node header;
        if (profile!=null) {
            if (!profile(profile,owner,false)) return false;
            header=uniqueNavigable(profile,n->n.is("profile_header_container"));
        } else {
            Node content=uniqueNavigable(root,n->n.is("layout_container_main"));
            Node panel=uniqueNavigable(content,n->n.id.isEmpty()&&
                n.children.stream().filter(c->c.is("profile_action_bar")).count()==1&&
                n.children.stream().filter(c->c.is("coordinator_root_layout")).count()==1);
            if (panel==null||!content.children.contains(panel)||!profile(panel,owner,false)) return false;
            Node title=panel.children.stream().filter(n->n.is("profile_action_bar")).findFirst().orElse(null);
            Node body=panel.children.stream().filter(n->n.is("coordinator_root_layout")).findFirst().orElse(null);
            if (!profile(title,owner,false)) return false;
            header=uniqueNavigable(body,n->n.is("profile_header_container"));
        }
        Node count=uniqueNavigable(header,n->n.is("row_profile_header_"+mode+"_container","profile_header_"+mode+"_stacked_familiar"));
        Node number=uniqueNavigable(count,n->n.is("profile_header_familiar_"+mode+"_value"));
        return number!=null && (number.text.trim().equals("0")||number.description.trim().equals("0")) &&
            (number.text.trim().isEmpty()||number.text.trim().equals("0")) &&
            (number.description.trim().isEmpty()||number.description.trim().equals("0"));
    }

    private static boolean zeroFollowersLabel(String value) {
        return value.trim().matches("0\\s+\\D+")&&hasLabel(value,"followers");
    }

    static boolean sameListOwner(Node root,String expected,boolean threads) {
        return sameListOwner(root,pane(root,"followers",threads),expected,threads);
    }

    static boolean sameListOwner(Node root,Node pane,String expected,boolean threads) {
        boolean observed=false;
        Node relation=threads?modernThreadsList(root,pane):null;
        if (relation!=null) {
            Node title=relation.children.stream().filter(n->n.is("navigation_bar_title")).findFirst().orElse(null);
            Node field=unique(title,n->n.is("ig_text"));
            if (field==null || !expected.equals(handleField(field))) return false;
            observed=true;
        }
        List<Node> fields=evidence(area(root,pane,false),pane,
            n->n.is("follow_list_owner_username","relationship_list_owner","profile_screen_username","Username") ||
                (!threads&&n.is("action_bar_title")));
        for (Node field:fields) {
            Node inner=field.is("Username")?unique(field,n->n.is("ig_text")):null;
            if (field.is("action_bar_title") && (label(field,"followers")||label(field,"following"))) continue;
            Node value=inner==null?field:inner;
            for (String raw:new String[]{value.text,value.description}) {
                String identity=handle(raw);
                if (!identity.isEmpty()) {
                    if (!identity.equals(expected)) return false;
                    observed=true;
                }
            }
        }
        return observed;
    }

    static boolean hasSearchResults(Node root,boolean threads,boolean hasPriorQuery) {
        return hasResultQuery(root) || !names(root,"keyword",threads).isEmpty() ||
            !navigable(root,n->n.is("search_results_loading")).isEmpty() ||
            hasPriorQuery&&!navigable(root,n->n.is("SearchResultsScreen","search_results_container",
                "search_results_list","search_people_results","search_accounts_results","row_search_user_list")).isEmpty();
    }

    static boolean hasResultQuery(Node root) {
        return !navigable(root,n->isResultQuery(n)&&(!n.text.isEmpty()||!n.description.isEmpty())).isEmpty();
    }

    private static boolean isResultQuery(Node node) {
        return node.is("search_results_query","account_results_query");
    }

    private static Node queryInput(Node root,boolean threads) {
        List<Node> inputs=navigable(root,n->threads?n.is("BdsSearchBarInput","search_query"):
            n.is("action_bar_search_edit_text","search_bar_real","search_query","search_edit_text"));
        return inputs.size()==1?inputs.get(0):null;
    }

    static boolean searchInputValue(Node root,String query,boolean threads) {
        Node input=queryInput(root,threads);
        return input!=null&&(query.equals(input.text)||(input.text.isEmpty()&&query.equals(input.description)));
    }

    static boolean searchValue(Node root,String query,boolean threads) {
        return searchInputValue(root,query,threads)&&resultQuery(root,pane(root,"keyword",threads),query,false);
    }

    static boolean resultQuery(Node root,Node pane,String query,boolean required) {
        for (Node marker:evidence(root,pane,ScrapeUsers::isResultQuery)) {
            if (!marker.text.isEmpty()&&!query.equals(marker.text) ||
                !marker.description.isEmpty()&&!query.equals(marker.description)) return false;
        }
        if (!required) return true;
        return evidence(area(root,pane,true),pane,ScrapeUsers::isResultQuery).stream().anyMatch(
            marker->query.equals(marker.text)||query.equals(marker.description));
    }

    static Node keywordRow(Node root,String query) {
        Node input=queryInput(root,true);
        if (input==null) return null;
        Node scope=area(root,input,true);
        if (!searchArea(scope)) return null;
        List<Node> matches=new ArrayList<>();
        suggestions(scope,query,matches);
        return matches.size()==1?matches.get(0):null;
    }

    private static void suggestions(Node node,String query,List<Node> matches) {
        if (extraneous(node)&&!node.is("search_suggestions")) return;
        if (node.is("TypeaheadKeywordSearchRow")) {
            if (exactKeywordRow(node,query)) matches.add(node);
            return;
        }
        for (Node child:node.children) {
            if (child.id.isEmpty()||searchArea(child)||child.is("TypeaheadKeywordSearchRow","search_suggestions",
                "TypeaheadResults","typeahead_results","typeahead_list","search_results_list","IgLazyColumn",
                "recycler_view","android:id/content")) suggestions(child,query,matches);
        }
    }

    static boolean exactKeywordRow(Node row,String query) {
        if (row==null||!row.clickable||!row.is("TypeaheadKeywordSearchRow")||
            !find(row,n->n!=row&&n.is("TypeaheadKeywordSearchRow")).isEmpty()) return false;
        List<Node> fields=new ArrayList<>();
        fields.add(row);
        for (Node child:row.children) ownSuggestionText(child,fields);
        boolean observed=false;
        for (Node field:fields) {
            for (String value:new String[]{field.text,field.description}) {
                if (value.isEmpty()) continue;
                if (!query.equals(value)) return false;
                observed=true;
            }
        }
        return observed;
    }

    private static void ownSuggestionText(Node node,List<Node> fields) {
        if (extraneous(node)||node.is("TypeaheadKeywordSearchRow")) return;
        if (!node.text.isEmpty()||!node.description.isEmpty()) fields.add(node);
        for (Node child:node.children) ownSuggestionText(child,fields);
    }

    private static boolean isPane(Node node,String mode,boolean threads) {
        if (mode.equals("keyword")) {
            return threads?node.is("SearchResultsScreen","search_results_list","search_people_results","search_accounts_results","IgLazyColumn"):
                node.is("search_results_list","search_results_container","row_search_user_list","recycler_view","android:id/list","list");
        }
        return threads?node.is("ProfileFollowersSheet","FollowListScreen","profile_followers_list","profile_following_list",
            "profile_follows_list","followers_list","following_list","IgLazyColumn","relationships_list","user_list"):
            node.is("followers_list","following_list","follow_list","follow_list_recycler","unified_follow_list",
                "recycler_view","list","android:id/list");
    }

    private static boolean extraneous(Node node) {
        return node.is("suggested_users","suggested_profiles","recommended_users","recommendations",
            "suggestion_list","suggested_for_you","feed_post_header","related_profiles","search_suggestions",
            "search_recent","search_history","ad_row","search_posts_results","remote_suggestions");
    }

    static Node pane(Node root,String mode,boolean threads) {
        List<Node> candidates=new ArrayList<>();
        findPanes(root,mode,threads,candidates);
        return candidates.size()==1?candidates.get(0):null;
    }

    static List<Node> navigable(Node pane,Predicate<Node> predicate) {
        List<Node> result=new ArrayList<>();
        navigable(pane,predicate,result);
        return result;
    }

    private static void navigable(Node root,Predicate<Node> test,List<Node> result) {
        if (root==null||extraneous(root)) return;
        if (test.test(root)) result.add(root);
        for (Node child:root.children) navigable(child,test,result);
    }

    private static boolean searchArea(Node node) {
        return node.is("SearchResultsScreen","SearchScreen","SearchTabScreen","search_screen","search_results_container");
    }

    private static boolean hasModernInstagramSearch(Node root) {
        return !navigable(root,n->n.is("search_tab_bar_layout")).isEmpty();
    }

    private static Node instagramSearchTabs(Node root,Node pane) {
        Node area=uniqueNavigable(root,n->n.children.stream().filter(c->c.is("view_switcher_container")).count()==1&&
            n.children.stream().filter(c->c.is("tabbed_pager")&&(pane==null||has(c,pane))).count()==1);
        if (area==null) return null;
        Node switcher=area.children.stream().filter(c->c.is("view_switcher_container")).findFirst().orElse(null);
        Node bar=uniqueNavigable(switcher,n->n.is("search_tab_bar_layout"));
        return uniqueNavigable(bar,n->n.is("scrollable_tab_layout"));
    }

    private static Node relationTabs(Node scope) {
        Node bar=null;
        for (Node candidate:scope.children) {
            if (!relationTabStrip(candidate)) continue;
            if (bar!=null) return null;
            bar=candidate;
        }
        if (bar==null) return null;
        int followers=0, following=0;
        for (Node tab:bar.children) {
            if (!tab.is("TabHeaderItem")) continue;
            boolean isFollowers=tabLabel(tab,"followers"), isFollowing=tabLabel(tab,"following");
            if (isFollowers&&isFollowing) return null;
            if (isFollowers) followers++;
            if (isFollowing) following++;
        }
        return followers==1&&following==1?bar:null;
    }

    private static boolean relationTabStrip(Node node) {
        return node.id.isEmpty()&&node.children.stream().filter(n->n.is("TabHeaderItem")).count()>=2;
    }

    private static Node modernThreadsList(Node root,Node pane) {
        if (pane==null||!pane.is("IgLazyColumn")) return null;
        return uniqueNavigable(root,n->n.children.stream().filter(c->c.is("navigation_bar_title")).count()==1&&
            n.children.stream().anyMatch(c->c.is("IgLazyRow")&&c.children.contains(pane))&&
            n.children.stream().anyMatch(ScrapeUsers::relationTabStrip));
    }

    static Node area(Node root,Node pane,boolean keyword) {
        if (root==null||pane==null) return root;
        Node scope=root;
        Node cursor=root;
        while (cursor!=null) {
            if (keyword?searchArea(cursor):
                cursor.is("ProfileFollowersSheet","FollowListScreen","follow_list_container","unified_follow_list"))
                scope=cursor;
            Node next=null;
            for (Node child:cursor.children) if (!extraneous(child)&&has(child,pane)) {next=child;break;}
            cursor=next;
        }
        return scope;
    }

    private static List<Node> evidence(Node root,Node pane,Predicate<Node> predicate) {
        List<Node> fields=new ArrayList<>();
        if (root!=null) evidence(root,pane,predicate,fields);
        return fields;
    }

    private static void evidence(Node root,Node pane,Predicate<Node> predicate,List<Node> fields) {
        if (predicate.test(root)) fields.add(root);
        for (Node child:root.children) {
            if (extraneous(child)) continue;
            if (child.is("profile_header","follow_list_header","user_list_header","navigation_bar","action_bar",
                "search_header","search_results_header","tab_header","tabs","tab_row","tab_bar","search_tabs","profile_tabs",
                "search_people_results","search_accounts_results")||
                pane!=null&&has(child,pane)) {
                evidence(child,pane,predicate,fields);
            } else if (predicate.test(child)) {
                fields.add(child);
            }
        }
    }

    private static boolean findPanes(Node node,String mode,boolean threads,List<Node> candidates) {
        if (node==null||extraneous(node)) return false;
        boolean nested=false;
        for (Node child:node.children) nested=findPanes(child,mode,threads,candidates)||nested;
        if (nested) return true;
        if (isPane(node,mode,threads)) {
            candidates.add(node);
            return true;
        }
        return false;
    }

    static boolean correctMode(Node root,Node pane,String mode,boolean threads) {
        if (pane==null) return false;
        Node area=area(root,pane,mode.equals("keyword"));
        if (mode.equals("keyword")) {
            if (!threads && hasModernInstagramSearch(root)) {
                Node bar=instagramSearchTabs(root,pane);
                Node active=uniqueNavigable(bar,n->n.id.isEmpty()&&n.clickable&&n.children.isEmpty()&&n.selected);
                return active!=null&&exactLabel(active,"keyword");
            }
            if (!evidence(area,pane,n->selected(n)&&(
                n.is("search_posts_tab","search_top_tab","search_tags_tab","search_reels_tab")||
                n.is("TabHeaderItem","tab_bar_button","tab_layout_item")&&
                (tabLabel(n,"posts")||tabLabel(n,"top")||tabLabel(n,"tags")))).isEmpty()) return false;
            Node tab=tab(area,pane,mode,threads);
            if (tab!=null) return selected(tab);
            return within(root,pane,n->n.is("search_people_results","search_accounts_results","row_search_user_list"));
        }
        Node relation=threads?modernThreadsList(root,pane):null;
        if (relation!=null) {
            Node active=unique(relationTabs(relation),n->n.is("TabHeaderItem")&&selected(n));
            return active!=null&&tabLabel(active,mode);
        }
        String other=mode.equals("followers")?"following":"followers";
        if (within(root,pane,n->n.is(other+"_list","profile_"+other+"_list"))) return false;
        Node opposite=tab(area,pane,other,threads);
        if (opposite!=null&&selected(opposite)) return false;
        Node tab=tab(area,pane,mode,threads);
        return tab!=null?selected(tab):within(root,pane,n->n.is(mode+"_list","profile_"+mode+"_list"));
    }

    private static boolean tabLabel(Node node,String mode) {
        return label(node,mode)||!find(node,n->n.is("tab_label","ig_text")&&label(n,mode)).isEmpty();
    }

    private static boolean within(Node root,Node pane,Predicate<Node> scope) {
        return !find(root,n->scope.test(n)&&has(n,pane)).isEmpty();
    }

    private static boolean has(Node root,Node pane) {
        return root==pane||root.children.stream().anyMatch(child->has(child,pane));
    }

    static boolean selected(Node tab) {
        return tab.selected || find(tab,n->n.is("tab_label","ig_text") && n.selected).size()==1;
    }

    private static String row(Node node,String mode,boolean threads) {
        if (!threads) {
            return node.is(mode.equals("keyword")?"row_search_user_username":"follow_list_username") ?
                handleField(node):"";
        }
        if (!node.is("BdsPeopleCell")) return "";
        List<Node> handleFields=new ArrayList<>();
        ownHandles(node,handleFields);
        if (!handleFields.isEmpty()) {
            String value=handleField(handleFields.get(0));
            return handleFields.stream().allMatch(field->handleField(field).equals(value))?value:"";
        }
        for (Node field:node.children) if (field.is("ig_text")) return handleField(field);
        return "";
    }

    private static void ownHandles(Node row,List<Node> fields) {
        for (Node child:row.children) {
            if (extraneous(child)||child.is("BdsPeopleCell")) continue;
            if (child.is("user_name","account_username","profile_username","search_user_username",
                "row_search_user_username","follow_list_username","username")) fields.add(child);
            ownHandles(child,fields);
        }
    }

    static List<String> names(Node pane,String mode,boolean threads) {
        Set<String> names=new LinkedHashSet<>();
        collect(pane,mode,threads,names);
        return new ArrayList<>(names);
    }

    static List<String> names(Node root,Node pane,String mode,boolean threads) {
        if (!threads||mode.equals("keyword")||modernThreadsList(root,pane)==null) return names(pane,mode,threads);
        Set<String> names=new LinkedHashSet<>();
        for (Node entry:pane.children) {
            if (!entry.is("FollowingGraphUserCellRow")) continue;
            Node cell=uniqueNavigable(entry,n->n.is("BdsPeopleCell"));
            if (cell==null||!entry.children.contains(cell)) continue;
            String name=row(cell,mode,true);
            if (!name.isEmpty()) names.add(name);
        }
        return new ArrayList<>(names);
    }

    private static void collect(Node root,String mode,boolean threads,Set<String> names) {
        if (root==null||extraneous(root)) return;
        String value=row(root,mode,threads);
        if (!value.isEmpty()) names.add(value);
        for (Node child:root.children) collect(child,mode,threads,names);
    }

    static boolean empty(Node pane) {
        return !find(pane,n->n.is("empty_list","search_empty_state","no_search_results","follow_list_empty",
            "empty_state","no_results","empty_list_view")).isEmpty();
    }

    static boolean more(Node node) {
        return node.clickable && (node.is("see_more_button","row_load_more_button","show_more","see_more","follow_list_see_more") ||
            node.text.equals("See more")||node.description.equals("See more"));
    }
}
