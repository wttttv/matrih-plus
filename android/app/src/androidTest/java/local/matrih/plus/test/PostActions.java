package local.matrih.plus.test;

import java.net.URI;
import java.util.ArrayList;
import java.util.LinkedHashMap;
import java.util.LinkedHashSet;
import java.util.List;
import java.util.Locale;
import java.util.Map;
import java.util.Set;
import java.util.function.Predicate;
import local.matrih.plus.test.SelectedComments.Node;

final class PostActions {
    static final class Choice {
        final Node node;
        final boolean done;
        Choice(Node node,boolean done) {this.node=node;this.done=done;}
    }

    static final class Editor {
        final Node field,send;
        Editor(Node field,Node send) {this.field=field;this.send=send;}

        boolean empty() {
            return (field.text.isEmpty()||field.showingHint&&field.text.equals(field.hint))&&neutralDescription();
        }

        boolean contains(String text) {
            return !field.showingHint&&field.text.equals(text)&&(neutralDescription()||field.description.equals(text));
        }

        boolean sameField(Editor other) {
            return field.identity!=null&&other!=null&&field.id.equals(other.field.id)&&field.identity.equals(other.field.identity);
        }

        private boolean neutralDescription() {
            return field.description.isEmpty()||field.description.equals(field.hint);
        }
    }

    static final class History {
        final Map<String,Node> rows;
        final Long count;
        History(Map<String,Node> rows,Long count) {this.rows=rows;this.count=count;}
        Set<String> ids() {return rows.keySet();}
    }

    final boolean threads;
    private final String code,owner;
    PostActions(boolean threads,String code,String owner) {this.threads=threads;this.code=code;this.owner=owner;}

    private static List<Node> list(Node root,Predicate<Node> match,Predicate<Node> stop) {
        return ProfileAction.local(root,match,stop);
    }

    private static Node unique(List<Node> nodes) {return ProfileAction.unique(nodes);}

    private static boolean blank(Node node) {
        return node.text.isEmpty()&&node.description.isEmpty()&&node.tap==null&&node.input==null&&node.scroll==null;
    }

    private static List<Node> own(Node root,Predicate<Node> role,Predicate<Node> layout) {
        List<Node> result=new ArrayList<>();
        own(root,role,layout,result);
        return result;
    }

    private static void own(Node root,Predicate<Node> role,Predicate<Node> layout,List<Node> result) {
        if (root==null) return;
        for (Node child:root.children) {
            if (foreign(child)) continue;
            if (role.test(child)) result.add(child);
            else if (child.id.isEmpty()&&blank(child) || layout.test(child)&&child.input==null&&child.tap==null)
                own(child,role,layout,result);
        }
    }

    private static boolean foreign(Node node) {
        String id=node.id.toLowerCase(Locale.ROOT);
        String name=(node.text+" "+node.description).toLowerCase(Locale.ROOT);
        return id.contains("recommend")||id.contains("suggested")||id.contains("quoted_post")||id.contains("quote_preview")||
            name.contains("suggested posts")||name.contains("recommended posts")||node.is("feed_carousel_preview","reposted_post_content",
                "embedded_post","attachment_preview","quoted_thread","post_recommendations","related_posts","reply_composer_context_preview");
    }

    private static boolean postField(Node node) {
        return node.is("post_shortcode","media_shortcode","permalink_shortcode","post_permalink","post_url","thread_permalink",
            "composer_post_shortcode","comment_sheet_post_shortcode","menu_post_shortcode","reply_context_post_shortcode","target_post_shortcode");
    }

    private static boolean postLayout(Node node) {
        return node.is("permalink_content","thread_permalink_content","post_permalink_content","post_content","post_header","post_identity",
            "post_metadata","media_header","permalink_header","post_permalink_header","thread_permalink_header","feed_post_header",
            "FeedPostRow","feed_post_row","permalink_post","post_action_bar","row_feed_ufi","post_actions","feed_post_ufi",
            "feed_post_ufi_action_bar","row_feed_button_container","media_ufi","reel_action_buttons","reel_metadata","reel_container");
    }

