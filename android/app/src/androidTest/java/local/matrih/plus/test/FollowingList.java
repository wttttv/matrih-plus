package local.matrih.plus.test;

import java.util.ArrayList;
import java.util.Collections;
import java.util.HashSet;
import java.util.LinkedHashMap;
import java.util.LinkedHashSet;
import java.util.List;
import java.util.Locale;
import java.util.Map;
import java.util.Objects;
import java.util.Set;
import java.util.function.Predicate;
import java.util.regex.Pattern;
import local.matrih.plus.test.SelectedComments.Node;

final class FollowingList {
    private static final String FOLLOWING="following| subscriptions|Pids|mengikuti| ⁇ | ⁇ | ⁇";
    private static final String FOLLOWERS="followers|Subscribers|Pengikut| ⁇ | ⁇ | ⁇ | ⁇ | ⁇ | ⁇";
    private static final Pattern NUMBER=Pattern.compile("[0-9]+|[0-9]{1,3}(?:([, .])[0-9]{3})(?:\\1[0-9]{3})*");
    private static final Pattern SUGGESTIONS=Pattern.compile("(?:suggested|recommended|related) (?:accounts|profiles|people).*|"+
        "suggested for you|suggestions(?: for you)?|recommendations|people you may know|discover people|"+
        "рекомендации|рекомендуемые (?:аккаунты|профили)|возможно, вы знакомы|рекомендовані (?:акаунти|профілі)");

    private final boolean threads;
    private final String owner;

    FollowingList(boolean threads,String owner) {
        this.threads=threads;
        this.owner=owner;
    }

    static final class Entry {
        final String name;
        final int index;

        Entry(String name,int index) {
            this.name=name;
            this.index=index;
        }
    }

    static final class Page {
        final Node area;
        final Node pane;
        final Node collection;
        final Node scroller;
        final List<Entry> entries;
        final Integer total;
        final boolean empty;
        final boolean sectionEnd;
        final Set<String> recommended;

        Page(Node pane,Node scroller,List<Entry> entries,Integer total,boolean empty) {
            this(pane,pane,pane,scroller,entries,total,empty,false,Collections.emptySet());
        }

        Page(Node area,Node pane,Node collection,Node scroller,List<Entry> entries,Integer total,boolean empty,
             boolean sectionEnd,Set<String> recommended) {
            this.area=area;
            this.pane=pane;
            this.collection=collection;
            this.scroller=scroller;
            this.entries=entries;
            this.total=total;
            this.empty=empty;
            this.sectionEnd=sectionEnd;
            this.recommended=Collections.unmodifiableSet(new HashSet<>(recommended));
        }

        boolean sameEntries(Page other) {
            if (!Objects.equals(total,other.total)||empty!=other.empty||sectionEnd!=other.sectionEnd||
                !recommended.equals(other.recommended)||entries.size()!=other.entries.size())
                return false;
            for (int index=0;index<entries.size();index++) {
                Entry left=entries.get(index),right=other.entries.get(index);
                if (left.index!=right.index||!left.name.equals(right.name)) return false;
            }
            return true;
        }
    }

    private static String label(String value) {
        return value.replaceAll("[\\p{Z}\\s]+"," ").trim().toLowerCase(Locale.ROOT);
    }

    private static boolean blank(String value) {
        return label(value).isEmpty();
    }

    private static boolean foreign(Node node) {
        return recommendationRegion(node)||suggestionCaption(node)||foreignSurface(node);
    }

    private static boolean foreignSurface(Node node) {
        return node.is("SearchScreen","search_results_list","account_switcher_sheet","switch_accounts_sheet","other_profile_card");
    }

    private static boolean recommendationRegion(Node node) {
        String id=node.id.toLowerCase(Locale.ROOT);
        return id.contains("recommend")||id.contains("suggested")||id.contains("related");
    }

    private static List<Node> local(Node root,Predicate<Node> choose,Predicate<Node> stop) {
        return ProfileAction.local(root,n->!foreign(n)&&choose.test(n),n->foreign(n)||stop.test(n));
    }

    private static Node one(List<Node> entries) {
        return entries.size()==1?entries.get(0):null;
    }

