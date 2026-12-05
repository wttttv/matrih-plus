package local.matrih.plus.test;

import java.net.URI;
import java.util.ArrayList;
import java.util.HashSet;
import java.util.List;
import java.util.Set;
import java.util.function.Predicate;
import java.util.regex.Pattern;

final class SelectedComments {
    private static final Pattern ID = Pattern.compile("[A-Za-z0-9_-]{1,80}");

    static final class StaleScreen extends RuntimeException {}
    interface Tap { boolean click(); }
    interface Input { boolean set(String value); }
    interface Screen {
        Node root() throws Exception;
        void pause(long millis);
        boolean scroll(Node list);
    }
    interface Journal {
        default void selected(String post,String comment) throws Exception {}
        String permit(String post, String comment, String operation) throws Exception;
        void result(String permit, String outcome) throws Exception;
        void note(String code) throws Exception;
    }
    static final class Node {
        final String id, text, description, hint;
        final int rowIndex, collectionRows;
        final Tap tap, scroll;
        final Input input;
        final List<Node> children;
        final boolean selected, showingHint;
        final Object identity;

        Node(String id, String text, String description, int rowIndex, Tap tap, Tap scroll, Input input, List<Node> children) {
            this(id,text,description,rowIndex,tap,scroll,input,children,false);
        }

        Node(String id, String text, String description, int rowIndex, Tap tap, Tap scroll, Input input, List<Node> children, boolean selected) {
            this(id,text,description,rowIndex,tap,scroll,input,children,selected,"",false,null,-1);
        }

        Node(String id, String text, String description, int rowIndex, Tap tap, Tap scroll, Input input, List<Node> children,
             boolean selected, String hint, boolean showingHint, Object identity, int collectionRows) {
            int separator = id.indexOf(":id/");
            this.id = separator < 0 ? id : id.substring(separator + 4);
            this.text = text;
            this.description = description;
            this.rowIndex = rowIndex;
            this.collectionRows = collectionRows;
            this.tap = tap;
            this.scroll = scroll;
            this.input = input;
            this.children = children;
            this.selected = selected;
            this.hint = hint;
            this.showingHint = showingHint;
            this.identity = identity;
        }
        boolean is(String... names) {
            for (String name : names) if (id.equals(name)) return true;
            return false;
        }
    }
    private static final class Target {
        final Node row;
        final String id;
        Target(Node row, String id) { this.row = row; this.id = id; }
    }
    private final boolean threads;
    private final Screen screen;
    private final Journal journal;
    private final String post, requested, preparedOwner;

    SelectedComments(boolean threads, Screen screen, Journal journal, String post, String requested, String owner) {
        this.threads = threads;
        this.screen = screen;
        this.journal = journal;
        this.post = post;
        this.requested = requested;
        this.preparedOwner = owner;
    }

    String run(boolean like, String answer) throws Exception {
        Target target = locate();
        if (target == null) {
            journal.note("no_target");
            return "skipped";
        }
        journal.selected(post,target.id);
        boolean skipped = false;
        if (like) {
            String outcome = like(target.id);
            if (outcome.equals("uncertain")) return outcome;
            skipped = outcome.equals("skipped") || outcome.equals("not_tapped");
            if (threads && skipped) {
                if (answer!=null) journal.note("reply_skipped_after_like");
                return "skipped";
            }
        }
        if (answer != null) {
            String outcome = reply(target.id, answer);
            if (outcome.equals("uncertain")) return outcome;
            skipped |= outcome.equals("skipped") || outcome.equals("not_tapped");
        }
        return skipped ? "skipped" : "complete";
    }

    private static List<Node> find(Node root, Predicate<Node> match, Predicate<Node> barrier) {
        List<Node> found = new ArrayList<>();
        collect(root, match, barrier, found);
        return found;
    }

    private static void collect(Node node, Predicate<Node> match, Predicate<Node> barrier, List<Node> result) {
        if (node == null) return;
        if (match.test(node)) result.add(node);
        if (!barrier.test(node)) for (Node child : node.children) collect(child, match, barrier, result);
    }

    private static Node unique(List<Node> nodes) { return nodes.size() == 1 ? nodes.get(0) : null; }

    private boolean row(Node n) {
        return threads
            ? n.is("comment_row", "thread_reply_row", "permalink_reply_row", "feed_post_reply_row", "first_reply_row")
            : n.is("comment_row", "row_comment", "row_comment_layout", "layout_comment_thread_row", "top_comment_row");
    }