    private static boolean publicationCard(Node node) {
        return node.is("FeedPostRow","feed_post_row","permalink_post","reel_container","media_post_row","post_card");
    }

    private static boolean postScreen(Node node) {
        return node.is("PermalinkScreen","post_permalink_screen","permalink_screen","media_permalink_screen","reel_permalink_screen",
            "thread_permalink_screen","clips_permalink_screen");
    }

    private static boolean row(Node node) {
        return node.is("comment_row","row_comment","row_comment_layout","layout_comment_thread_row","top_comment_row","first_reply_row",
            "thread_reply_row","permalink_reply_row","feed_post_reply_row","top_level_comment_row");
    }

    private static boolean replyBranch(Node node) {
        return node.is("replies_container","comment_replies","thread_replies_container","linked_replies","reply_thread","nested_replies");
    }

    private static boolean commentList(Node node) {
        return node.is("comment_list","comments_recycler_view","layout_comment_thread_recycler_view","permalink_replies_list",
            "thread_replies_list","permalink_replies","top_level_comments");
    }

    private static boolean editor(Node node) {
        return node.is("new_thread_screen","comment_composer","top_level_comment_composer","layout_comment_thread_composer",
            "comment_editor","comment_reply_editor","reply_composer","comments_bottom_sheet","comment_thread_screen");
    }

    private static boolean menuPane(Node node) {
        return node.is("bottom_sheet_container","post_options_sheet","post_options_menu","post_menu","repost_menu","repost_menu_container",
            "repost_menu_sheet","post_action_sheet","threads_post_options_sheet","dialog_container");
    }

    private static boolean postBarrier(Node node) {
        return foreign(node)||row(node)||replyBranch(node)||commentList(node)||editor(node)||menuPane(node)||
            node.is("account_switcher_sheet","switch_accounts_sheet","SearchScreen","SettingsScreen","profile_screen","ProfileScreen");
    }

    private static boolean actorField(Node node) {
        return node.is("current_account_username","active_account_username");
    }

    static boolean actorVisible(Node root) {
        return !list(root,n->!foreign(n)&&actorField(n),n->foreign(n)||row(n)||replyBranch(n)).isEmpty();
    }

    boolean actorAgrees(Node root,boolean required) {
        // A contradictory explicit account marker vetoes the action even inside a menu.
        List<Node> markers=list(root,PostActions::actorField,n->false);
        return (!required||actorVisible(root))&&markers.stream().allMatch(field->owner.equals(agreed(field,ProfileAction::handle)));
    }

    static boolean blocked(Node root) {
        return !list(root,n->n.is("challenge_webview","challenge_screen","security_challenge_screen","two_factor_authentication_input",
            "login_username","login_password","media_unavailable","post_unavailable","permalink_error","private_post","restricted_post"),PostActions::foreign).isEmpty();
    }

    private static String code(Node role,String value,boolean threads) {
        if (!role.is("post_permalink","post_url","thread_permalink") && value.matches("[A-Za-z0-9_-]{1,80}")) return value;
        try {
            URI uri=URI.create(value);
            String host=uri.getHost();
            if (!"https".equalsIgnoreCase(uri.getScheme()) || host==null || uri.getRawUserInfo()!=null||uri.getPort()!=-1) return "";
            host=host.toLowerCase(Locale.ROOT);
            if (threads?!host.matches("(?:www\\.)?threads\\.(?:net|com)"):!host.matches("(?:(?:www|m)\\.)?instagram\\.com")) return "";
            if (uri.getQuery()!=null&&uri.getQuery().toLowerCase(Locale.ROOT).contains("comment")||
                uri.getFragment()!=null&&uri.getFragment().toLowerCase(Locale.ROOT).contains("comment")) return "";
            String shape=threads?"/(?:t|@[A-Za-z0-9_.]+/post)/([A-Za-z0-9_-]{1,80})/?":"/(?:p|reel|reels|tv)/([A-Za-z0-9_-]{1,80})/?";
            java.util.regex.Matcher match=java.util.regex.Pattern.compile(shape).matcher(uri.getRawPath());
            return match.matches()?match.group(1):"";
        } catch (IllegalArgumentException invalid) {return "";}
    }

