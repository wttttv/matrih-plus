package local.matrih.plus.test;

import java.io.IOException;
import java.util.ArrayList;
import java.util.Collections;
import java.util.HashSet;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.Set;
import java.util.function.Predicate;
import java.util.stream.Collectors;
import org.json.JSONArray;
import org.json.JSONObject;

final class FollowBack {
    private static final java.util.regex.Pattern MENTION=java.util.regex.Pattern.compile(
        "(?<![A-Za-z0-9_.@])@([A-Za-z0-9_.]{1,30})(?![A-Za-z0-9_.])");
    static final class Row {
        final String handle, state;
        final ScrapeUsers.Node control, identity;
        Row(String handle,String state,ScrapeUsers.Node control,ScrapeUsers.Node identity) {
            this.handle=handle; this.state=state; this.control=control; this.identity=identity;
        }
    }
    static final class Page {
        final ScrapeUsers.Node list;
        final Map<String,Row> rows;
        final Set<String> ambiguous;
        final boolean loading, empty;
        Page(ScrapeUsers.Node list,Map<String,Row> rows,Set<String> ambiguous,boolean loading,boolean empty) {
            this.list=list; this.rows=rows; this.ambiguous=ambiguous; this.loading=loading; this.empty=empty;
        }
    }

    interface Screen {
        boolean open(boolean verifyOnly) throws Exception;
        Page page() throws Exception;
        boolean click(Page page, Row row) throws Exception;
        boolean advance(Page page) throws Exception;
        boolean end(Page page) throws Exception;
        String message(String recipient, JSONObject held) throws Exception;
        void pause(long millis);
    }

    private final Screen screen;
    private final FeedPost.Host host;
    private final String owner;
    private final int limit;
    private final boolean sendMessage, threads;
    private final Set<String> seen = new HashSet<>();
    private final Set<String> pendingMessages = new HashSet<>();
    private int used;
    private final JSONObject held;

    FollowBack(Screen screen, FeedPost.Host host, String owner, boolean threads, int limit, boolean sendMessage, JSONObject state) throws Exception {
        this.screen=screen;
        this.host=host;
        this.owner=owner;
        this.threads=threads;
        this.limit=limit;
        this.sendMessage=sendMessage;
        used=state.getInt("used");
        held=state.optJSONObject("held");
        JSONArray processed=state.getJSONArray("seen");
        for (int i=0;i<processed.length();i++) seen.add(processed.getString(i));
        JSONArray pending=state.getJSONArray("pending_messages");
        if (sendMessage) for (int i=0;i<pending.length();i++) pendingMessages.add(pending.getString(i));
    }

    static String event(FeedPost.Host host, String name, JSONObject data) throws Exception {
        String answer=host.query(data.put("event","follow_back_"+name));
        if (answer==null || answer.isEmpty()) throw new IOException("Mac has not confirmed the stage of the response follow");
        return answer;
    }

    static void ack(FeedPost.Host host,String name,JSONObject data) throws Exception {
        if (!"ok".equals(event(host,name,data))) throw new IOException("Mac does not maintain a state of response follow");
    }

    private String finish(String reason) throws Exception {
        ack(host,"finish",new JSONObject().put("reason",reason));
        return reason;
    }

    private String verify() throws Exception {
        String recipient=held.getString("recipient"), operation=held.getString("operation");
        String outcome;
        if (operation.equals("message")) {
            outcome=screen.message(recipient,held);
        } else {
            outcome="uncertain";
            for (int i=0;i<30;i++) {
                Page page=screen.page();
                if (page==null) break;
                if (page.ambiguous.contains(recipient)) return "uncertain";
                Row row=page.rows.get(recipient);
                if (!page.loading && row!=null && (row.state.equals("following") || row.state.equals("requested"))) {
                    outcome=row.state.equals("following")?"confirmed":"requested";
                    break;
                }
                if (page.loading) screen.pause(650);
                else if (!screen.advance(page)) break;
                else screen.pause(650);
            }
        }
        if (!outcome.equals("confirmed") && !outcome.equals("requested")) return "uncertain";
        ack(host,"readback",new JSONObject().put("recipient",recipient).put("operation",operation).put("outcome",outcome));
        return finish("verified");
    }