    private boolean replies(Node n) {
        return n.is("replies_container", "comment_replies", "thread_replies_container", "linked_replies");
    }

    private boolean context(Node n) {
        return n.is("reply_composer_context", "new_thread_screen_reply_context", "comment_reply_context");
    }

    private boolean list(Node n) {
        return threads
            ? n.is("permalink_replies_list", "thread_replies_list", "permalink_replies")
            : n.is("comment_list", "comments_recycler_view", "layout_comment_thread_recycler_view");
    }

    private List<Node> fields(Node area, Predicate<Node> match, Predicate<Node> wrapper) {
        List<Node> result=new ArrayList<>();
        if (area!=null) for (Node child : area.children) {
            if (match.test(child)) result.add(child);
            else if (wrapper.test(child)) result.addAll(fields(child,match,wrapper));
        }
        return result;
    }

    private List<Node> own(Node area, Predicate<Node> match) {
        return fields(area,match,n -> n.is("comment_header","comment_identity","comment_metadata",
            "comment_body_container","comment_content_container","row_feed_comment_textview",
            "thread_reply_content","reply_identity","reply_context_identity","reply_metadata",
            "thread_reply_header","comment_row_content","comment_description"));
    }

    private List<Node> actions(Node area, Predicate<Node> match) {
        return fields(area,match,n -> n.is("comment_actions","comment_action_bar","row_comment_action_bar",
            "row_feed_comment_textview","feed_post_ufi","feed_post_ufi_action_bar","comment_row_actions","comment_row_content"));
    }

    private boolean knownHost(String host) {
        if (host == null) return false;
        host = host.toLowerCase(java.util.Locale.ROOT);
        return threads ? host.equals("threads.net") || host.equals("www.threads.net") ||
            host.equals("threads.com") || host.equals("www.threads.com")
            : host.equals("instagram.com") || host.equals("www.instagram.com") || host.equals("m.instagram.com");
    }

    private String identityValue(Node field, boolean comment) {
        String text=field.text.trim(), description=field.description.trim();
        if (text.isEmpty()) return parseIdentity(field,description,comment);
        String visible=parseIdentity(field,text,comment);
        if (!description.isEmpty() && !visible.equals(parseIdentity(field,description,comment))) return "";
        return visible;
    }

    private String parseIdentity(Node field, String value, boolean comment) {
        if (ID.matcher(value).matches() && !field.is("post_permalink", "comment_permalink", "reply_context_permalink"))
            return value;
        try {
            URI uri = URI.create(value);
            if (!"https".equalsIgnoreCase(uri.getScheme()) || !knownHost(uri.getHost()) || uri.getRawUserInfo()!=null || uri.getPort()!=-1)
                return "";
            String[] path = uri.getRawPath().split("/");
            int index;
            if (threads && path.length >= 4 && path[1].matches("@[A-Za-z0-9_.]+") && path[2].equals("post")) index=3;
            else if (path.length>=3 && (threads ? path[1].equals("t") : path[1].matches("p|reel|reels|tv"))) index=2;
            else return "";
            String code=path[index];
            if (!ID.matcher(code).matches()) return "";
            if (!comment) return code;
            if (!post.equals(code)) return "";
            String result="";
            if (path.length>index+1) {
                if (path.length!=index+3 || !path[index+1].matches("comments?") || !ID.matcher(path[index+2]).matches()) return "";
                result=path[index+2];
            }
            String query=uri.getRawQuery();
            if (query!=null) for (String param : query.split("&")) {
                int split=param.indexOf('=');
                if (split>0 && param.substring(0,split).toLowerCase(java.util.Locale.ROOT).matches("comment|comment_id|commentid")) {
                    String key=param.substring(split+1);
                    if (!ID.matcher(key).matches() || !result.isEmpty() && !result.equals(key)) return "";
                    result=key;
                }
            }
            String fragment=uri.getFragment();
            if (fragment!=null && fragment.toLowerCase(java.util.Locale.ROOT).startsWith("comment")) {
                String[] values=fragment.split("[=:/-]",2);
                if (values.length!=2 || !values[0].toLowerCase(java.util.Locale.ROOT).matches("comment|comment_id|commentid") ||
                    !ID.matcher(values[1]).matches() || (!result.isEmpty() && !result.equals(values[1]))) return "";
                result=values[1];
            }
            return result;
        } catch (IllegalArgumentException invalid) { return ""; }
    }