    private static boolean blankLayout(Node n) {
        return n.id.isEmpty()&&n.text.isEmpty()&&n.description.isEmpty()&&n.tap==null&&n.input==null&&n.scroll==null;
    }

    static Integer exactCount(String raw) {
        String value=label(raw);
        value=value.replaceFirst("^(?:"+FOLLOWING+")[: ,]+","").replaceFirst("[: ,]+(?:"+FOLLOWING+")$","");
        if (!NUMBER.matcher(value).matches()) return null;
        try {
            return Integer.valueOf(value.replaceAll("[, .]",""));
        } catch (NumberFormatException unavailable) {
            return null;
        }
    }

    private static String handle(Node field) {
        String text=ScrapeUsers.handle(field.text), desc=ScrapeUsers.handle(field.description);
        if (field.text.trim().isEmpty()) return desc;
        return field.description.trim().isEmpty()||text.equals(desc)?text:"";
    }

    private static boolean identityField(Node n) {
        return n.is("active_account_username","current_account_username","follow_list_owner_username",
            "relationship_list_owner","profile_screen_username","profile_header_username","profile_username","ProfileScreenUsername");
    }

    boolean accountAgrees(Node root) {
        return ownerClaims(root).stream().allMatch(field->agrees(field,true));
    }

    private static List<Node> ownerClaims(Node root) {
        return local(root,n->identityField(n)||n.is("Username","action_bar_title"),n->rowRole(n)||tab(n));
    }

    List<Node> ownerEvidence(Node root) {
        List<Node> fields=ownerClaims(root);
        List<Node> handles=new ArrayList<>();
        for (Node field:fields) if (field.is("Username"))
            handles.addAll(local(field,n->n.is("ig_text"),FollowingList::rowRole));
        fields.addAll(handles);
        return fields;
    }

    private static boolean screen(Node n) {
        return n.is("ProfileFollowersSheet","FollowingGraphScreen","FollowListScreen","follow_list_container","unified_follow_list");
    }

    private static boolean followingPane(Node n) {
        return n.is("following_list","profile_following_list","following_recycler_view");
    }

    private static boolean otherPane(Node n) {
        return n.is("followers_list","profile_followers_list","followers_recycler_view");
    }

    private static boolean genericPane(Node n) {
        return n.is("follow_list_recycler_view","follow_list","following_graph_list","IgLazyColumn","recycler_view");
    }

    private static boolean listLayout(Node node) {
        return blankLayout(node) || node.tap==null && node.input==null &&
            blank(node.text) && blank(node.description) &&
            (genericPane(node)||node.is("follow_list_content","relationships_list","unified_follow_list_recycler_view"));
    }

    private static boolean rowRole(Node n) {
        return rowResource(n.id);
    }

    static boolean rowResource(String resource) {
        int separator=resource.indexOf(":id/");
        String id=separator<0?resource:resource.substring(separator+4);
        switch (id) {
            case "FollowingGraphUserCellRow": case "follow_list_row": case "follow_list_item": case "row_follow_list":
            case "row_user_container": case "row_follow_list_container": case "row_follow_list_user": case "BdsPeopleCell":
                return true;
            default: return false;
        }
    }

    private static boolean rowWrapper(Node n) {
        return blankLayout(n)||n.is("BdsPeopleCell","BdsPeopleCellContent","follow_list_row_content",
            "row_user_content","row_user_info","row_follow_list_data","user_identity","user_name_container");
    }

    private static boolean rowField(Node n) {
        return n.is("follow_list_username","profile_username","account_username","user_name","username");
    }

    Node profileButton(Node root) {
        if (threads) {
            Node container=one(local(root,n->n.is("ProfileBioFollowerCount"),n->rowRole(n)||screen(n)));
            if (container==null) return null;
            return one(container.children.stream().filter(n->!foreign(n)&&n.tap!=null)
                .collect(java.util.stream.Collectors.toList()));
        }
        List<Node> primary=local(root,n->n.is("row_profile_header_following_container")&&n.tap!=null,n->rowRole(n)||screen(n));
        return primary.isEmpty()?one(local(root,n->n.is("profile_header_following_stacked_familiar")&&n.tap!=null,
            n->rowRole(n)||screen(n))):one(primary);
    }