    private static String agreed(Node node,java.util.function.Function<String,String> normalize) {
        String text=node.text.trim(),desc=node.description.trim();
        if (text.isEmpty()) return normalize.apply(desc);
        String value=normalize.apply(text);
        return desc.isEmpty()||value.equals(normalize.apply(desc))?value:"";
    }

    static String campaignPostCode(Node root, String expectedAuthor, boolean threads) {
        if (blocked(root)) return "";
        Node pane = unique(screens(root));
        if (pane == null) return "";
        Node card = publicationOwner(pane);
        if (card == null) return "";
        List<Node> identifiers = own(card, PostActions::postField, PostActions::postLayout);
        if (identifiers.isEmpty()) return "";
        String identity = agreed(identifiers.get(0), value -> code(identifiers.get(0), value, threads));
        if (identity.isEmpty() || !list(pane, PostActions::postField, PostActions::postBarrier).stream()
            .allMatch(field -> identity.equals(agreed(field, value -> code(field, value, threads))))) return "";
        Predicate<Node> authorRole = node -> node.is("post_author_username", "post_owner_username",
            "permalink_author_username", "thread_author_username");
        List<Node> authors = list(pane, authorRole, PostActions::postBarrier);
        if (own(card, authorRole, PostActions::postLayout).isEmpty() || authors.isEmpty() || authors.stream()
            .anyMatch(node -> !expectedAuthor.equals(agreed(node, ProfileAction::handle)))) return "";
        return identity;
    }

    static boolean campaignProfileOnly(Node root) {
        return !blocked(root) && list(root, PostActions::postScreen, PostActions::foreign).isEmpty();
    }

    static String campaignRowCode(Node row, boolean threads) {
        List<Node> fields = list(row, PostActions::postField, n -> n != row && postBarrier(n));
        if (fields.isEmpty()) return "";
        List<Node> owned = own(row, PostActions::postField, PostActions::postLayout);
        if (owned.isEmpty()) return null;
        String identity = agreed(owned.get(0), value -> code(owned.get(0), value, threads));
        return !identity.isEmpty() && fields.stream().allMatch(field -> identity.equals(agreed(field,
            value -> code(field, value, threads)))) ? identity : null;
    }

    String campaignCaption(Node root) {
        if (blocked(root)) return "";
        Node publication = post(root);
        if (publication == null) return "";
        Predicate<Node> role = node -> node.is("feed_post_text", "post_caption", "media_caption",
            "row_feed_comment_textview_layout", "thread_text", "post_body");
        List<Node> fields = own(publication, role, PostActions::postLayout);
        String text = "";
        for (Node node : fields) {
            String value = agreed(node, String::trim);
            if (value.isEmpty() || !text.isEmpty() && !text.equals(value)) return "";
            text = value;
        }
        return text;
    }

    private boolean agrees(List<Node> claims) {
        return claims.stream().allMatch(node->code.equals(agreed(node,text->code(node,text,threads))));
    }

    private static List<Node> screens(Node root) {
        return list(root,n->postScreen(n)&&!postBarrier(n),n->postBarrier(n)||postScreen(n));
    }

    private static List<Node> publicationChildren(Node scope) {
        return list(scope,n->n!=scope&&publicationCard(n),n->n!=scope&&(postBarrier(n)||publicationCard(n)));
    }