    private String identity(List<Node> fields, boolean comment) {
        String agreed = "";
        for (Node field : fields) {
            String value = identityValue(field, comment);
            if (value.isEmpty() || !agreed.isEmpty() && !value.equals(agreed)) return "";
            agreed = value;
        }
        return agreed;
    }

    private boolean postField(Node n) {
        return n.is("post_shortcode", "media_shortcode", "post_permalink", "permalink_shortcode", "reply_context_post_shortcode");
    }

    private boolean commentField(Node n) {
        return n.is("comment_id", "comment_permalink", "reply_id", "reply_context_comment_id", "reply_context_permalink");
    }

    private boolean postScope(Node n) {
        return n.is("post_permalink_screen", "permalink_screen", "media_permalink_screen", "reel_permalink_screen",
            "thread_permalink_screen", "comment_thread_screen", "comments_bottom_sheet");
    }

    private List<Node> scopedPostFields(Node scope) {
        return fields(scope,this::postField,n -> n.is("permalink_header","post_header","post_identity",
            "post_metadata","permalink_metadata","media_header","comment_sheet_header","post_permalink_header",
            "thread_permalink_header","comments_header"));
    }

    private Node postArea(Node root, boolean withList) {
        List<Node> scopes=find(root,n -> postScope(n) || list(n), n -> row(n) || replies(n) || context(n));
        Node area=null;
        for (Node scope : scopes) {
            if (!post.equals(identity(scopedPostFields(scope),false))) continue;
            Node list=commentList(scope);
            if (withList && list==null) continue;
            if (area!=null) {
                // A physically nested post/list may report the same identity. A distinct list is ambiguous.
                if (list==null || commentList(area)!=list) return null;
                continue;
            }
            area=scope;
        }
        return area;
    }

    private List<Node> comments(Node root) {
        return fields(root,this::row,n -> n.is("comment_list_items","thread_reply_items","comment_list_section",
            "comment_list_item","comment_group","replies_group","thread_reply_group"));
    }

    private List<Node> linkedAreas(Node comment) {
        return fields(comment,this::replies,n -> n.is("comment_content_container","comment_row_content",
            "thread_reply_content","replies_section"));
    }

    private List<Node> exactRows(Node container) {
        List<Node> rows=comments(container);
        List<Node> all=new ArrayList<>(rows);
        for (Node row : rows) for (Node replies : linkedAreas(row)) all.addAll(exactRows(replies));
        return all;
    }

    private Node commentList(Node root) {
        if (root!=null && list(root)) return root;
        return unique(fields(root,this::list,n -> n.is("comments_pane","comment_sheet_content",
            "comments_container","post_comments_panel","permalink_content","thread_permalink_content")));
    }

    private boolean ambiguous(Node root, String id) {
        return find(root, this::row, n -> false).stream()
            .filter(node -> own(node,this::commentField).stream().anyMatch(field ->
                id.equals(parseIdentity(field,field.text.trim(),true)) ||
                id.equals(parseIdentity(field,field.description.trim(),true))))
            .count() != 1;
    }

    private Target target(Node root, String fixed) {
        if (!accountAgrees(root)) return null;
        Node area=postArea(root,true);
        if (area==null) return null;
        Node container=commentList(area);
        if (container==null) return null;
        List<Node> containerPost=scopedPostFields(container);
        if (!containerPost.isEmpty() && !post.equals(identity(containerPost,false))) return null;
        List<Node> displayed = fixed == null ? comments(container) : exactRows(container);
        Node row = unique(displayed.stream().filter(n -> fixed != null
            ? fixed.equals(identity(own(n, this::commentField), true))
            : n.rowIndex == 0 || n.is("top_comment_row", "first_reply_row")).collect(java.util.stream.Collectors.toList()));
        if (row == null) return null;
        List<Node> rowPost=own(row,this::postField);
        if (!rowPost.isEmpty() && !post.equals(identity(rowPost,false))) return null;
        String id = identity(own(row, this::commentField), true);
        return id.isEmpty() || ambiguous(root,id) ? null : new Target(row, id);
    }

