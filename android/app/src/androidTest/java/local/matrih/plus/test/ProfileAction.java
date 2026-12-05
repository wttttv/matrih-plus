package local.matrih.plus.test;

import java.util.ArrayList;
import java.util.LinkedHashSet;
import java.util.List;
import java.util.Locale;
import java.util.Set;
import java.util.function.Predicate;

import local.matrih.plus.test.SelectedComments.Node;

final class ProfileAction {
    enum State { FOLLOW, FOLLOWING, REQUESTED }

    static final class Profile {
        final Node scope, control;
        final String handle;
        final State state;

        Profile(Node scope, Node control, String handle, State state) {
            this.scope=scope; this.control=control; this.handle=handle; this.state=state;
        }
    }

    private static boolean foreign(Node node) {
        String id=node.id.toLowerCase(Locale.ROOT);
        return id.contains("recommend") || id.contains("suggested") || id.contains("related_profiles") ||
            node.is("BdsPeopleCell", "post_card", "feed_item", "profile_posts", "profile_timeline",
                "profile_tabs_content", "following_list", "followers_list", "search_results_list");
    }

    static List<Node> local(Node root, Predicate<Node> match, Predicate<Node> stop) {
        List<Node> found=new ArrayList<>();
        collect(root,match,stop,found);
        return found;
    }

    private static void collect(Node node, Predicate<Node> match, Predicate<Node> stop, List<Node> found) {
        if (node==null) return;
        if (match.test(node)) found.add(node);
        if (stop.test(node)) return;
        for (Node child:node.children) collect(child,match,stop,found);
    }

    static Node unique(List<Node> nodes) {return nodes.size()==1?nodes.get(0):null;}

    static String handle(String raw) {return ScrapeUsers.handle(raw);}

    private static boolean unwanted(Node node) {
        String label=(node.text+" "+node.description).toLowerCase(Locale.ROOT);
        return foreign(node) || label.contains("suggested profiles") ||
            label.contains("suggested accounts") || label.contains("recommended profiles") ||
            node.is("PostsSearchResults","PostSearchResults","search_posts_results","other_profile_card");
    }

    private static boolean profileArea(Node node, boolean threads) {
        return threads?node.is("ProfileScreen","profile_screen"):node.is("profile_screen","profile_root","ProfileScreen");
    }

    static boolean dialog(Node node) {
        return node.is("dialog_container","profile_unfollow_dialog","unfollow_confirmation_dialog","unfollow_bottom_sheet",
            "igds_dialog","bottom_sheet_dialog");
    }

    private static Set<String> fields(List<Node> nodes) {
        Set<String> names=new LinkedHashSet<>();
        for (Node node:nodes) {
            for (String field:new String[]{node.text,node.description}) {
                String clean=field.trim();
                if (clean.isEmpty()) continue;
                names.add(handle(clean));
            }
        }
        return names;
    }

    private static String name(List<Node> sources, Predicate<Node> stop) {
        Set<String> values=new LinkedHashSet<>();
        for (Node source:sources) {
            if (source.is("Username")) {
                values.addAll(fields(local(source, n->n==source || n.is("ig_text","profile_screen_username"), stop)));
            } else {
                values.addAll(fields(java.util.Collections.singletonList(source)));
                if (source.is("action_bar_title")) values.addAll(fields(local(source,n->n.is("action_bar_title_text","ig_text"),stop)));
            }
        }
        return values.size()==1?values.iterator().next():"";
    }

    private static boolean emptyLayout(Node node) {
        return node.text.isEmpty() && node.description.isEmpty() && node.tap==null && node.input==null && node.scroll==null;
    }

    private static boolean headerLayout(Node node) {
        return emptyLayout(node) && (node.id.isEmpty() || node.is("profile_header","row_profile_header","profile_header_container",
            "profile_header_controls","profile_header_action_buttons","profile_header_buttons","profile_header_identity",
            "profile_header_info","profile_header_content","profile_header_main","profile_info","profile_header_actions",
            "profile_header_button_container","profile_actions","profile_bio","ProfileBio","ProfileHeader","ProfileActions",
            "ProfileDetails","ProfileScreenHeader","ProfileScreenContent","profile_content","profile_header_description",
            "action_bar","action_bar_container","action_bar_title_container","action_bar_title_layout","profile_header_layout"));
    }