    private String follow(Page page,Row row) throws Exception {
        String permit=event(host,"permit",new JSONObject().put("operation","follow").put("owner",owner).put("recipient",row.handle));
        if (permit.equals("limit") || permit.equals("held") || permit.equals("duplicate")) return permit;
        if (!permit.matches("[a-f0-9-]{36}")) throw new IOException("Incorrect Follow Admission");
        used++;
        String outcome="uncertain";
        try {
            if (screen.click(page,row)) {
                for (int i=0;i<12;i++) {
                    screen.pause(400);
                    Page fresh=screen.page();
                    if (fresh!=null && fresh.ambiguous.contains(row.handle)) break;
                    Row result=fresh==null || fresh.loading?null:fresh.rows.get(row.handle);
                    if (result==null) continue;
                    if (result.state.equals("following") || result.state.equals("requested")) {
                        outcome=result.state.equals("following")?"confirmed":"requested";
                        break;
                    }
                }
            }
        } catch (SelectedComments.StaleScreen noTap) {
            outcome="not_tapped";
        }
        ack(host,"result",new JSONObject().put("operation","follow").put("recipient",row.handle)
            .put("permit",permit).put("outcome",outcome));
        return outcome;
    }

    private boolean message(String recipient) throws Exception {
        String result=screen.message(recipient,null);
        if (result.equals("uncertain") || result.equals("held")) return false;
        if (!result.equals("confirmed") && !result.equals("duplicate"))
            ack(host,"message_skip",new JSONObject().put("recipient",recipient));
        pendingMessages.remove(recipient);
        return true;
    }

    String run() throws Exception {
        if (!screen.open(held!=null)) return "list_unavailable";
        if (held!=null) return verify();
        int stalled=0, missing=0;
        Set<String> traversed=new HashSet<>();
        Set<String> ambiguous=new HashSet<>();
        while (used<limit || !pendingMessages.isEmpty()) {
            ack(host,"continue",new JSONObject());
            Page page=screen.page();
            if (page==null || page.loading) {
                if (++missing>=16) return "list_unavailable";
                screen.pause(600);
                continue;
            }
            missing=0;
            ambiguous.addAll(page.ambiguous);
            if (page.empty && page.rows.isEmpty()) return pendingMessages.isEmpty()?finish("empty"):"incomplete";
            boolean growth=traversed.addAll(page.rows.keySet());
            String pending=null;
            for (Row row:page.rows.values()) {
                if (row.state.equals("following") && pendingMessages.contains(row.handle) && !ambiguous.contains(row.handle)) {pending=row.handle;break;}
            }
            if (pending!=null) {
                if (!message(pending)) return "uncertain";
                if ((used<limit || !pendingMessages.isEmpty()) && !screen.open(false)) return "list_unavailable";
                stalled=0;
                traversed.clear();
                continue;
            }
            Row chosen=null;
            for (Row row:page.rows.values()) {
                if (row.handle.equals(owner) || seen.contains(row.handle) || ambiguous.contains(row.handle)) continue;
                if (row.state.equals("follow_back")) {
                    if (row.control.clickable && used<limit) { chosen=row; break; }
                    continue;
                }
                if (row.state.equals("following") || row.state.equals("requested")) {
                    ack(host,"observe",new JSONObject().put("recipient",row.handle)
                        .put("state",row.state.equals("following")?"already":"pending_before"));
                    seen.add(row.handle);
                }
            }
            if (chosen!=null) {
                String outcome=follow(page,chosen);
                if (outcome.equals("limit")) return finish("limit");
                if (outcome.equals("uncertain") || outcome.equals("held")) return "uncertain";
                seen.add(chosen.handle);
                stalled=0;
                if (outcome.equals("confirmed") && sendMessage) {
                    if (!message(chosen.handle)) return "uncertain";
                    if ((used<limit || !pendingMessages.isEmpty()) && !screen.open(false)) return "list_unavailable";
                    traversed.clear();
                }
                continue;
            }
            if (screen.end(page)) return pendingMessages.isEmpty()?finish("end"):"incomplete";
            stalled=growth?0:stalled+1;
            if (stalled>=(threads?3:10)) return "incomplete";
            screen.advance(page);
            screen.pause(threads?1800:850);
        }
        return finish("limit");
    }

    static ScrapeUsers.Node followersControl(ScrapeUsers.Node root, String owner, boolean threads) {
        if (!ScrapeUsers.profile(root,owner,threads)) return null;
        if (threads) {
            ScrapeUsers.Node count=ScrapeUsers.unique(root,n->n.is("ProfileBioFollowerCount"));
            if (count==null) return null;
            List<ScrapeUsers.Node> controls=count.children.stream().filter(n->n.clickable).collect(Collectors.toList());
            return controls.size()==1?controls.get(0):null;
        }
        return ScrapeUsers.unique(root,n->n.clickable && n.is("row_profile_header_followers_container","profile_header_followers_stacked_familiar"));
    }