    private Target locate() throws Exception {
        boolean opened = false;
        int scrolls = 0;
        for (int attempt = 0; attempt < 15; attempt++) {
            Node root = screen.root();
            Target target = target(root, requested);
            if (target != null) return target;
            Node area=postArea(root,false);
            if (area!=null) {
                Node list=commentList(area);
                if (!threads && !opened && list == null) {
                    Node open = unique(fields(area,n -> n.tap!=null && n.is("row_feed_button_comment","comment_button"),
                        n -> n.is("post_actions","feed_post_ufi","feed_post_ufi_action_bar","post_action_bar","permalink_content")));
                    if (open!=null) {
                        opened = true;
                        navigate(open);
                    }
                }
                if (requested!=null && list!=null && scrolls < 4 && attempt>3 && attempt % 2 == 0) {
                    scrolls++;
                    if (!screen.scroll(list)) break;
                }
            }
            screen.pause(400);
        }
        return null;
    }

    private boolean navigate(Node button) {
        try { return button.tap.click(); }
        catch (StaleScreen changed) { return false; }
    }

    private int likeLabel(String raw) {
        String label=raw.trim();
        if (label.matches("(?iu)Unlike|Убрать отметку.*|Не нравится")) return 2;
        if (label.matches("(?iu)Like|Нравится|Поставить отметку.*")) return 1;
        return 0;
    }

    private int likeState(Node button) {
        int text=likeLabel(button.text), description=likeLabel(button.description);
        if (text!=0 && description!=0 && text!=description) return 0;
        int visible=text==0 ? description : text;
        if (!threads) {
            return button.is("row_feed_comment_textview_like_button","row_comment_like_button") ? visible : 0;
        }
        int id=button.is("feed_post_ufi_like_button") ? 1 : button.is("feed_post_ufi_unlike_button") ? 2 : 0;
        return visible==0 || visible==id ? id : 0;
    }

    private Node likeButton(Target target, boolean liked) {
        if (target == null) return null;
        return unique(actions(target.row,n -> n.tap!=null && likeState(n)==(liked?2:1)));
    }

    private String like(String id) throws Exception {
        Node root = screen.root();
        Target target = target(root,id);
        if (likeButton(target,true)!=null && likeButton(target,false)==null) {
            journal.note("already_liked");
            return "complete";
        }
        if (likeButton(target,false)==null || likeButton(target,true)!=null) {
            journal.note("no_like");
            return "skipped";
        }
        String permit = journal.permit(post,id,"like");
        if (permit.equals("duplicate")) { journal.note("duplicate"); return "complete"; }
        Target fresh = target(screen.root(),id);
        Node button = likeButton(fresh,false);
        if (button == null || likeButton(fresh,true)!=null) {
            journal.result(permit,"not_tapped");
            return "not_tapped";
        }
        boolean tapped;
        try { tapped=button.tap.click(); }
        catch (StaleScreen changed) {
            journal.result(permit,"not_tapped");
            return "not_tapped";
        }
        if (tapped) for (int check=0; check<8; check++) {
            screen.pause(350);
            Target visible=target(screen.root(),id);
            if (likeButton(visible,true)!=null && likeButton(visible,false)==null) {
                journal.result(permit,"confirmed");
                return "complete";
            }
        }
        journal.result(permit,"uncertain");
        return "uncertain";
    }

    private Node replyButton(Target target) {
        if (target == null) return null;
        return unique(actions(target.row,n -> n.tap!=null && (threads
            ? n.is("feed_post_ufi_reply_button")
            : n.is("row_comment_reply_button", "reply_action_button", "row_feed_comment_reply", "comment_reply_button"))));
    }

    private Node editorScope(Node root) {
        return unique(find(root, n -> n.is("reply_composer", "new_thread_screen", "comment_reply_editor",
            "comments_bottom_sheet", "layout_comment_thread_composer"), n -> row(n) || replies(n)).stream()
            .filter(n -> !find(n,this::context, field -> row(field) || replies(field)).isEmpty() && composer(n)!=null)
            .collect(java.util.stream.Collectors.toList()));
    }