    private static List<Node> owned(Node root, Predicate<Node> role, Predicate<Node> layout) {
        List<Node> nodes=new ArrayList<>();
        if (root==null) return nodes;
        if (role.test(root)) nodes.add(root);
        for (Node node:root.children) walkOwned(node,role,layout,nodes);
        return nodes;
    }

    private static void walkOwned(Node node, Predicate<Node> role, Predicate<Node> layout, List<Node> nodes) {
        if (role.test(node)) nodes.add(node);
        else if (layout.test(node)) for (Node child:node.children) walkOwned(child,role,layout,nodes);
    }

    static boolean actorAgrees(Node root,String expected,boolean required) {
        List<Node> markers=local(root,n->n.is("current_account_username","active_account_username"),
            n->unwanted(n)||dialog(n));
        Set<String> names=fields(markers);
        return markers.isEmpty()?!required:names.size()==1 && names.contains(expected);
    }

    static boolean actorVisible(Node root) {
        return !local(root,n->n.is("current_account_username","active_account_username"),n->unwanted(n)||dialog(n)).isEmpty();
    }

    private static boolean relationshipControl(Node node, boolean threads) {
        return threads?node.is("profile_screen_follow_button"):node.is("profile_header_follow_button",
            "row_profile_header_follow_button","profile_header_following_button","profile_header_follow_following_button",
            "profile_screen_follow_button","profile_follow_button");
    }

    private static State label(String value) {
        String label=value.trim().toLowerCase(Locale.ROOT);
        if (label.matches("follow|follow back|подписаться|подписаться в ответ|стежити|підписатися|ikuti|关注|回关|追蹤")) return State.FOLLOW;
        if (label.matches("following|подписки|вы подписаны|подписан|подписана|підписки|mengikuti|已关注|已追蹤")) return State.FOLLOWING;
        if (label.matches("requested|request sent|запрошено|запрос отправлен|запит надіслано|diminta|已请求|已送出邀請")) return State.REQUESTED;
        return null;
    }

    private static State state(Node control) {
        State found=null;
        for (Node part:local(control,n->true,ProfileAction::unwanted)) {
            for (String text:new String[]{part.text,part.description}) {
                if (text.trim().isEmpty()) continue;
                State next=label(text);
                if (next==null || found!=null && found!=next) return null;
                found=next;
            }
        }
        return found;
    }

    static Profile profile(Node root,boolean threads) {
        Predicate<Node> boundary=n->unwanted(n)||dialog(n)||n.is("SearchScreen","SearchResultsScreen","search_screen",
            "search_results_container","account_switcher_sheet","switch_accounts_sheet","SettingsScreen","settings_screen");
        List<Node> panes=local(root,n->profileArea(n,threads) && !boundary.test(n),boundary);
        Node scope=unique(panes);
        if (!threads && panes.isEmpty()) scope=unique(local(root,n->n.is("profile_header","row_profile_header")&&!boundary.test(n),boundary));
        if (scope==null) return null;
        Predicate<Node> nameRole=n->threads?n.is("Username","profile_screen_username","profile_header_username"):
            n.is("action_bar_title","profile_header_username","profile_username");
        Predicate<Node> identity=n->nameRole.test(n)&&!boundary.test(n);
        String handle=name(owned(scope,identity,ProfileAction::headerLayout),boundary);
        if (handle.isEmpty() || !handle.equals(name(local(scope,identity,boundary),boundary))) return null;
        Predicate<Node> button=n->relationshipControl(n,threads)&&!boundary.test(n);
        Node control=unique(local(scope,button,boundary));
        if (control!=null && unique(owned(scope,button,ProfileAction::headerLayout))!=control) control=null;
        return new Profile(scope,control,handle,control==null?null:state(control));
    }

    static Node messageButton(Profile profile) {
        Predicate<Node> role = node -> node.is("profile_header_message_button", "row_profile_header_message_button",
            "profile_header_message_container", "profile_header_direct_message_button");
        Node control = unique(owned(profile.scope, role, ProfileAction::headerLayout));
        if (control == null || control != unique(local(profile.scope, role, ProfileAction::unwanted))) return null;
        String text = control.text.trim(), description = control.description.trim();
        String label = "(?iu)message|сообщение|повідомлення|kirim pesan|发消息|發訊息";
        return (!text.isEmpty() || !description.isEmpty()) && (text.isEmpty() || text.matches(label))
            && (description.isEmpty() || description.matches(label)) ? control : null;
    }