    private static Node publicationOwner(Node screen) {
        Node owner=screen;
        Node level=screen;
        while (true) {
            List<Node> cards=publicationChildren(level);
            if (cards.isEmpty()) return owner;
            Node card=unique(cards);
            if (card==null||unique(own(level,PostActions::publicationCard,PostActions::postLayout))!=card) return null;
            if (!own(card,PostActions::postField,PostActions::postLayout).isEmpty()) owner=card;
            level=card;
        }
    }

    Node post(Node root) {
        Node scope=unique(screens(root));
        if (scope==null) return null;
        Node owner=publicationOwner(scope);
        if (owner==null||own(owner,PostActions::postField,PostActions::postLayout).isEmpty()||
            !agrees(list(scope,PostActions::postField,PostActions::postBarrier))) return null;
        List<Node> authors=list(scope,n->n.is("post_author_username","post_owner_username","permalink_author_username","thread_author_username"),
            PostActions::postBarrier);
        if (!authors.isEmpty()) {
            String author=agreed(authors.get(0),ProfileAction::handle);
            if (author.isEmpty()||authors.stream().anyMatch(node->!author.equals(agreed(node,ProfileAction::handle)))) return null;
        }
        return owner;
    }

    private static boolean outsidePublication(Node root,Node node) {
        return publicationCard(root)&&root!=node&&publicationCard(node);
    }

    private static Node postControl(Node scope,Predicate<Node> role) {
        Predicate<Node> ownedRole=n->!outsidePublication(scope,n)&&!foreign(n)&&role.test(n);
        Node control=unique(list(scope,ownedRole,n->postBarrier(n)||outsidePublication(scope,n)));
        return control!=null&&unique(own(scope,ownedRole,n->postLayout(n)&&!outsidePublication(scope,n)))==control?control:null;
    }

    private boolean associated(Node root,Node pane,Predicate<Node> layout) {
        List<Node> attached=own(pane,PostActions::postField,layout);
        if (!agrees(list(pane,PostActions::postField,n->foreign(n)||row(n)||replyBranch(n)||commentList(n)))) return false;
        List<Node> visible=screens(root);
        Node visiblePost=post(root);
        if (!visible.isEmpty()&&visiblePost==null) return false;
        if (!visible.isEmpty()&&visiblePost!=null) {
            List<Node> descendants=list(visiblePost,node->node==pane,n->foreign(n)||row(n)||replyBranch(n)||nodeIsOtherPane(n,pane));
            if (!descendants.isEmpty()) return own(visiblePost,node->node==pane,n->!outsidePublication(visiblePost,n)&&
                (postLayout(n)||historyLayout(n)||editorLayout(n)||menuLayout(n)||editor(n))).size()==1;
        }
        return !attached.isEmpty()&&agrees(attached);
    }

    private static boolean nodeIsOtherPane(Node node,Node pane) {
        return node!=pane&&(row(node)||menuPane(node)||commentList(node)&&!editor(node));
    }

    private static String label(String raw) {
        return raw.replaceAll("[\\p{Z}\\s\\x85]+"," ").trim().toLowerCase(Locale.ROOT);
    }

    private static int state(String operation,String raw) {
        String text=label(raw);
        switch (operation) {
            case "like":
                if (text.matches("like|нравится|подобається|suka|赞|讚")) return 1;
                if (text.matches("unlike|liked|remove like|убрать отметку [«\"]?нравится[»\"]?|не нравится|не подобається|batal suka|取消赞|收回讚")) return 2;
                break;
            case "favorite":
                if (text.matches("save|bookmark|сохранить|зберегти|simpan|保存|收藏")) return 1;
                if (text.matches("unsave|saved|remove from saved|remove bookmark|убрать из сохран[её]нного|не сохранять|сохранено|видалити зі збереженого|hapus simpanan|取消保存|取消收藏")) return 2;
                break;
            case "repost":
                if (text.matches("repost|репост|сделать репост|поширити|posting ulang|转发|轉發")) return 1;
                if (text.matches("undo repost|remove repost|reposted|отменить репост|удалить репост|скасувати поширення|batalkan posting ulang|取消转发|取消轉發")) return 2;
                break;
            default: break;
        }
        return text.isEmpty()?0:-1;
    }