    private boolean provesComposer(Node root, String id) {
        if (!accountAgrees(root)) return false;
        Node scope=editorScope(root);
        if (scope==null) return false;
        Node actual = unique(fields(scope,this::context,this::editorWrapper));
        if (actual==null || !id.equals(identity(own(actual,this::commentField),true))) return false;
        List<Node> postFields=own(actual,this::postField);
        // Both the foreground post and an explicit composer post identifier must agree when present.
        if (!postFields.isEmpty() && !post.equals(identity(postFields,false))) return false;
        List<Node> visibleAreas=find(root,this::postScope,n -> postScope(n) || row(n) || replies(n) || context(n));
        if (visibleAreas.size()==1) {
            List<Node> associated=scopedPostFields(visibleAreas.get(0));
            if (!associated.isEmpty() && !post.equals(identity(associated,false))) return false;
        }
        List<Node> screens=find(root,this::postScope,n -> row(n) || replies(n) || context(n));
        List<Node> enclosingFields=new ArrayList<>();
        for (Node area : screens) {
            if (find(area,n -> n==scope,n -> row(n) || replies(n) || context(n)).contains(scope)) {
                enclosingFields.addAll(scopedPostFields(area));
            }
        }
        return (postFields.size()>0 || enclosingFields.size()>0) &&
            (enclosingFields.isEmpty() || post.equals(identity(enclosingFields,false)));
    }

    private boolean editorWrapper(Node n) {
        return n.is("composer_input_container","composer_actions","reply_editor_content","composer_controls",
            "comment_editor_content","new_thread_screen_content","layout_comment_thread_input_container",
            "layout_comment_thread_input_box","reply_context_container","composer_toolbar","composer_body");
    }

    private boolean editorField(Node n) {
        return threads ? n.is("new_thread_screen_composer") : n.is("layout_comment_thread_edittext");
    }

    private Node composer(Node root) {
        return unique(fields(root,n -> n.input!=null && editorField(n),this::editorWrapper));
    }

    private boolean composerCleared(Node root) {
        List<Node> fields=find(root,n -> !context(n) && editorField(n),n -> row(n) || replies(n) || context(n));
        return fields.isEmpty() || (fields.size()==1 && fields.get(0).text.isEmpty());
    }

    private Node sendButton(Node root) {
        return unique(fields(root,n -> n.tap!=null && (threads
            ? n.is("new_thread_screen_post_button") : n.is("layout_comment_thread_post_button_icon", "layout_comment_thread_post_button")),
            this::editorWrapper));
    }

    private String author(Node row) {
        Node value=unique(own(row,n -> n.is("comment_author_username", "reply_author_username", "comment_username", "row_comment_username")));
        return value==null ? "" : handle(value);
    }

    private String body(Node row) {
        Node value=unique(fields(row,n -> n.tap==null && n.is("comment_body","comment_content","reply_text","row_comment_text","ig_text") &&
            (!n.text.trim().isEmpty() || !n.description.trim().isEmpty()),
            n -> n.is("comment_body_container","comment_content_container","thread_reply_content",
                "comment_row_content","row_feed_comment_textview","comment_description")));
        if (value==null) return "";
        String text=value.text.trim(), description=value.description.trim();
        return text.isEmpty() ? description : description.isEmpty() || text.equals(description) ? text : "";
    }

    private List<Node> accountFields(Node root) {
        return find(root,n -> n.is("current_account_username", "composer_account_username", "reply_composer_account"),
            n -> row(n) || replies(n));
    }

    private String handleValue(String raw) {
        String value=raw.trim().replaceFirst("^@","");
        return value.matches("[A-Za-z0-9_.]{1,30}") ? value.toLowerCase(java.util.Locale.ROOT) : "";
    }

    private String handle(Node field) {
        String text=handleValue(field.text), description=handleValue(field.description);
        if (field.text.trim().isEmpty()) return description;
        return field.description.trim().isEmpty() || text.equals(description) ? text : "";
    }

    private boolean accountAgrees(Node root) {
        List<Node> owners=accountFields(root);
        if (owners.isEmpty()) return true;
        String expected=preparedOwner.isEmpty() ? handle(owners.get(0)) : preparedOwner;
        return !expected.isEmpty() && owners.stream().allMatch(n -> expected.equals(handle(n)));
    }

    private String ownAccount(Node root) {
        List<Node> owners=accountFields(root);
        if (owners.isEmpty()) return preparedOwner;
        String named=handle(owners.get(0));
        return owners.stream().allMatch(n -> named.equals(handle(n))) ? named : "";
    }

    private static final class ReplyEvidence {
        final Set<String> all, matching;
        final boolean complete;
        ReplyEvidence(Set<String> all, Set<String> matching, boolean complete) {
            this.all=all;
            this.matching=matching;
            this.complete=complete;
        }
    }