    static Page list(ScrapeUsers.Node root,String owner,boolean threads) {
        ScrapeUsers.Node list=ScrapeUsers.pane(root,"followers",threads);
        ScrapeUsers.Node region=ScrapeUsers.area(root,list,false);
        boolean typed=region!=null && region.is("ProfileFollowersSheet","FollowListScreen","follow_list_container","unified_follow_list");
        if (list==null || !followersTab(region,list,threads) || !ScrapeUsers.correctMode(root,list,"followers",threads) ||
                !ScrapeUsers.sameListOwner(typed?region:list,list,owner,threads)) return null;
        List<ScrapeUsers.Node> candidates=local(list,n->threads?n.is("FollowingGraphUserCellRow"):
            n.is("follow_list_row","follow_list_item","row_follow_list","row_user_container","row_follow_list_container","row_follow_list_user"),FollowBack::listLayout);
        Map<String,Row> rows=new LinkedHashMap<>();
        Set<String> knownClaims=new HashSet<>();
        Set<String> duplicates=new HashSet<>();
        for (ScrapeUsers.Node candidate:candidates) {
            Set<String> claims=rowClaims(candidate,threads);
            for (String claim:claims) if (!knownClaims.add(claim)) duplicates.add(claim);
            Row row=row(candidate,threads);
            if (row==null) {
                duplicates.addAll(claims);
                continue;
            }
            if (rows.putIfAbsent(row.handle,row)!=null) duplicates.add(row.handle);
        }
        duplicates.forEach(rows::remove);
        boolean empty=candidates.isEmpty() && local(list,n->n.is("empty_list","follow_list_empty","empty_state","empty_list_view"),
            FollowBack::listLayout).size()==1;
        return new Page(list,rows,duplicates,ScrapeUsers.loading(region),empty);
    }

    private static boolean followersTab(ScrapeUsers.Node region,ScrapeUsers.Node list,boolean threads) {
        List<ScrapeUsers.Node> followers=ScrapeUsers.tabs(region,list,"followers",threads);
        List<ScrapeUsers.Node> following=ScrapeUsers.tabs(region,list,"following",threads);
        return followers.size()<=1 && following.size()<=1 &&
            following.stream().noneMatch(ScrapeUsers::selected) &&
            followers.stream().allMatch(tab->ScrapeUsers.selected(tab) && !following.contains(tab));
    }

    static boolean listLayout(ScrapeUsers.Node node) {
        return !node.clickable && node.text.trim().isEmpty() && node.description.trim().isEmpty() &&
            (node.id.isEmpty() || node.is("IgLazyColumn","follow_list_recycler","recycler_view","follow_list",
                "followers_list","profile_followers_list","unified_follow_list_recycler_view","relationships_list","follow_list_content"));
    }

    private static boolean rowLayout(ScrapeUsers.Node node) {
        return !node.clickable && node.text.trim().isEmpty() && node.description.trim().isEmpty() &&
            (node.id.isEmpty() || node.is("follow_list_row_content","follow_list_user_info","follow_list_row_actions",
                "row_follow_list_user_info","user_row_content","following_graph_user_info","following_graph_user_action","BdsPeopleCellContent"));
    }

    static List<ScrapeUsers.Node> local(ScrapeUsers.Node area,Predicate<ScrapeUsers.Node> field,Predicate<ScrapeUsers.Node> wrapper) {
        List<ScrapeUsers.Node> result=new ArrayList<>();
        if (area!=null) for (ScrapeUsers.Node child:area.children) {
            if (field.test(child)) result.add(child);
            else if (wrapper.test(child)) result.addAll(local(child,field,wrapper));
        }
        return result;
    }

    static String ownHandle(ScrapeUsers.Node node) {
        if (node==null) return "";
        String name=ScrapeUsers.handle(node.text);
        String desc=ScrapeUsers.handle(node.description);
        if ((!node.text.trim().isEmpty() && name.isEmpty()) || (!node.description.trim().isEmpty() && desc.isEmpty()) ||
                (!name.isEmpty() && !desc.isEmpty() && !name.equals(desc))) return "";
        return name.isEmpty()?desc:name;
    }

    private static boolean nameRole(ScrapeUsers.Node node) {
        return node.is("follow_list_username","profile_username","account_username","user_name","username");
    }

    private static void addClaims(Set<String> claims, ScrapeUsers.Node node) {
        for (String raw:new String[]{node.text,node.description}) {
            String name=ScrapeUsers.handle(raw);
            if (!name.isEmpty()) claims.add(name);
        }
        addMentions(claims,node);
    }

    private static void addMentions(Set<String> claims,ScrapeUsers.Node node) {
        for (String raw:new String[]{node.text,node.description}) {
            java.util.regex.Matcher mentions=MENTION.matcher(raw);
            while (mentions.find()) claims.add(ScrapeUsers.handle(mentions.group(1)));
        }
    }