    private static int labelState(Node node,String operation,int inherent) {
        int result=inherent;
        for (Node field:list(node,n->!foreign(n),PostActions::foreign)) {
            for (String label:new String[]{field.text,field.description}) {
                int next=state(operation,label);
                if (next<0 || next>0&&result>0&&result!=next) return 0;
                if (next>0) result=next;
            }
        }
        return result;
    }

    Choice direct(Node root,String operation) {
        Node scope=post(root);
        if (scope==null||hasMenu(root)) return null;
        Predicate<Node> control=operation.equals("like")?n->n.is("feed_post_ufi_like_button","feed_post_ufi_unlike_button","row_feed_button_like",
            "row_feed_button_unlike","like_button","unlike_button","clips_like_button"):
            n->n.is("save_button","row_feed_button_save","row_feed_button_unsave","clips_save_button","unsave_button");
        // A disabled or non-clickable duplicate is still ambiguous.
        Node candidate=postControl(scope,control);
        if (candidate==null) return null;
        int fixed=candidate.is("feed_post_ufi_unlike_button","row_feed_button_unlike","unlike_button","row_feed_button_unsave","unsave_button")||candidate.selected?2:
            candidate.is("feed_post_ufi_like_button")?1:0;
        int value=labelState(candidate,operation,fixed);
        return value==0?null:new Choice(candidate,value==2);
    }

    Node openMenu(Node root,String operation) {
        Node scope=post(root);
        if (scope==null || hasMenu(root)) return null;
        Predicate<Node> role=operation.equals("repost")?n->n.is("feed_post_ufi_repost_button","feed_post_ufi_reposted_button"):
            n->n.is("media_option_button","feed_post_header_more_button","feed_post_more_options_button","post_more_options","more_options_button")||
                label(n.description).matches("more options|ещё параметры|другие параметры|ще параметри|opsi lainnya|更多选项|更多選項");
        return postControl(scope,role);
    }

    private static boolean menuLayout(Node node) {
        return node.is("menu_content","menu_items","bottom_sheet_content","bottom_sheet_options","dialog_content","post_options_list",
            "post_action_items","repost_menu_items","post_menu_header","menu_post_identity","bottom_sheet_actions","menu_item_container");
    }

    boolean hasMenu(Node root) {
        return !list(root,PostActions::menuPane,n->foreign(n)||row(n)||replyBranch(n)||commentList(n)).isEmpty();
    }

    private static boolean menuRole(Node node,String operation) {
        if (operation.equals("repost")) return node.is("repost_menu_repost_button","repost_menu_remove_repost_button","repost_menu_undo_repost_button");
        if (node.is("post_menu_save_button","post_menu_unsave_button","save_menu_item","unsave_menu_item","bottom_sheet_save_row","bottom_sheet_unsave_row"))
            return true;
        if (!node.is("post_menu_item","post_option_row","menu_item","action_sheet_item","bottom_sheet_row")) return false;
        if (state(operation,node.text)>0||state(operation,node.description)>0) return true;
        List<Node> labels=own(node,n->n.tap==null&&n.is("ig_text","menu_item_title","action_title","row_title"),PostActions::menuLayout);
        return labels.stream().anyMatch(n->state(operation,n.text)>0||state(operation,n.description)>0);
    }

    Choice menu(Node root,String operation) {
        Node pane=unique(list(root,PostActions::menuPane,n->foreign(n)||row(n)||replyBranch(n)||commentList(n)||menuPane(n)));
        if (pane==null||!associated(root,pane,PostActions::menuLayout)) return null;
        Predicate<Node> role=n->menuRole(n,operation);
        Node candidate=unique(list(pane,role,n->foreign(n)||row(n)||replyBranch(n)));
        if (candidate==null||unique(own(pane,role,PostActions::menuLayout))!=candidate) return null;
        int named=candidate.is("repost_menu_remove_repost_button","repost_menu_undo_repost_button","post_menu_unsave_button","unsave_menu_item","bottom_sheet_unsave_row")?2:
            candidate.is("repost_menu_repost_button","post_menu_save_button","save_menu_item","bottom_sheet_save_row")?1:0;
        int value=labelState(candidate,operation,named);
        return value==0?null:new Choice(candidate,value==2);
    }