    private ReplyEvidence outgoing(Node root, String id, String account, String answer) {
        Target parent=target(root,id);
        if (parent==null || account.isEmpty()) return null;
        List<Node> containers=linkedAreas(parent.row);
        Node count=unique(own(parent.row,n -> n.is("comment_reply_count","thread_reply_count","reply_count")));
        Set<String> all=new HashSet<>(), matching=new HashSet<>();
        boolean complete=containers.size()<=1 && count!=null;
        if (containers.size()==1) for (Node child : comments(containers.get(0))) {
            List<Node> postFields=own(child,this::postField);
            List<Node> parentFields=own(child,n -> n.is("parent_comment_id","reply_parent_comment_id","in_reply_to_comment_id"));
            String childId=identity(own(child,this::commentField),true);
            if (childId.isEmpty() || !all.add(childId) ||
                (!postFields.isEmpty() && !post.equals(identity(postFields,false))) ||
                (!parentFields.isEmpty() && !id.equals(identity(parentFields,true)))) complete=false;
            if (!childId.isEmpty() && account.equals(author(child)) && answer.trim().equals(body(child))) matching.add(childId);
        }
        if (complete) {
            String total=(count.text.isEmpty()?count.description:count.text).trim();
            complete=total.equals(String.valueOf(all.size())) &&
                (count.description.isEmpty() || count.text.isEmpty() || count.description.trim().equals(total));
        }
        return new ReplyEvidence(all,matching,complete);
    }

    private static boolean consistent(ReplyEvidence before, ReplyEvidence current) {
        return current==null || !before.complete || !current.complete || before.all.equals(current.all);
    }

    private static boolean newReply(ReplyEvidence before, ReplyEvidence after) {
        return before.complete && after!=null && after.complete && after.all.containsAll(before.all) &&
            after.matching.stream().anyMatch(id -> !before.all.contains(id));
    }

    private String reply(String id, String answer) throws Exception {
        Node root=screen.root();
        String account=ownAccount(root);
        ReplyEvidence previous=outgoing(root,id,account,answer);
        Node button=replyButton(target(root,id));
        if (previous==null || button==null || !navigate(button)) { journal.note("no_reply"); return "skipped"; }
        Node editor=null;
        for (int check=0; check<10; check++) {
            screen.pause(250);
            root=screen.root();
            if (provesComposer(root,id) && (editor=composer(editorScope(root)))!=null) break;
        }
        if (editor==null || !editor.text.isEmpty() || !editor.input.set(answer)) {
            journal.note("no_reply");
            return "skipped";
        }
        root=screen.root();
        Node scope=editorScope(root);
        editor=composer(scope);
        if (!provesComposer(root,id) || editor==null || !answer.equals(editor.text) || sendButton(scope)==null) {
            journal.note("no_reply");
            return "skipped";
        }
        String visibleOwner=ownAccount(root);
        if ((!visibleOwner.isEmpty() && !visibleOwner.equals(account)) ||
            !consistent(previous,outgoing(root,id,account,answer))) {
            journal.note("no_reply");
            return "skipped";
        }
        String permit=journal.permit(post,id,"reply");
        if (permit.equals("duplicate")) { journal.note("duplicate"); return "complete"; }
        Node fresh=screen.root();
        scope=editorScope(fresh);
        editor=composer(scope);
        button=sendButton(scope);
        visibleOwner=ownAccount(fresh);
        if (!provesComposer(fresh,id) || editor==null || !answer.equals(editor.text) || button==null ||
            (!visibleOwner.isEmpty() && !account.equals(visibleOwner)) ||
            !consistent(previous,outgoing(fresh,id,account,answer))) {
            journal.result(permit,"not_tapped");
            return "not_tapped";
        }
        boolean tapped;
        try { tapped=button.tap.click(); }
        catch (StaleScreen changed) {
            journal.result(permit,"not_tapped");
            return "not_tapped";
        }
        if (tapped && previous.complete) for (int check=0; check<8; check++) {
            screen.pause(400);
            root=screen.root();
            if (composerCleared(root) && newReply(previous,outgoing(root,id,account,answer))) {
                journal.result(permit,"confirmed");
                return "complete";
            }
        }
        journal.result(permit,"uncertain");
        return "uncertain";
    }
}