    private static final String UNFOLLOW = "unfollow| Unfollow |Visitation |batal mengikuti| ⁇ | ⁇ | ⁇";
    private static final String UNSPECIFIED_ACCOUNT = "this account|this profile|this person|them|this user|this account|This account";
    private static final java.util.regex.Pattern UNFOLLOW_REFERENCE = java.util.regex.Pattern.compile(
        "(?<![\\p{L}\\p{N}_@.])(?:unfollow(?:ing|ed)?|отписаться(?: от)?|відписатися(?: від)?|batal mengikuti)(?= |[.,:?!;：。？！]|$)|取消关注|取消追蹤");
    private static final java.util.regex.Pattern CONFIRMATION_PROMPT = java.util.regex.Pattern.compile(
        "^(?:(?:(?:(?:confirm|do you want to|are you sure you want to|you are about to|you're about to|"
            + "you’re about to|about to|this will|this action will|really) )?unfollow|отписаться(?: от)?|"
            + "відписатися(?: від)?|batal mengikuti)(?= |[:：]|$)|取消关注|取消追蹤)");
    private static final java.util.regex.Pattern SENTENCE_END = java.util.regex.Pattern.compile("[。？！]|[.!?](?= |$)");

    private static String normalizedCaption(String value) {
        return value.replaceAll("[\\p{Z}\\s\\x85]+", " ").trim().toLowerCase(Locale.ROOT);
    }

    private static boolean unfollowLabel(String raw) {return normalizedCaption(raw).matches(UNFOLLOW);}

    private static boolean neutralCaption(String value) {
        return unfollowLabel(value) || value.matches("dialog|confirm unfollow|unfollow confirmation|are you sure|диалог|подтверждение отписки");
    }

    private static boolean neutralExplanation(String sentence) {
        return sentence.matches("(?:you are about to |do you want to |are you sure you want to )?unfollow (?:"+UNSPECIFIED_ACCOUNT+")") ||
            sentence.matches("(?:you can|you will be able to) (?:always )?follow (?:this account|this profile|this person|them) again(?: at any time)?") ||
            sentence.matches("(?:вы сможете|ви зможете) (?:снова подписаться|знову підписатися) (?:на этот аккаунт|на цей акаунт)(?: в любое время| у будь-який час)?");
    }

    private static String unquote(String argument) {
        if (argument.length()>=2 && (argument.startsWith("“")&&argument.endsWith("”") ||
            argument.startsWith("«")&&argument.endsWith("»") || argument.startsWith("\"")&&argument.endsWith("\"") ||
            argument.startsWith("'")&&argument.endsWith("'") || argument.startsWith("‘")&&argument.endsWith("’")))
            return argument.substring(1,argument.length()-1).trim();
        return argument;
    }

    // Only a prospective prompt can establish the target. An operation reference
    // with another modality may veto the tap but cannot authorize it.
    private static String targetInUnfollowStatement(String sentence) {
        java.util.regex.Matcher verb=CONFIRMATION_PROMPT.matcher(sentence);
        if (!verb.find()) return UNFOLLOW_REFERENCE.matcher(sentence).find()?"":null;
        String argument=unquote(sentence.substring(verb.end()).trim().replaceFirst("^[:：] *", ""));
        return argument.matches(UNSPECIFIED_ACCOUNT)?null:handle(argument);
    }

    static boolean hasDialog(Node root) {
        return !local(root,ProfileAction::dialog,ProfileAction::unwanted).isEmpty();
    }

    private static boolean formalTitle(Node node) {
        return node.is("dialog_title","alert_title","unfollow_dialog_title","title");
    }

    private static boolean dialogTargetField(Node node) {
        return node.is("unfollow_target_username","dialog_profile_username","dialog_target_username");
    }