    Node closeMenu(Node root) {
        Node pane=unique(list(root,PostActions::menuPane,n->foreign(n)||row(n)||commentList(n)||menuPane(n)));
        if (pane==null||!associated(root,pane,PostActions::menuLayout)) return null;
        return unique(own(pane,n->n.is("menu_close_button","close_sheet_button","close_button")||
            label(n.description).matches("close sheet|закрыть|закрити|tutup|关闭|關閉"),PostActions::menuLayout));
    }

    boolean viewing(Node root) {
        Node scope=post(root);
        return scope!=null&&(!publicationCard(scope)||publicationChildren(scope).isEmpty())&&!hasMenu(root)&&!blocked(root)&&
            list(root,n->editor(n)||commentList(n)&&n.is("comments_recycler_view","layout_comment_thread_recycler_view"),PostActions::foreign).isEmpty();
    }

    private static boolean editorLayout(Node node) {
        return node.is("composer_input_container","composer_actions","composer_controls","composer_toolbar","composer_body","comment_editor_content",
            "new_thread_screen_content","new_thread_screen_header","layout_comment_thread_input_container","layout_comment_thread_input_box",
            "reply_composer_context","reply_context_container","comment_composer_context","post_comment_context","comments_sheet_content","comments_header");
    }

    private static boolean editorControls(Node node) {
        return editorLayout(node)&&!node.is("reply_composer_context","reply_context_container","comment_composer_context","post_comment_context");
    }

    private static boolean repliesToComment(Node node) {
        return node.is("comment_reply_editor","reply_composer","replying_to_label","replying_to_banner",
            "reply_parent_comment_id","parent_comment_id","comment_parent_id","reply_to_comment_id",
            "reply_context_comment_id","in_reply_to_comment_id","replying_to_username","reply_to_comment_username",
            "comment_reply_context","reply_to_comment","reply_context_permalink") ||
            node.is("comment_editor_mode","composer_mode")&&!agreed(node,PostActions::label)
                .matches("comment|new_comment|top_level|post_comment|new_post_comment");
    }

    private static boolean commentReference(Node node) {
        return node.is("comment_id","post_comment_id","reply_id","comment_permalink","comment_url","target_comment_id",
            "reply_to_comment_id","parent_comment_id","reply_parent_comment_id");
    }

    private static boolean replyCaption(String raw) {
        return label(raw).matches("(?:replying to|in reply to|ответ пользователю|ответ для|відповідь для|membalas)[ :：–—-]+.+|(?:正在回复|正在回覆).+");
    }

    private boolean inputRole(Node node) {
        return threads?node.is("new_thread_screen_composer","post_comment_input"):
            node.is("layout_comment_thread_edittext","post_comment_input","comment_input");
    }

    private boolean sendRole(Node node) {
        return threads?node.is("new_thread_screen_post_button","post_comment_send_button"):
            node.is("layout_comment_thread_post_button_icon","layout_comment_thread_post_button","post_comment_send_button");
    }

    Node openComments(Node root) {
        Node scope=post(root);
        if (scope==null||hasMenu(root)) return null;
        Predicate<Node> role=n->threads?n.is("feed_post_ufi_reply_button","post_comment_button"):
            n.is("row_feed_button_comment","comment_button","post_comment_button","clips_comment_button");
        return postControl(scope,role);
    }