    Integer profileCount(Node root) {
        List<Node> explicit=local(root,n->n.is("profile_header_following_count","row_profile_header_following_count",
            "profile_following_count","following_count"),n->rowRole(n)||screen(n));
        return count(explicit,true);
    }

    private static boolean tab(Node n) {
        return n.is("TabHeaderItem","tab_layout_item","tab_following","user_list_tab_following","follow_list_tab_following",
            "tab_followers","user_list_tab_followers","follow_list_tab_followers","tab_bar_button");
    }

    private static boolean tabLabel(String raw,String classification) {
        String normalized=label(raw);
        return normalized.matches("(?:"+classification+")")||
            normalized.matches("(?:"+classification+")[ :,.]+[0-9., ]+")||
            normalized.matches("[0-9., ]+[ :,.]+(?:"+classification+")");
    }

    private static List<Node> tabFields(Node n) {
        return local(n,x->true,x->x!=n&&tab(x));
    }

    private static boolean tabMatches(Node n,boolean following) {
        if (following?n.is("tab_following","user_list_tab_following","follow_list_tab_following"):
            n.is("tab_followers","user_list_tab_followers","follow_list_tab_followers")) return true;
        return tabFields(n).stream().anyMatch(field->tabLabel(field.text,following?FOLLOWING:FOLLOWERS)||
            tabLabel(field.description,following?FOLLOWING:FOLLOWERS));
    }

    private static boolean tabAgrees(Node tab,boolean following) {
        String type=following?FOLLOWING:FOLLOWERS;
        for (Node field:tabFields(tab)) {
            for (String raw:new String[]{field.text,field.description}) {
                if (!blank(raw)&&!tabLabel(raw,type)&&!NUMBER.matcher(label(raw)).matches()) return false;
            }
        }
        return true;
    }

    private static boolean tabSelected(Node n) {
        return tabFields(n).stream().anyMatch(field->field.selected);
    }

    private static boolean body(Node n) {
        return rowRole(n)||followingPane(n)||otherPane(n)||genericPane(n);
    }

    private Node area(Node root) {
        List<Node> areas=local(root,FollowingList::screen,n->screen(n)||rowRole(n));
        if (!areas.isEmpty()) return one(areas);
        return one(local(root,FollowingList::followingPane,n->body(n)));
    }

    boolean graphVisible(Node root) {
        return !local(root,n->screen(n)||followingPane(n)||otherPane(n),FollowingList::rowRole).isEmpty();
    }

    boolean ownsGraph(Node root) {
        return ownedGraph(root)!=null;
    }

    Node ownedGraph(Node root) {
        Node graph=area(root);
        return graph!=null&&ownArea(root,graph)?graph:null;
    }

    List<Node> layoutEvidence(Node graph) {
        List<Node> layout=ProfileAction.local(graph,n->!rowRole(n)&&!foreignSurface(n)&&
            (screen(n)||followingPane(n)||otherPane(n)||genericPane(n)||tab(n)||graphTitle(n)||countField(n)||
                recommendationRegion(n)||suggestionCaption(n)),n->rowRole(n)||foreign(n));
        List<Node> labels=new ArrayList<>();
        for (Node node:layout) if (tab(node)) labels.addAll(tabFields(node));
        layout.addAll(labels);
        return layout;
    }

    private static boolean graphTitle(Node n) {
        return n.is("action_bar_title","navigation_bar_title","follow_list_title","sheet_title");
    }

    private static boolean countField(Node n) {
        return n.is("following_count","following_total","follow_list_count","following_total_count");
    }

    private boolean ownArea(Node root,Node area) {
        if (!accountAgrees(root)) return false;
        List<Node> claims=local(area,n->identityField(n)||n.is("Username","action_bar_title"),
            n->n!=area&&body(n));
        boolean proven=false;
        for (Node node:claims) {
            if (navigationTitle(node)) continue;
            if (!agrees(node,false)) return false;
            proven=true;
        }
        if (proven) return true;
        // A same-window profile can remain visible behind a graph sheet.
        List<Node> ownHeaders=local(root,n->n.is("profile_header_username","profile_screen_username","ProfileScreenUsername"),
            n->n==area||body(n));
        return !ownHeaders.isEmpty()&&ownHeaders.stream().allMatch(field->owner.equals(handle(field)));
    }