    private static boolean outsideDialogCaption(Node node) {
        return unwanted(node) || dialogTargetField(node) || node.is("primary_button","auxiliary_button","unfollow_button",
            "confirm_unfollow_button","unfollow_confirmation_button","dialog_buttons","dialog_actions","dialog_body","dialog_description",
            "dialog_close_button","close_button","dismiss_button","cancel_button");
    }

    private static void collectDialogCaptions(Node parent,boolean insideHeading,List<Node> captions) {
        for (Node child:parent.children) {
            if (outsideDialogCaption(child)) continue;
            boolean heading=insideHeading || formalTitle(child)||child.is("dialog_header","alert_header","unfollow_dialog_header");
            boolean caption=heading||child.is("ig_text","dialog_content","unfollow_dialog_content","bottom_sheet_content")||child.id.isEmpty();
            if (caption && (!child.text.isEmpty() || !child.description.isEmpty())) captions.add(child);
            if (heading || caption && child.tap==null && child.input==null && child.scroll==null)
                collectDialogCaptions(child,heading,captions);
        }
    }

    static Node confirmation(Node root, Profile profile, String target) {
        List<Node> dialogs=local(root,ProfileAction::dialog,ProfileAction::unwanted);
        Node pane=unique(dialogs);
        if (pane==null || profile==null || !profile.handle.equals(target)) return null;
        List<Node> targetFields=owned(pane,ProfileAction::dialogTargetField,ProfileAction::dialogLayout);
        List<Node> captions=new ArrayList<>();
        captions.add(pane);
        collectDialogCaptions(pane,false,captions);
        // Unclassified text can invalidate the dialog, but only its own labeled
        // fields can establish the target. Explicit body and controls are separate.
        Set<Node> potentialCaptions=new LinkedHashSet<>(local(pane,n->!outsideDialogCaption(n),ProfileAction::outsideDialogCaption));
        List<Node> fields=local(pane,n->!unwanted(n),ProfileAction::unwanted);
        Set<Node> explanations=new LinkedHashSet<>();
        for (Node body:local(pane,n->n.is("dialog_body","dialog_description"),ProfileAction::unwanted))
            explanations.addAll(local(body,n->!unwanted(n),ProfileAction::unwanted));
        boolean owned=false;
        for (Node field:fields) {
            if (dialogTargetField(field)) {
                Set<String> names=fields(local(field,n->!unwanted(n),ProfileAction::unwanted));
                if (names.size()!=1 || !names.contains(target)) return null;
                owned|=targetFields.contains(field);
            }
            for (String text:new String[]{field.text,field.description}) {
                if (target.equals(handle(text))) continue;
                java.util.regex.Matcher mention=java.util.regex.Pattern.compile("@[a-zA-Z0-9_.]+").matcher(text);
                while (mention.find()) if (!target.equals(handle(mention.group()))) return null;
                for (String part:SENTENCE_END.split(normalizedCaption(text))) {
                    String sentence=part.trim();
                    if (sentence.isEmpty() || neutralCaption(sentence) || target.equals(handle(sentence))) continue;
                    String named=targetInUnfollowStatement(sentence);
                    if (named!=null) {
                        if (!target.equals(named)) return null;
                        owned|=captions.contains(field);
                    } else if ((formalTitle(field)||potentialCaptions.contains(field)||explanations.contains(field)) &&
                        !neutralExplanation(sentence)) {
                        return null;
                    }
                }
            }
        }
        if (!owned) return null;
        Predicate<Node> buttonRole=n->n.is("primary_button","unfollow_button","confirm_unfollow_button","unfollow_confirmation_button");
        Node button=unique(local(pane,buttonRole,ProfileAction::unwanted));
        if (button==null || button.tap==null || unique(owned(pane,buttonRole,ProfileAction::dialogLayout))!=button) return null;
        boolean label=false;
        for (Node field:local(button,n->!unwanted(n),ProfileAction::unwanted)) {
            for (String text:new String[]{field.text,field.description}) {
                if (text.trim().isEmpty()) continue;
                if (!unfollowLabel(text)) return null;
                label=true;
            }
        }
        return label?button:null;
    }

    private static boolean dialogLayout(Node node) {
        return emptyLayout(node) && (node.id.isEmpty() || node.is("dialog_content","dialog_button_bar","dialog_buttons","button_container",
            "dialog_header","dialog_body","bottom_sheet_content","unfollow_dialog_content","dialog_actions"));
    }