    Editor composer(Node root) {
        if (!list(root,PostActions::repliesToComment,n->row(n)||replyBranch(n)||foreign(n)||commentList(n)).isEmpty()) return null;
        Node pane=unique(list(root,n->editor(n)&&!list(n,this::inputRole,PostActions::row).isEmpty(),
            n->foreign(n)||row(n)||commentList(n)||replyBranch(n)||editor(n)));
        if (pane==null||!associated(root,pane,PostActions::editorLayout)) return null;
        // IDs and mode markers are typed metadata, including those attached to a control.
        if (!list(pane,n->commentReference(n)||repliesToComment(n)||row(n)||replyBranch(n),PostActions::commentList).isEmpty()) return null;
        Predicate<Node> outsideEditorText=n->foreign(n)||row(n)||replyBranch(n)||commentList(n)||inputRole(n)||sendRole(n);
        if (!list(pane,n->!outsideEditorText.test(n)&&(replyCaption(n.text)||replyCaption(n.description)),
            outsideEditorText).isEmpty()) return null;
        Node input=unique(list(pane,this::inputRole,n->foreign(n)||row(n)||replyBranch(n)||commentList(n)));
        List<Node> sends=list(pane,this::sendRole,n->foreign(n)||row(n)||replyBranch(n)||commentList(n));
        if (sends.size()>1) return null;
        Node send=unique(sends);
        if (input==null||input.input==null||unique(own(pane,this::inputRole,PostActions::editorControls))!=input||
            send!=null&&unique(own(pane,this::sendRole,PostActions::editorControls))!=send) return null;
        return new Editor(input,send);
    }

    private static boolean rowIdentityLayout(Node node) {
        return node.is("comment_header","comment_identity","comment_metadata","thread_reply_header","comment_row_content","thread_reply_content");
    }

    private static boolean rowBodyLayout(Node node) {
        return node.is("comment_body_container","comment_content_container","row_feed_comment_textview",
            "thread_reply_content","comment_row_content","comment_description");
    }

    private static String identifier(String value) {return value.matches("[A-Za-z0-9_-]{1,80}")?value:"";}

    private static String rowValue(Node row,Predicate<Node> role,Predicate<Node> layout,java.util.function.Function<String,String> normalize) {
        List<Node> owned=own(row,role,layout);
        List<Node> claims=list(row,role,n->foreign(n)||replyBranch(n)||n!=row&&row(n)||
            n.is("comment_actions","comment_action_bar","quote_preview"));
        if (owned.isEmpty()||claims.isEmpty()) return "";
        String value=agreed(owned.get(0),normalize);
        return !value.isEmpty()&&claims.stream().allMatch(field->value.equals(agreed(field,normalize)))?value:"";
    }

    private static boolean historyLayout(Node n) {
        return n.is("comments_pane","comment_sheet_content","comments_container","post_comments_panel","permalink_content","thread_permalink_content",
            "comment_list_items","top_level_comment_items","comment_list_section","thread_reply_items","comment_list_item","comment_count_header","comments_header");
    }

    History history(Node root) {
        Map<String,Node> items=new LinkedHashMap<>();
        Node pane=unique(list(root,PostActions::commentList,n->foreign(n)||row(n)||replyBranch(n)||commentList(n)));
        if (pane==null||!associated(root,pane,PostActions::historyLayout)) return new History(items,null);
        List<Node> visible=list(pane,PostActions::row,n->foreign(n)||replyBranch(n)||row(n));
        List<Node> owners=own(pane,PostActions::row,PostActions::historyLayout);
        boolean complete=owners.size()==visible.size();
        for (Node row:owners) {
            if (!list(row,PostActions::repliesToComment,n->foreign(n)||replyBranch(n)).isEmpty()||
                !agrees(list(row,PostActions::postField,n->foreign(n)||replyBranch(n)))) {complete=false;continue;}
            String id=rowValue(row,n->n.is("comment_id","reply_id","post_comment_id"),PostActions::rowIdentityLayout,PostActions::identifier);
            if (id.isEmpty()||items.putIfAbsent(id,row)!=null) complete=false;
        }
        Predicate<Node> countRole=n->n.is("comment_top_level_count","top_level_comment_count","post_comment_count","comments_count");
        Node count=unique(list(pane,countRole,n->row(n)||replyBranch(n)||foreign(n)));
        String amount=count==null||unique(own(pane,countRole,PostActions::historyLayout))!=count?"":
            agreed(count,text->text.matches("[0-9]{1,10}")?text:"");
        if (items.size()>160) return new History(new LinkedHashMap<>(),null);
        return new History(items,complete&&!amount.isEmpty()&&Long.parseLong(amount)==items.size()?Long.valueOf(amount):null);
    }