    private boolean agrees(Node field,boolean allowNavigationTitle) {
        if (allowNavigationTitle&&navigationTitle(field)) return true;
        if (field.is("Username")) {
            Node handle=one(local(field,n->n.is("ig_text"),FollowingList::rowRole));
            if (handle==null||!owner.equals(handle(handle))) return false;
            return blank(field.text)&&blank(field.description)||owner.equals(handle(field));
        }
        return owner.equals(handle(field));
    }

    private static boolean navigationTitle(Node node) {
        if (!node.is("action_bar_title")||(blank(node.text)&&blank(node.description))) return false;
        return optionalTabLabel(node.text,FOLLOWING)&&optionalTabLabel(node.description,FOLLOWING)||
            optionalTabLabel(node.text,FOLLOWERS)&&optionalTabLabel(node.description,FOLLOWERS);
    }

    private static boolean optionalTabLabel(String text,String type) {
        return blank(text)||tabLabel(text,type);
    }

    private List<Node> headerTabs(Node area) {
        List<Node> tabs=local(area,FollowingList::tab,n->n!=area&&(body(n)||tab(n)));
        return tabs.stream().anyMatch(tab->tabFields(tab).stream().anyMatch(part->part!=tab&&tab(part)))?null:tabs;
    }

    Node tabButton(Node root) {
        Node area=area(root);
        if (area==null||!ownArea(root,area)) return null;
        List<Node> tabs=headerTabs(area);
        if (tabs==null) return null;
        Node followers=one(tabs.stream().filter(n->tabMatches(n,false))
            .collect(java.util.stream.Collectors.toList()));
        if (followers==null||tabMatches(followers,true)||!tabAgrees(followers,false)||!tabSelected(followers)||
            tabs.stream().anyMatch(n->n!=followers&&tabSelected(n))) return null;
        Node following=one(tabs.stream().filter(n->tabMatches(n,true))
            .collect(java.util.stream.Collectors.toList()));
        return following!=null&&!tabSelected(following)&&!tabMatches(following,false)&&tabAgrees(following,true)&&
            following.tap!=null?following:null;
    }

    private static boolean loading(Node node) {
        return node.is("loading_spinner","progress_bar","list_progress_bar","loading_row","BdsSpinner","follow_list_loading");
    }

    Page page(Node root,Integer profileCount) {
        Node area=area(root);
        if (area==null||!ownArea(root,area)||!local(area,FollowingList::loading,n->false).isEmpty()) return null;
        List<Node> titles=local(area,FollowingList::graphTitle,
            n->n!=area&&(body(n)||tab(n)));
        if (titles.stream().anyMatch(n->tabLabel(n.text,FOLLOWERS)||tabLabel(n.description,FOLLOWERS))) return null;
        List<Node> tabs=headerTabs(area);
        if (tabs==null) return null;
        List<Node> following=tabs.stream().filter(n->tabMatches(n,true)).collect(java.util.stream.Collectors.toList());
        List<Node> followers=tabs.stream().filter(n->tabMatches(n,false)).collect(java.util.stream.Collectors.toList());
        if (following.size()>1||followers.size()>1||followers.stream().anyMatch(f->tabSelected(f)||!tabAgrees(f,false))) return null;
        Node selected=one(following);
        if (selected!=null&&(!tabSelected(selected)||tabMatches(selected,false)||!tabAgrees(selected,true))||
            tabs.stream().anyMatch(n->n!=selected&&tabSelected(n))) return null;

        List<Node> panels=local(area,n->followingPane(n)||genericPane(n)||otherPane(n),n->body(n)||tab(n));
        Node pane=one(panels);
        if (pane==null||otherPane(pane)||selected==null&&!followingPane(pane)) return null;
        if (!local(pane,n->n!=pane&&(followingPane(n)||otherPane(n)||screen(n)),n->false).isEmpty()) return null;
        List<Node> rows=new ArrayList<>();
        List<Node> emptyMarkers=new ArrayList<>();
        CollectionView view=readCollection(pane,rows,emptyMarkers);
        if (view==null) return null;
        Node collection=view.source;

        Integer total=profileCount;
        List<Node> countFields=local(area,FollowingList::countField,FollowingList::rowRole);
        if (selected!=null) countFields.addAll(tabFields(selected));
        Integer visible=count(countFields,false);
        if (visible!=null&&visible<0||total!=null&&visible!=null&&!total.equals(visible)) return null;
        if (visible!=null) total=visible;
        List<Node> scrollers=local(pane,n->n.scroll!=null&&contains(n,collection),FollowingList::rowRole);
        Node scroll=one(scrollers);
        if (scrollers.size()>1) return null;
        List<Node> collections=local(pane,n->n.collectionRows>=0,n->rowRole(n));
        if (collections.stream().anyMatch(n->n!=pane&&n!=scroll&&n!=collection)) return null;
        Set<Integer> rowCounts=new HashSet<>();
        if (total!=null) rowCounts.add(total);
        for (Node node:collections) rowCounts.add(node.collectionRows);
        if (rowCounts.size()>1) return null;
        int rowCount=collection.collectionRows;

        List<Entry> entries=new ArrayList<>();
        Set<String> unique=new HashSet<>();
        for (Node row:rows) {
            Entry entry=entry(row);
            if (entry==null||entry.name.equals(owner)||!unique.add(entry.name)) return null;
            entries.add(entry);
        }
        if (total==null&&rowCount>=0&&entries.stream().allMatch(entry->entry.index>=0)) total=rowCount;
        if (emptyMarkers.size()>1||!entries.isEmpty()&&!emptyMarkers.isEmpty()) return null;
        boolean empty=emptyMarkers.size()==1;
        return new Page(area,pane,collection,scroll,entries,total,empty,view.sectionEnd,recommendedInWindow(root));
    }

