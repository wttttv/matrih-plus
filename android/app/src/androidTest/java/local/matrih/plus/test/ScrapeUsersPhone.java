package local.matrih.plus.test;

import android.app.UiAutomation;
import android.graphics.Rect;
import android.os.Bundle;
import android.os.SystemClock;
import android.view.accessibility.AccessibilityNodeInfo;
import androidx.test.uiautomator.UiDevice;
import java.io.IOException;
import java.util.ArrayList;
import java.util.HashSet;
import java.util.IdentityHashMap;
import java.util.List;
import java.util.Map;
import java.util.Set;
import java.util.function.Predicate;
import java.util.function.Function;
import org.json.JSONArray;
import org.json.JSONObject;

final class ScrapeUsersPhone {
    private final UiAutomation automation;
    private final UiDevice device;
    private final FeedPost.Host host;
    private final String pkg, mode, term;
    private final boolean threads;
    private boolean requireResultQuery;

    private ScrapeUsersPhone(UiAutomation automation,UiDevice device,JSONObject args,FeedPost.Host host) throws Exception {
        this.automation=automation;
        this.device=device;
        this.host=host;
        this.pkg=args.getString("package");
        this.mode=args.getString("mode");
        this.term=args.getString("term");
        String platform=args.getString("platform");
        if (!platform.equals("threads")&&!platform.equals("instagram") ||
            !pkg.matches("[A-Za-z0-9_]+([.][A-Za-z0-9_]+)+") ||
            !mode.matches("followers|following|keyword") ||
            (!mode.equals("keyword")&&!term.equals(ScrapeUsers.handle(term))) ||
            term.trim().isEmpty()) throw new IOException("Incorrect scanning parameters");
        this.threads=platform.equals("threads");
    }

    static String run(UiAutomation auto,UiDevice device,JSONObject args,FeedPost.Host host) throws Exception {
        return new ScrapeUsersPhone(auto,device,args,host).scan();
    }

    private static String text(CharSequence value) {return value==null?"":value.toString();}

    private static final class Screen {
        final Map<ScrapeUsers.Node,AccessibilityNodeInfo> nodes=new IdentityHashMap<>();
        ScrapeUsers.Node root;
        int visited;
    }

    private ScrapeUsers.Node node(AccessibilityNodeInfo row,Screen screen,int level) throws IOException {
        if (row==null||!row.isVisibleToUser()||!pkg.equals(text(row.getPackageName()))) return null;
        if (level>50||++screen.visited>2300) throw new IOException("The user list tree is incomplete");
        List<ScrapeUsers.Node> children=new ArrayList<>();
        for (int i=0;i<row.getChildCount();i++){
            ScrapeUsers.Node child=node(row.getChild(i),screen,level+1);
            if (child!=null)children.add(child);
        }
        ScrapeUsers.Node current=new ScrapeUsers.Node(text(row.getViewIdResourceName()),text(row.getText()),
            text(row.getContentDescription()),row.isEnabled()&&row.isClickable(),row.isEnabled()&&row.isEditable(),
            row.isSelected()||row.isChecked(),row.isEnabled()&&row.isScrollable(),children);
        screen.nodes.put(current,row);
        return current;
    }

    private Screen screen() throws IOException {
        Screen frame=new Screen();
        frame.root=node(automation.getRootInActiveWindow(),frame,0);
        if (mode.equals("keyword")&&ScrapeUsers.hasResultQuery(frame.root)) requireResultQuery=true;
        return frame;
    }

    private void active() throws Exception {
        if (!"ok".equals(host.query(new JSONObject().put("event","scrape_users_continue"))))
            throw new IOException("Gathering stopped");
    }

    private boolean action(Screen screen,ScrapeUsers.Node target,int operation,Bundle arguments) throws Exception {
        if (target==null) return false;
        active();
        AccessibilityNodeInfo control=refreshedControl(screen,target,operation);
        return control!=null&&control.performAction(operation,arguments);
    }