    String newComment(Node root,Set<String> baseline,Long count,String expected) {
        if (count==null || count!=baseline.size()) return null;
        History observed=history(root);
        if (observed.count==null||observed.count!=count+1||!observed.ids().containsAll(baseline)) return null;
        Set<String> added=new LinkedHashSet<>(observed.ids());
        added.removeAll(baseline);
        if (added.size()!=1) return null;
        String subject=added.iterator().next();
        Node row=observed.rows.get(subject);
        String author=rowValue(row,n->n.is("comment_author_username","comment_username","row_comment_username","reply_author_username"),
            PostActions::rowIdentityLayout,ProfileAction::handle);
        String text=rowValue(row,n->n.is("comment_body","comment_content","row_comment_text","reply_text")&&n.tap==null,
            PostActions::rowBodyLayout,String::trim);
        if (!owner.equals(author)||!expected.trim().equals(text)||!published(row)) return null;
        return subject;
    }

    private static boolean published(Node row) {
        Predicate<Node> outsideRow=n->foreign(n)||replyBranch(n)||n!=row&&row(n);
        List<Node> statuses=list(row,n->!outsideRow.test(n)&&n.is("comment_publish_status","comment_status","comment_delivery_status","ig_posting_status",
            "comment_send_error","comment_post_error","comment_publish_error","comment_pending"),outsideRow);
        if (statuses.stream().anyMatch(node->node.is("comment_send_error","comment_post_error","comment_publish_error","comment_pending")||
            !positivePublication(agreed(node,PostActions::label)))) return false;

        // Typed delivery fields belong to the row even when visually grouped with the body.
        // Untyped text inside the body is user content and cannot be a delivery status.
        Predicate<Node> outsideCaption=n->outsideRow.test(n)||n.is("comment_body","comment_body_container",
            "comment_content","comment_content_container","row_comment_text","reply_text");
        if (!list(row,n->!outsideCaption.test(n)&&(negativePublication(n.text)||negativePublication(n.description)),
            outsideCaption).isEmpty()) return false;

        List<Node> statusAreas=list(row,n->n.is("comment_status_container","comment_publish_status_container","comment_delivery_status_container"),outsideRow);
        for (Node area:statusAreas) {
            if (!list(area,n->!outsideCaption.test(n)&&(!statusCaption(n.text)||!statusCaption(n.description)),outsideCaption).isEmpty()) return false;
        }
        return true;
    }

    private static boolean statusCaption(String raw) {
        String text=label(raw);
        return text.isEmpty()||positivePublication(text);
    }

    private static boolean positivePublication(String text) {
        return text.matches("sent|posted|published|опубликовано|отправлено|опубліковано|terkirim|已发布|已發佈");
    }

    private static boolean negativePublication(String raw) {
        return label(raw).matches("(?:failed|(?:(?:couldn['’]t|could not|failed to|unable to|can['’]t) (?:post|send|publish))|not posted|not sent|"+
            "pending|posting|sending|не удалось опубликовать|не удалось отправить|не отправлено|публикация|отправка|"+
            "не вдалося опублікувати|не вдалося надіслати|gagal mengirim|gagal memposting|发布失败|發佈失敗|发送失败|傳送失敗)"+
            "(?:(?: this)? comment)?(?:[.,!…:;](?: .*)?)?");
    }
}