    private static boolean contains(Node root,Node item) {
        return root==item||root.children.stream().anyMatch(child->contains(child,item));
    }

    private static boolean emptyMarker(Node node) {
        return node.is("empty_list","follow_list_empty","empty_state","empty_list_view");
    }

    private boolean sectionHeading(Node node) {
        String id=node.id.toLowerCase(Locale.ROOT);
        if (id.matches(".*(?:suggest|recommend|related).*(?:header|title)$")) return true;
        if (node.is("section_header","group_header","list_header","section_title")) {
            List<Node> fields=ProfileAction.local(node,n->true,FollowingList::rowRole);
            return fields.stream().anyMatch(field->!optionalTabLabel(field.text,FOLLOWING)||
                !optionalTabLabel(field.description,FOLLOWING));
        }
        if (!suggestionCaption(node)) return false;
        // Labelled groups with real rows have their own scope. A caption with only decoration
        // ends the current collection, even when the UI renders it as a compound control.
        Set<String> names=new HashSet<>();
        return !readRecommendationRows(node,names)||names.isEmpty();
    }

    Set<String> recommendedInWindow(Node root) {
        Set<String> names=new HashSet<>();
        List<Node> sections=ProfileAction.local(root,n->!rowRole(n)&&!foreignSurface(n)&&
            (recommendationRegion(n)||suggestionCaption(n)),
            n->rowRole(n)||foreign(n));
        for (Node section:sections) {
            List<Node> entries=ProfileAction.local(section,n->rowRole(n)&&!foreignSurface(n),
                n->rowRole(n)||foreignSurface(n));
            for (Node entry:entries) {
                String name=rowIdentity(entry);
                if (name!=null) names.add(name);
            }
        }
        return names;
    }

    private boolean readRecommendationRows(Node root,Set<String> names) {
        for (Node child:root.children) {
            boolean own=!foreign(child);
            if (own&&rowRole(child)) {
                String username=rowIdentity(child);
                if (username==null||!names.add(username)) return false;
            } else if (own&&listLayout(child)) {
                if (!readRecommendationRows(child,names)) return false;
            } else if (!ProfileAction.local(child,n->rowRole(n)||rowField(n),n->false).isEmpty()) {
                return false;
            }
        }
        return true;
    }

    private static boolean suggestionCaption(Node node) {
        return SUGGESTIONS.matcher(label(node.text)).matches()||SUGGESTIONS.matcher(label(node.description)).matches();
    }

    private static final class CollectionView {
        final Node source;
        final boolean sectionEnd;