    private AccessibilityNodeInfo refreshedControl(Screen screen,ScrapeUsers.Node target,int operation) throws IOException {
        AccessibilityNodeInfo node=screen.nodes.get(target);
        if (node==null||!node.refresh()||!node.isEnabled()||!node.isVisibleToUser()||
            !pkg.equals(text(node.getPackageName()))||!pkg.equals(device.getCurrentPackageName())||
            !target.id.equals(text(node.getViewIdResourceName()))||!target.text.equals(text(node.getText()))||
            !target.description.equals(text(node.getContentDescription())))
            throw new IOException("The screen changed during reading");
        if (operation==AccessibilityNodeInfo.ACTION_CLICK && !node.isClickable() ||
            operation==AccessibilityNodeInfo.ACTION_SCROLL_FORWARD && !node.isScrollable() ||
            operation==AccessibilityNodeInfo.ACTION_SET_TEXT && !node.isEditable()) return null;
        Rect bounds=new Rect();
        node.getBoundsInScreen(bounds);
        if (bounds.isEmpty())throw new IOException("The necessary element disappeared from the screen");
        return node;
    }

    private boolean click(Screen screen,ScrapeUsers.Node target) throws Exception {
        return action(screen,target,AccessibilityNodeInfo.ACTION_CLICK,null);
    }

    private boolean clickFresh(Function<Screen,ScrapeUsers.Node> lookup) throws Exception {
        active();
        Screen fresh=screen();
        ScrapeUsers.Node target=lookup.apply(fresh);
        if (target==null) return false;
        AccessibilityNodeInfo control=refreshedControl(fresh,target,AccessibilityNodeInfo.ACTION_CLICK);
        if (control==null) return false;
        Screen checked=screen();
        ScrapeUsers.Node proved=lookup.apply(checked);
        AccessibilityNodeInfo current=checked.nodes.get(proved);
        return proved!=null && proved.clickable && control.equals(current) &&
            current.performAction(AccessibilityNodeInfo.ACTION_CLICK,null);
    }

    private Screen waitFor(Predicate<Screen> predicate,int attempts) throws Exception {
        for (int i=0;i<attempts;i++){
            Screen current=screen();
            if (predicate.test(current))return current;
            SystemClock.sleep(450);
        }
        return null;
    }

    private ScrapeUsers.Node profileControl(ScrapeUsers.Node root) {
        if (!ScrapeUsers.profile(root,term,threads))return null;
        if (threads) {
            ScrapeUsers.Node count=ScrapeUsers.unique(root,n->n.is("ProfileBioFollowerCount"));
            if (count==null)return null;
            List<ScrapeUsers.Node> controls=new ArrayList<>();
            for (ScrapeUsers.Node child:count.children) if (child.clickable) controls.add(child);
            return controls.size()==1?controls.get(0):null;
        }
        ScrapeUsers.Node control=ScrapeUsers.unique(root,n->n.clickable&&n.is("row_profile_header_"+mode+"_container"));
        return control!=null?control:ScrapeUsers.unique(root,n->n.clickable&&n.is("profile_header_"+mode+"_stacked_familiar"));
    }

    private boolean listProves(ScrapeUsers.Node root,ScrapeUsers.Node pane) {
        return pane!=null && ScrapeUsers.correctMode(root,pane,mode,threads) &&
            (mode.equals("keyword")?ScrapeUsers.searchInputValue(root,term,threads)&&
                ScrapeUsers.resultQuery(root,pane,term,requireResultQuery):
                ScrapeUsers.sameListOwner(root,pane,term,threads));
    }

    private boolean openList() throws Exception {
        Screen profile=waitFor(frame->!ScrapeUsers.loading(frame.root) &&
            (profileControl(frame.root)!=null||ScrapeUsers.zeroProfileCount(frame.root,term,mode,threads)),30);
        if (profile!=null && ScrapeUsers.zeroProfileCount(profile.root,term,mode,threads)) {
            SystemClock.sleep(450);
            Screen fresh=screen();
            if (ScrapeUsers.zeroProfileCount(fresh.root,term,mode,threads)) return false;
            profile=fresh;
        }
        if (profile==null||profileControl(profile.root)==null||!clickFresh(frame->profileControl(frame.root)))
            throw new IOException("It was not possible to confirm the target profile and its list");
        Screen tabbed=waitFor(frame-> {
            ScrapeUsers.Node pane=ScrapeUsers.pane(frame.root,mode,threads);
            return listProves(frame.root,pane) ||
                ScrapeUsers.sameListOwner(frame.root,pane,term,threads)&&
                    ScrapeUsers.tab(ScrapeUsers.area(frame.root,pane,false),mode,threads)!=null;
        },24);
        if (tabbed==null)throw new IOException("The list of accounts has not been opened");
        ScrapeUsers.Node pane=ScrapeUsers.pane(tabbed.root,mode,threads);
        if (!listProves(tabbed.root,pane)) {
            if (!clickFresh(frame->{
                ScrapeUsers.Node current=ScrapeUsers.pane(frame.root,mode,threads);
                return ScrapeUsers.sameListOwner(frame.root,current,term,threads)
                    ? ScrapeUsers.tab(ScrapeUsers.area(frame.root,current,false),current,mode,threads) : null;
            }))
                throw new IOException("I couldn't select the right tab");
        }
        return true;
    }