    private static boolean searchArea(Node node) {
        return node.is("SearchScreen","SearchResultsScreen","SearchTypeaheadScreen","SearchLandingScreen","search_screen",
            "search_results_container","search_root","search_fragment_container","search_layout");
    }

    private static Node searchArea(Node root,Node input) {
        List<Node> areas=local(root,n->searchArea(n)&&!local(n,field->field==input,ProfileAction::unwanted).isEmpty(),ProfileAction::unwanted);
        return areas.isEmpty()?null:areas.get(0);
    }

    static Node searchInput(Node root,boolean threads) {
        Node field=unique(local(root,n->threads?n.is("BdsSearchBarInput"):
            n.is("action_bar_search_edit_text"),ProfileAction::unwanted));
        return field!=null && searchArea(root,field)!=null?field:null;
    }

    static boolean searchAnswered(Node root,Node input,String target) {
        if (input==null || !target.equals(handle(input.text))) return false;
        Node area=searchArea(root,input);
        if (area==null || !local(area,n->n.is("search_results_loading","loading_spinner"),ProfileAction::unwanted).isEmpty()) return false;
        List<Node> markers=local(area,n->n.is("search_results_query","result_query","accounts_search_query"),ProfileAction::unwanted);
        if (!markers.isEmpty()) return fields(markers).equals(java.util.Collections.singleton(target));
        return !local(area,n->n.is("BdsPeopleCell","search_people_empty","search_accounts_empty"),
            n->!n.is("BdsPeopleCell","search_results_list") && unwanted(n)).isEmpty();
    }

    static Node searchRow(Node root,Node input,String target,boolean threads) {
        if (input==null || !target.equals(handle(input.text)) ||
            !input.description.trim().isEmpty() && !target.equals(handle(input.description)) &&
                !input.description.trim().matches("(?iu)search|поиск|пошук|cari|搜索")) return null;
        Node area=searchArea(root,input);
        if (area==null || !local(area,n->n.is("search_results_loading","loading_spinner"),ProfileAction::unwanted).isEmpty()) return null;
        for (Node query:local(area,n->n.is("search_results_query","result_query","accounts_search_query"),ProfileAction::unwanted)) {
            if (!fields(java.util.Collections.singletonList(query)).equals(java.util.Collections.singleton(target))) return null;
        }
        List<Node> candidates=new ArrayList<>();
        Predicate<Node> barrier=n->!n.is("BdsPeopleCell","search_results_list") && unwanted(n);
        Predicate<Node> rowRole=n->threads?n.is("BdsPeopleCell"):n.is("row_search_user_username");
        for (Node row:local(area,rowRole,barrier)) {
            if (threads) {
                List<Node> direct=new ArrayList<>();
                for (Node child:row.children) if (child.is("ig_text")) direct.add(child);
                if (direct.isEmpty()) continue;
                Set<String> first=fields(java.util.Collections.singletonList(direct.get(0)));
                Set<String> explicit=fields(local(row,n->n.is("user_name","username","user_handle","profile_username") ||
                    n.is("ig_text") && (n.text.trim().startsWith("@")||n.description.trim().startsWith("@")), n->n!=row&&barrier.test(n)));
                explicit.addAll(fields(java.util.Collections.singletonList(row)));
                if (first.contains(target) || explicit.contains(target)) {
                    if (first.size()!=1 || !first.contains(target) || !explicit.isEmpty() && !explicit.equals(first)) return null;
                    candidates.add(row.tap!=null?row:direct.get(0));
                }
            } else {
                Set<String> names=fields(java.util.Collections.singletonList(row));
                if (names.contains(target)) {
                    if (names.size()!=1) return null;
                    Node container=unique(local(area,n->n.is("row_search_user","search_account_result_row") &&
                        local(n,field->field==row,barrier).size()==1,barrier));
                    if (container!=null && !fields(local(container,rowRole,barrier)).equals(names)) return null;
                    candidates.add(row.tap==null&&container!=null?container:row);
                }
            }
        }
        Node candidate=unique(candidates);
        return candidate!=null && candidate.tap!=null?candidate:null;
    }
}