        CollectionView(Node source,boolean sectionEnd) {
            this.source=source;
            this.sectionEnd=sectionEnd;
        }
    }

    private CollectionView readCollection(Node pane,List<Node> rows,List<Node> emptyMarkers) {
        List<Node> nested=new ArrayList<>();
        BodyRead result=readBody(pane,rows,emptyMarkers,nested);
        if (result==BodyRead.INVALID||nested.size()>1) return null;
        boolean sectionEnd=result==BodyRead.OTHER_SECTION;
        if (nested.isEmpty()) return new CollectionView(pane,sectionEnd);
        if (!rows.isEmpty()||!emptyMarkers.isEmpty()) return null;
        CollectionView inner=readCollection(nested.get(0),rows,emptyMarkers);
        return inner==null?null:new CollectionView(inner.source,sectionEnd||inner.sectionEnd);
    }

    private enum BodyRead { END, OTHER_SECTION, INVALID }

    private BodyRead readBody(Node parent,List<Node> rows,List<Node> emptyMarkers,List<Node> nested) {
        for (Node child:parent.children) {
            if (sectionHeading(child)) return BodyRead.OTHER_SECTION;
            if (foreign(child)) {
                if (recommendationRegion(child)) {
                    if (!readRecommendationRows(child,new HashSet<>())) return BodyRead.INVALID;
                }
                continue;
            }
            if (rowRole(child)) rows.add(child);
            else if (emptyMarker(child)) emptyMarkers.add(child);
            else if (genericPane(child)&&listLayout(child)) nested.add(child);
            else if (listLayout(child)) {
                BodyRead result=readBody(child,rows,emptyMarkers,nested);
                if (result!=BodyRead.END) return result;
            } else if (!ProfileAction.local(child,this::sectionHeading,
                n->foreign(n)||rowRole(n)||genericPane(n)).isEmpty()) {
                return BodyRead.OTHER_SECTION;
            } else if (!local(child,n->rowRole(n)||rowField(n)||genericPane(n)||emptyMarker(n),n->false).isEmpty()) {
                return BodyRead.INVALID;
            }
        }
        return BodyRead.END;
    }

    private static Integer count(List<Node> fields,boolean strict) {
        Integer result=null;
        for (Node field:fields) for (String raw:new String[]{field.text,field.description}) {
            String text=label(raw);
            if (text.isEmpty()||text.matches(FOLLOWING)) continue;
            Integer value=exactCount(text);
            if (value==null) {
                if (strict||text.matches(".*[0-9].*")||field.is("following_count","following_total","follow_list_count","following_total_count","tab_count")) return -1;
                continue;
            }
            if (result!=null&&!result.equals(value)) return -1;
            result=value;
        }
        return result;
    }

    private Entry entry(Node row) {
        List<Node> controls=local(row,n->n.is("follow_list_button","follow_list_follow_button","follow_list_follow_status",
            "follow_list_row_follow_button","follow_list_row_following_button","relationship_status",
            "following_graph_follow_button","profile_screen_follow_button","BdsButton"),n->false);
        if (controls.stream().anyMatch(control->!followingControl(control))) return null;
        String name=rowIdentity(row);
        if (name==null) return null;
        List<Node> indexes=local(row,n->n.rowIndex>=0,n->false);
        int index=indexes.isEmpty()?-1:indexes.get(0).rowIndex;
        if (indexes.stream().anyMatch(n->n.rowIndex!=index)) return null;
        return new Entry(name,index);
    }