    private ScrapeUsers.Node searchInput(ScrapeUsers.Node root) {
        return ScrapeUsers.unique(root,n->n.editable && (threads?
            n.is("BdsSearchBarInput"):n.is("action_bar_search_edit_text","search_bar_real","search_query","search_edit_text")));
    }

    private void search() throws Exception {
        if (threads) {
            Screen current=screen();
            ScrapeUsers.Node home=ScrapeUsers.unique(current.root,n->n.clickable&&n.is("barcelona_tab_main_feed"));
            if (searchInput(current.root)==null &&
                ScrapeUsers.unique(current.root,n->n.is("MainFeedScreen"))==null && home!=null)
                click(current,home);
        }
        Screen begin=waitFor(frame->searchInput(frame.root)!=null||
            ScrapeUsers.unique(frame.root,n->n.clickable&&(threads?n.is("main_feed_search_button"):
                n.is("search_tab","search_button","action_bar_search")))!=null,24);
        if (begin==null)throw new IOException("Cannot open a search for accounts");
        if (searchInput(begin.root)==null) {
            ScrapeUsers.Node button=ScrapeUsers.unique(begin.root,n->n.clickable&&(threads?n.is("main_feed_search_button"):
                n.is("search_tab","search_button","action_bar_search")));
            if (!click(begin,button))throw new IOException("The search button is not available");
            begin=waitFor(frame->searchInput(frame.root)!=null,24);
        }
        if (begin==null)throw new IOException("The account search field is not available");
        ScrapeUsers.Node input=searchInput(begin.root);
        if (!threads && !begin.nodes.get(input).isFocused()) {
            if (!click(begin,input)) throw new IOException("Failed to focus the Instagram search field");
            begin=waitFor(frame->{
                ScrapeUsers.Node field=searchInput(frame.root);
                return field!=null&&frame.nodes.get(field).isFocused();
            },10);
            if (begin==null) throw new IOException("Instagram Search Field Not Getting Focus");
            input=searchInput(begin.root);
        }
        boolean changingQuery=!term.equals(input.text);
        requireResultQuery|=changingQuery&&ScrapeUsers.hasSearchResults(begin.root,threads,!input.text.trim().isEmpty());
        if (changingQuery) {
            Bundle args=new Bundle();
            args.putCharSequence(AccessibilityNodeInfo.ACTION_ARGUMENT_SET_TEXT_CHARSEQUENCE,term);
            if (!action(begin,input,AccessibilityNodeInfo.ACTION_SET_TEXT,args))throw new IOException("Failed to enter request");
        }
        if (threads) {
            for (int poll=0;poll<8;poll++) {
                active();
                SystemClock.sleep(2000);
                Screen result=screen();
                ScrapeUsers.Node pane=ScrapeUsers.pane(result.root,mode,threads);
                boolean confirmed=ScrapeUsers.resultQuery(result.root,pane,term,true);
                if (listProves(result.root,pane)&&(!changingQuery||confirmed)) break;
                retainPriorResults(result,changingQuery,confirmed);
                ScrapeUsers.Node suggestion=keywordRow(result.root);
                if (suggestion!=null && submitKeyword(result,suggestion,changingQuery)) break;
                if (poll==7) throw new IOException("Threads did not show a search for a given request");
            }
        } else {
            active();
            if (!pkg.equals(device.getCurrentPackageName()) || !device.pressEnter())
                throw new IOException("Failed to submit a search request");
            Screen tabbed=waitFor(frame->ScrapeUsers.searchInputValue(frame.root,term,false)&&
                ScrapeUsers.tab(frame.root,"keyword",false)!=null,24);
            if (tabbed==null)throw new IOException("The account tab did not open");
            ScrapeUsers.Node tab=ScrapeUsers.tab(tabbed.root,"keyword",false);
            if (!ScrapeUsers.selected(tab) && !clickFresh(frame->ScrapeUsers.searchInputValue(frame.root,term,false)
                ? ScrapeUsers.tab(frame.root,"keyword",false) : null))
                throw new IOException("I was unable to select the account tab");
        }
    }