    private static Set<String> containerClaims(ScrapeUsers.Node row,ScrapeUsers.Node area) {
        Set<String> claims=new HashSet<>();
        addClaims(claims,row);
        if (area!=row) addClaims(claims,area);
        return claims;
    }

    private static Set<String> ownedClaims(ScrapeUsers.Node row,ScrapeUsers.Node area) {
        Set<String> claims=containerClaims(row,area);
        for (ScrapeUsers.Node visible:ScrapeUsers.navigable(area,n->!n.text.isEmpty()||!n.description.isEmpty()))
            addMentions(claims,visible);
        return claims;
    }

    private static Set<String> rowClaims(ScrapeUsers.Node row, boolean threads) {
        Set<String> claims=containerClaims(row,row);
        List<ScrapeUsers.Node> scopes=threads?local(row,n->n.is("BdsPeopleCell"),FollowBack::rowLayout):Collections.singletonList(row);
        for (ScrapeUsers.Node area:scopes) {
            claims.addAll(ownedClaims(row,area));
            List<ScrapeUsers.Node> fields=local(area,FollowBack::nameRole,FollowBack::rowLayout);
            for (ScrapeUsers.Node field:fields) addClaims(claims,field);
            if (threads) {
                boolean first=true;
                for (ScrapeUsers.Node label:local(area,n->n.is("ig_text"),FollowBack::rowLayout)) {
                    if (first || fields.isEmpty() || label.text.trim().startsWith("@") || label.description.trim().startsWith("@"))
                        addClaims(claims,label);
                    first=false;
                }
            }
        }
        return claims;
    }

    private static Row row(ScrapeUsers.Node candidate,boolean threads) {
        ScrapeUsers.Node area=candidate;
        if (threads) {
            List<ScrapeUsers.Node> cells=local(candidate,n->n.is("BdsPeopleCell"),FollowBack::rowLayout);
            if (cells.size()!=1) return null;
            area=cells.get(0);
        }
        List<ScrapeUsers.Node> typed=local(area,FollowBack::nameRole,FollowBack::rowLayout);
        List<ScrapeUsers.Node> labels=threads?local(area,n->n.is("ig_text"),FollowBack::rowLayout):Collections.emptyList();
        ScrapeUsers.Node identity=typed.isEmpty()?(labels.isEmpty()?null:labels.get(0)):typed.get(0);
        String name=ownHandle(identity);
        if (name.isEmpty() || typed.stream().anyMatch(n->!name.equals(ownHandle(n))) ||
                labels.stream().anyMatch(n->(n.text.trim().startsWith("@") || n.description.trim().startsWith("@")) && !name.equals(ownHandle(n)))) return null;
        if (ownedClaims(candidate,area).stream().anyMatch(claim->!name.equals(claim))) return null;
        boolean semanticHandle=!typed.isEmpty() || identity.text.trim().startsWith("@") || identity.description.trim().startsWith("@");
        if (!semanticHandle && labels.stream().map(FollowBack::ownHandle).anyMatch(value->!value.isEmpty()&&!name.equals(value))) return null;
        if (threads && typed.size()>0 && !labels.isEmpty() && !name.equals(ownHandle(labels.get(0)))) return null;
        List<ScrapeUsers.Node> controls=local(area,n->n.is("follow_list_row_large_follow_button",
            "follow_list_follow_button","follow_list_row_follow_button","follow_button","action_button","following_graph_follow_button","BdsButton") || n.button,FollowBack::rowLayout);
        ScrapeUsers.Node button=controls.size()==1?controls.get(0):null;
        return new Row(name,button==null?"":buttonState(button),button,candidate);
    }

    private static String buttonState(ScrapeUsers.Node node) {
        String a=state(node.text), b=state(node.description);
        if ((!node.text.trim().isEmpty() && a.isEmpty()) || (!node.description.trim().isEmpty() && b.isEmpty()) ||
            (!a.isEmpty() && !b.isEmpty() && !a.equals(b))) return "";
        return a.isEmpty()?b:a;
    }

    private static String state(String label) {
        switch(label.trim().toLowerCase(java.util.Locale.ROOT)) {
            case "follow back": case "подписаться в ответ": case "взаимная подписка": case "підписатися у відповідь":
            case "ikuti balik": case "回关": case "回關": return "follow_back";
            case "following": case "вы подписаны": case "подписки": case "підписано":
            case "mengikuti": case "已关注": case "已追蹤": return "following";
            case "requested": case "запрос отправлен": case "запрошено": case "запит надіслано":
            case "diminta": case "已请求": case "已要求": return "requested";
            default: return "";
        }
    }
}