    private String rowIdentity(Node row) {
        List<Node> nestedRows=local(row,n->n!=row&&rowRole(n),n->false);
        if (nestedRows.size()>1||nestedRows.stream().anyMatch(n->!threads||!n.is("BdsPeopleCell"))) return null;
        List<Node> identities=new ArrayList<>();
        collectFields(row,identities);
        List<Node> allIdentities=local(row,FollowingList::rowField,n->false);
        String name;
        if (!identities.isEmpty()) {
            name=handle(identities.get(0));
        } else if (threads) {
            Node cell=row.is("BdsPeopleCell")?row:one(local(row,n->n.is("BdsPeopleCell"),n->n.is("BdsPeopleCell")));
            if (cell==null) return null;
            List<Node> labels=cell.children.stream().filter(n->n.is("ig_text")).collect(java.util.stream.Collectors.toList());
            if (labels.isEmpty()) return null;
            name=handle(labels.get(0));
        } else {
            return null;
        }
        if (name.isEmpty()||allIdentities.stream().anyMatch(field->!name.equals(handle(field)))) return null;
        Set<String> tagged=new HashSet<>();
        for (Node field:local(row,n->n==row||n.is("BdsPeopleCell","ig_text")||rowField(n),n->false)) {
            for (String raw:new String[]{field.text,field.description}) {
                if (raw.trim().startsWith("@")) tagged.add(ScrapeUsers.handle(raw));
            }
        }
        return tagged.stream().anyMatch(value->!value.equals(name))?null:name;
    }

    private static boolean followingControl(Node control) {
        boolean seen=false;
        for (Node part:local(control,n->true,n->false)) {
            for (String raw:new String[]{part.text,part.description}) {
                if (blank(raw)) continue;
                if (!label(raw).matches(FOLLOWING+"|вы подписаны|подписан|подписана|已关注|已追蹤")) return false;
                seen=true;
            }
        }
        return seen;
    }

    private static void collectFields(Node n,List<Node> fields) {
        for (Node child:n.children) {
            if (foreign(child)) continue;
            if (rowField(child)) fields.add(child);
            else if (rowWrapper(child)) collectFields(child,fields);
        }
    }

    static final class Coverage {
        private final List<String> names=new ArrayList<>();
        private final Map<Integer,String> indexed=new LinkedHashMap<>();
        private final Set<String> recommended=new HashSet<>();
        private Integer total;
        private Boolean hasIndexes;
        private boolean invalid;

        void observeRecommendations(Set<String> names) {
            recommended.addAll(names);
            if (this.names.stream().anyMatch(names::contains)) invalid=true;
        }

        boolean append(Page page) {
            observeRecommendations(page.recommended);
            if (invalid||page.total==null||page.total<0||total!=null&&!total.equals(page.total)) return fail();
            total=page.total;
            if (page.entries.stream().anyMatch(entry->recommended.contains(entry.name))) return fail();
            if (page.entries.isEmpty()) return total==0&&page.empty&&names.isEmpty()||fail();
            if (total==0) return fail();
            boolean positions=page.entries.get(0).index>=0;
            if (hasIndexes!=null&&hasIndexes!=positions) return fail();
            hasIndexes=positions;
            int previous=-1;
            for (Entry entry:page.entries) {
                if ((entry.index>=0)!=positions||positions&&(entry.index>=total||previous>=0&&entry.index!=previous+1)) return fail();
                previous=entry.index;
            }
            List<String> current=new ArrayList<>();
            for (Entry entry:page.entries) current.add(entry.name);
            if (positions) {
                for (Entry entry:page.entries) {
                    String old=indexed.get(entry.index);
                    if (old!=null&&!old.equals(entry.name)||old==null&&names.contains(entry.name)) return fail();
                    if (old==null) {
                        indexed.put(entry.index,entry.name);
                        names.add(entry.name);
                    }
                }
            } else {
                int overlap=Math.min(names.size(),current.size());
                while (overlap>0&&!names.subList(names.size()-overlap,names.size()).equals(current.subList(0,overlap))) overlap--;
                if (!names.isEmpty()&&overlap==0) return fail();
                for (String name:current.subList(overlap,current.size())) {
                    if (names.contains(name)) return fail();
                    names.add(name);
                }
            }
            return names.size()<=total||fail();
        }

        private boolean fail() {
            invalid=true;
            return false;
        }

        boolean complete() {
            return !invalid&&total!=null&&names.size()==total;
        }

        List<String> names() {
            if (!Boolean.TRUE.equals(hasIndexes)) return names.stream().filter(name->!recommended.contains(name))
                .collect(java.util.stream.Collectors.toList());
            return indexed.entrySet().stream().sorted(Map.Entry.comparingByKey()).map(Map.Entry::getValue)
                .filter(name->!recommended.contains(name))
                .collect(java.util.stream.Collectors.toList());
        }

        Integer total() {return total;}

        int size() {return names.size();}
    }
}