    private void retainPriorResults(Screen frame,boolean changingQuery,boolean confirmed) {
        if (changingQuery&&!confirmed&&ScrapeUsers.hasSearchResults(frame.root,threads,true))
            requireResultQuery=true;
    }

    private boolean submitKeyword(Screen previous,ScrapeUsers.Node suggestion,boolean changingQuery) throws Exception {
        active();
        Screen fresh=screen();
        ScrapeUsers.Node pane=ScrapeUsers.pane(fresh.root,mode,threads);
        retainPriorResults(fresh,changingQuery,ScrapeUsers.resultQuery(fresh.root,pane,term,true));
        ScrapeUsers.Node candidate=keywordRow(fresh.root);
        if (candidate==null || !previous.nodes.get(suggestion).equals(fresh.nodes.get(candidate))) return false;
        AccessibilityNodeInfo control=refreshedControl(fresh,candidate,AccessibilityNodeInfo.ACTION_CLICK);
        if (control==null) return false;
        Screen confirmed=screen();
        ScrapeUsers.Node confirmedPane=ScrapeUsers.pane(confirmed.root,mode,threads);
        retainPriorResults(confirmed,changingQuery,ScrapeUsers.resultQuery(confirmed.root,confirmedPane,term,true));
        ScrapeUsers.Node finalChoice=keywordRow(confirmed.root);
        return finalChoice!=null&&control.equals(confirmed.nodes.get(finalChoice))&&
            ScrapeUsers.exactKeywordRow(node(control,new Screen(),0),term)&&
            control.performAction(AccessibilityNodeInfo.ACTION_CLICK,null);
    }

    private ScrapeUsers.Node keywordRow(ScrapeUsers.Node root) {
        if (!ScrapeUsers.searchInputValue(root,term,true))return null;
        return ScrapeUsers.keywordRow(root,term);
    }

    private String scan() throws Exception {
        active();
        if (mode.equals("keyword")) search();
        else if (!openList()) return "empty";
        Set<String> seen=new HashSet<>();
        int unchanged=0;
        for (int round=0;round<1000;round++) {
            active();
            Screen current=waitFor(frame->{
                ScrapeUsers.Node pane=ScrapeUsers.pane(frame.root,mode,threads);
                return listProves(frame.root,pane)&&!ScrapeUsers.loading(ScrapeUsers.area(frame.root,pane,mode.equals("keyword")))&&
                    (!ScrapeUsers.names(frame.root,pane,mode,threads).isEmpty()||ScrapeUsers.empty(pane));
            },24);
            if (current==null)throw new IOException("Not confirmed profile, request or uploaded list");
            ScrapeUsers.Node pane=ScrapeUsers.pane(current.root,mode,threads);
            List<String> names=ScrapeUsers.names(current.root,pane,mode,threads);
            if (names.isEmpty())return seen.isEmpty()?"empty":"end";
            List<String> fresh=new ArrayList<>();
            for (String name:names) if (seen.add(name))fresh.add(name);
            for (int pos=0;pos<fresh.size();pos+=200) {
                List<String> batch=fresh.subList(pos,Math.min(fresh.size(),pos+200));
                String ack=host.query(new JSONObject().put("event","scrape_users_page").put("names",new JSONArray(batch)));
                if ("limit".equals(ack))return "limit";
                if (!"ok".equals(ack))throw new IOException("Mac doesn't keep a name page");
            }
            unchanged=fresh.isEmpty()?unchanged+1:0;
            if (unchanged>=3)return "unchanged";
            List<ScrapeUsers.Node> more=ScrapeUsers.navigable(pane,ScrapeUsers::more);
            if (more.size()==1 && !threads && !mode.equals("keyword") && click(current,more.get(0))){
                SystemClock.sleep(1800);
                continue;
            }
            List<ScrapeUsers.Node> scroll=ScrapeUsers.navigable(pane,n->n.scrollable);
            if (scroll.isEmpty())return "end";
            if (scroll.size()!=1)throw new IOException("There are several scroll areas on the screen");
            if (!action(current,scroll.get(0),AccessibilityNodeInfo.ACTION_SCROLL_FORWARD,null)) return "end";
            SystemClock.sleep(threads?2000:1200);
        }
        return "unchanged";
    }
}
