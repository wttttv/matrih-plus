package local.matrih.plus.test;

import java.util.ArrayList;
import java.util.HashSet;
import java.util.List;
import java.util.Locale;
import java.util.Set;
import java.util.function.Predicate;
import local.matrih.plus.test.SelectedComments.Node;
import local.matrih.plus.test.SelectedComments.StaleScreen;

final class ThreadsDirectMessage {
    interface Screen {
        Node root() throws Exception;
        void pause(long millis);
        boolean back();
    }

    interface Journal {
        String permit(String owner,String recipient) throws Exception;
        default String permitWithProof(String owner,String recipient,String dialog,Set<String> ids,String payload) throws Exception {
            return permit(owner,recipient);
        }
        void result(String permit,String outcome) throws Exception;
    }

    private static final String SEARCH_ROW="messaging_search_result_row_";
    private final Screen screen;
    private final Journal journal;
    private final String owner, recipient, message;
    private final boolean instagram, requireProof;
    private String selectedDialog;
    private boolean senderWasVisible;

    ThreadsDirectMessage(Screen screen,Journal journal,String owner,String recipient,String message) {
        this(screen,journal,owner,recipient,message,false,false);
    }

    ThreadsDirectMessage(Screen screen,Journal journal,String owner,String recipient,String message,boolean instagram,boolean requireProof) {
        this.screen=screen;
        this.journal=journal;
        this.owner=owner;
        this.recipient=recipient;
        this.message=message;
        this.instagram=instagram;
        this.requireProof=requireProof;
    }

    String run() throws Exception {
        String opening=instagram?readOpened():openConversation();
        if (opening!=null) return opening;
        if (requireProof && selectedDialog.isEmpty()) return "dialog_mismatch";
        Node root;
        Node dialog=null, editor=null;
        for (int attempt=0;attempt<20;attempt++) {
            root=screen.root();
            if (!accountAgrees(root)) return "owner_mismatch";
            dialog=conversation(root);
            if (!sameConversation(dialog)) return "dialog_mismatch";
            editor=editor(dialog);
            if (editor!=null && editor.input!=null) break;
            screen.pause(400);
        }
        if (editor==null || editor.input==null) return "composer_unavailable";
        if (!editor.text.isEmpty()) return "existing_draft";
        History before=history(dialog);
        if (requireProof && !before.complete) return "history_unavailable";
        if (!editor.input.set(message)) return "composer_unavailable";
        Node ready=null;
        for (int read=0;read<13;read++) {
            root=screen.root();
            ready=conversation(root);
            if (accountAgrees(root) && sameConversation(ready) && entered(ready) && send(ready)!=null) break;
            ready=null;
            screen.pause(350);
        }
        if (ready==null) return abandonDraft("composer_unavailable");
        if (!sameHistory(before,history(ready))) return abandonDraft("dialog_mismatch");
        String permit=journal.permitWithProof(owner,recipient,selectedDialog,before.all,message);
        if (permit.equals("already_sent") || permit.equals("held") || permit.equals("not_tapped") || permit.equals("duplicate")) return abandonDraft(permit);
        if (!permit.matches("[a-f0-9-]{36}")) throw new IllegalArgumentException("Incorrect clearance of delivery");
        root=screen.root();
        Node fresh=conversation(root);
        Node button=send(fresh);
        if (!accountAgrees(root) || !sameConversation(fresh) || !entered(fresh) || button==null ||
            !sameHistory(before,history(fresh))) return abandonDraft(finish(permit,"not_tapped"));
        try {
            if (!button.tap.click()) return finish(permit,"uncertain");
        } catch (StaleScreen changed) {
            return abandonDraft(finish(permit,"not_tapped"));
        }
        // A cleared draft is insufficient: require a new outgoing ID in this verified conversation.
        screen.pause(1000);
        for (int read=0;read<8;read++) {
            root=screen.root();
            Node after=conversation(root);
            Node field=editor(after);
            String afterId=conversationId(after);
            if (accountAgrees(root) && provesRecipient(after) && afterId!=null &&
                (selectedDialog.isEmpty() || selectedDialog.equals(afterId)) && field!=null && field.text.isEmpty() &&
                delivered(before,history(after))) return finish(permit,"confirmed");
            screen.pause(400);
        }
        return finish(permit,"uncertain");
    }

    private String readOpened() throws Exception {
        for (int i=0;i<20;i++) {
            Node root=screen.root();
            if (!accountAgrees(root)) return "owner_mismatch";
            Node dialog=conversation(root);
            String id=conversationId(dialog);
            if (id!=null && provesRecipient(dialog)) { selectedDialog=id; return null; }
            screen.pause(400);
        }
        return "dialog_mismatch";
    }

    String verify(String expected, Set<String> known) throws Exception {
        if (expected.isEmpty()) return "uncertain";
        String opened=instagram?readOpened():openConversation();
        if (opened!=null || !expected.equals(selectedDialog)) return "uncertain";
        History before=new History();
        before.all.addAll(known);
        before.complete=true;
        for (int i=0;i<8;i++) {
            Node root=screen.root();
            Node dialog=conversation(root);
            if (!accountAgrees(root) || !sameConversation(dialog)) return "uncertain";
            if (delivered(before,history(dialog))) return "confirmed";
            screen.pause(400);
        }
        return "uncertain";
    }

    private boolean sameHistory(History original, History fresh) {
        return requireProof ? original.complete && fresh.complete && original.all.equals(fresh.all) : consistent(original,fresh);
    }

    private String abandonDraft(String outcome) {
        // A fresh snapshot must still prove our dialog and the exact text we just staged.
        // Preserved user drafts are never staged and never pass through this method.
        try {
            Node root=screen.root();
            Node dialog=conversation(root);
            if (accountAgrees(root) && sameConversation(dialog) && entered(dialog)) editor(dialog).input.set("");
        } catch (Exception ignored) {
            // The known outcome remains valid if the editor changed before cleanup.
        }
        return outcome;
    }

    private String finish(String permit,String outcome) throws Exception {
        journal.result(permit,outcome);
        return outcome;
    }

    private String openConversation() throws Exception {
        Node area=null;
        boolean tabClicked=false;
        int backs=0;
        for (int attempt=0;attempt<25;attempt++) {
            Node root=screen.root();
            if (!accountAgrees(root)) return "owner_mismatch";
            area=inbox(root);
            if (area!=null) break;
            if (!tabClicked) {
                Node tab=unique(find(root,n->n.tap!=null && n.is("barcelona_tab_messaging")));
                if (navigate(tab)) {
                    tabClicked=true;
                    screen.pause(2000);
                    continue;
                }
                // Recover from an already open dialog before waiting for the tab.
                if (backs<3 && attempt%3==0 && screen.back()) backs++;
            }
            screen.pause(400);
        }
        if (area==null) return "inbox_unavailable";
        Node compose=null;
        for (int attempt=0;attempt<15;attempt++) {
            Node root=screen.root();
            if (!accountAgrees(root)) return "owner_mismatch";
            area=inbox(root);
            compose=unique(fields(area,n->n.tap!=null && n.is("messaging_create_chat_icon"),ThreadsDirectMessage::inboxWrapper));
            if (compose!=null) break;
            screen.pause(400);
        }
        if (!navigate(compose)) return "search_unavailable";
        screen.pause(2000);
        Node field=null;
        for (int attempt=0;attempt<15;attempt++) {
            Node root=screen.root();
            if (!accountAgrees(root)) return "owner_mismatch";
            field=searchEditor(search(root));
            if (field!=null && field.input!=null) break;
            screen.pause(400);
        }
        if (field==null || field.input==null || (!field.text.isEmpty() && !recipient.equals(field.text)) ||
            !field.input.set(recipient)) return "search_unavailable";
        for (int attempt=0;attempt<8;attempt++) {
            screen.pause(2000);
            Node root=screen.root();
            if (!accountAgrees(root)) return "owner_mismatch";
            Node scope=search(root);
            Node query=searchEditor(scope);
            if (query==null || !recipient.equals(query.text) ||
                !find(scope,n->n.is("messaging_search_loading","messaging_search_progress")).isEmpty()) continue;
            List<Node> rows=fields(scope,n->n.id.startsWith(SEARCH_ROW),ThreadsDirectMessage::searchWrapper);
            List<Node> matches=new ArrayList<>();
            for (Node row : rows) if (recipient.equals(handle(row.id.substring(SEARCH_ROW.length())))) matches.add(row);
            Node match=unique(matches);
            if (match==null || !searchIdentity(match)) continue;
            String expectedId=declaredId(match,n->n.is("messaging_search_result_content","messaging_search_result_profile","messaging_recipient_identity"));
            if (expectedId==null) continue;
            Node action=match.tap!=null ? match : unique(fields(match,n->n.tap!=null && n.is("messaging_search_result_select","messaging_recipient_select"),
                n->n.is("messaging_search_result_content","messaging_search_result_actions")));
            if (!navigate(action)) return "recipient_not_found";
            screen.pause(2000);
            for (int read=0;read<8;read++) {
                root=screen.root();
                if (!accountAgrees(root)) return "owner_mismatch";
                Node actual=conversation(root);
                String actualId=conversationId(actual);
                if (provesRecipient(actual) && actualId!=null && (expectedId.isEmpty() || expectedId.equals(actualId))) {
                    selectedDialog=actualId;
                    return null;
                }
                screen.pause(400);
            }
            return "dialog_mismatch";
        }
        return "recipient_not_found";
    }

    private boolean navigate(Node node) {
        if (node==null || node.tap==null) return false;
        try { return node.tap.click(); }
        catch (StaleScreen changed) { return false; }
    }

    private static List<Node> find(Node area,Predicate<Node> matches) {
        List<Node> output=new ArrayList<>();
        if (area!=null) {
            if (matches.test(area)) output.add(area);
            for (Node child : area.children) output.addAll(find(child,matches));
        }
        return output;
    }

    private static List<Node> fields(Node area,Predicate<Node> matches,Predicate<Node> wrappers) {
        List<Node> output=new ArrayList<>();
        if (area!=null) for (Node child : area.children) {
            if (matches.test(child)) output.add(child);
            else if (wrappers.test(child)) output.addAll(fields(child,matches,wrappers));
        }
        return output;
    }

    private static Node unique(List<Node> nodes) {return nodes.size()==1 ? nodes.get(0) : null;}

    private static boolean inboxWrapper(Node node) {
        return node.is("messaging_inbox_content","messaging_inbox_toolbar","messaging_top_bar","messaging_inbox_header");
    }

    private Node inbox(Node root) {
        if (root==null || conversation(root)!=null || search(root)!=null) return null;
        List<Node> scopes=find(root,n->n.is("messaging_inbox_screen","messaging_inbox"));
        if (!scopes.isEmpty()) return unique(scopes);
        List<Node> controls=fields(root,n->n.is("messaging_create_chat_icon"),ThreadsDirectMessage::inboxWrapper);
        return controls.size()==1 ? root : null;
    }

    private static boolean searchWrapper(Node node) {
        return node.is("messaging_create_chat_content","messaging_create_chat_toolbar","messaging_search_results",
            "messaging_search_results_list","messaging_create_chat_results","IgLazyColumn","messaging_search_result_group");
    }

    private Node search(Node root) {
        if (root==null) return null;
        List<Node> scopes=find(root,n->n.is("messaging_create_chat_screen","messaging_new_chat_screen","messaging_search_screen"));
        if (!scopes.isEmpty()) return unique(scopes);
        return fields(root,n->n.is("messaging_create_chat_search_bar"),ThreadsDirectMessage::searchWrapper).size()==1 ? root : null;
    }

    private Node searchEditor(Node scope) {
        Node bar=unique(fields(scope,n->n.is("messaging_create_chat_search_bar"),ThreadsDirectMessage::searchWrapper));
        if (bar==null) return null;
        List<Node> edits=find(bar,n->n.input!=null);
        return unique(edits);
    }

    private boolean searchIdentity(Node row) {
        List<Node> claims=fields(row,n->n.is("messaging_search_result_username","messaging_recipient_username","username"),
            n->n.is("messaging_search_result_content","messaging_search_result_profile","messaging_recipient_identity"));
        return claims.stream().allMatch(node->recipient.equals(handleField(node)));
    }

    private static boolean dialogWrapper(Node node) {
        return node.is("messaging_thread_content","messaging_conversation_content","messaging_thread_top_bar",
            "messaging_thread_body","messaging_composer","messaging_composer_container","messaging_message_composer",
            "messaging_thread_composer","messaging_message_actions","messaging_message_input_container",
            "direct_thread_content","direct_thread_body","direct_thread_top_bar","direct_thread_composer");
    }

    private Node conversation(Node root) {
        if (root==null) return null;
        if (requireProof && !find(root,ThreadsDirectMessage::groupRole).isEmpty()) return null;
        List<Node> scopes=find(root,n->instagram?n.is("direct_thread_screen","direct_thread_container","direct_thread_root"):
            n.is("messaging_thread_screen","thread_view_screen","messaging_conversation_screen","messaging_direct_thread"));
        if (!scopes.isEmpty()) return unique(scopes);
        return header(root)!=null && editor(root)!=null ? root : null;
    }

    private boolean sameConversation(Node dialog) {
        return provesRecipient(dialog) && selectedDialog.equals(conversationId(dialog));
    }

    private String conversationId(Node dialog) {
        return declaredId(dialog,n->n.is("messaging_thread_content","messaging_conversation_content",
            "messaging_thread_top_bar","thread_view_header","messaging_thread_header","messaging_conversation_header",
            "messaging_compose_recipients","messaging_thread_identity","direct_thread_content","direct_thread_top_bar",
            "direct_thread_header","direct_thread_action_bar","action_bar_title_container"));
    }

    private String declaredId(Node scope,Predicate<Node> wrappers) {
        if (scope==null) return null;
        return provedId(scope,ThreadsDirectMessage::threadIdRole,wrappers);
    }

    private String provedId(Node scope,Predicate<Node> role,Predicate<Node> wrappers) {
        String own=agreedId(ownEvidence(scope,role,wrappers));
        // Out-of-scope declarations can expose a conflict, but cannot supply an ID.
        if (!requireProof || (own!=null && own.equals(agreedId(find(scope,role))))) return own;
        return null;
    }

    private static String agreedId(List<Node> declarations) {
        String id="";
        for (Node node : declarations) {
            String value=agreed(node);
            if (!value.matches("[A-Za-z0-9_:-]{1,128}") || (!id.isEmpty() && !id.equals(value))) return null;
            id=value;
        }
        return id;
    }

    private static boolean threadIdRole(Node node) {
        return node.is("messaging_thread_id","messaging_conversation_id","direct_thread_id","direct_conversation_id");
    }

    private List<Node> evidence(Node scope, Predicate<Node> field, Predicate<Node> wrappers) {
        return requireProof ? find(scope,field) : fields(scope,field,wrappers);
    }

    private List<Node> ownEvidence(Node scope,Predicate<Node> field,Predicate<Node> wrappers) {
        return fields(scope,field,n->wrappers.test(n) || requireProof && n.id.isEmpty() && n.text.isEmpty()
            && n.description.isEmpty() && n.tap==null && n.scroll==null && n.input==null);
    }

    private Node header(Node dialog) {
        return unique(fields(dialog,n->instagram?n.is("direct_thread_header","direct_thread_action_bar","action_bar_title_container"):
            n.is("thread_view_header","messaging_thread_header","messaging_conversation_header","messaging_compose_recipients"),
            n->n.is("messaging_thread_content","messaging_conversation_content","messaging_thread_top_bar","direct_thread_content","direct_thread_top_bar")));
    }

    private boolean provesRecipient(Node dialog) {
        Node header=header(dialog);
        if (header==null || !find(requireProof?dialog:header,ThreadsDirectMessage::groupRole).isEmpty())
            return false;
        List<Node> people=fields(header,n->n.is("BdsPeopleCell","messaging_recipient_chip"),
            n->n.is("messaging_thread_identity","messaging_thread_participants","messaging_recipients"));
        if (people.size()>1) return false;
        List<Node> claims=fields(header,ThreadsDirectMessage::recipientField,ThreadsDirectMessage::identityWrapper);
        if (claims.isEmpty() && people.size()==1) {
            claims=fields(people.get(0),n->n.is("ig_text") && (n.text.trim().startsWith("@") || n.description.trim().startsWith("@")),
                n->n.is("people_cell_content","messaging_thread_identity"));
        }
        if (claims.isEmpty() || claims.stream().anyMatch(node->!recipient.equals(handleField(node)))) return false;
        if (requireProof && find(dialog,n->recipientField(n) && !n.is("username")).stream()
                .anyMatch(node->!recipient.equals(handleField(node)))) return false;
        Node composer=composerScope(dialog);
        if (composer==null) return false;
        if (requireProof && find(dialog,n->n==header || n==composer && n!=dialog || n.is("direct_thread_participants","direct_thread_identity","direct_participants",
                "messaging_thread_participants","messaging_thread_identity","messaging_recipients","thread_view_participants")).stream()
                .flatMap(scope->find(scope,n->recipientField(n) || n.is("ig_text") && markedHandle(n)).stream())
                .anyMatch(node->!recipient.equals(handleField(node)))) return false;
        if (requireProof && fields(dialog,ThreadsDirectMessage::recipientField,n->dialogWrapper(n) || identityWrapper(n) ||
                n==header || n.is("direct_thread_identity","direct_thread_participants","messaging_thread_identity")).stream()
                .anyMatch(node->!recipient.equals(handleField(node)))) return false;
        return fields(composer,ThreadsDirectMessage::recipientField,
            n->composerWrapper(n) || identityWrapper(n)).stream().allMatch(node->recipient.equals(handleField(node)));
    }

    private static boolean groupRole(Node node) {
        return node.is("messaging_group_header","messaging_group_title","messaging_group_participants",
            "direct_group_title","direct_group_participants","direct_group_header","direct_group_thread","messaging_group_thread");
    }

    private static boolean markedHandle(Node node) {
        return node.text.trim().startsWith("@") || node.description.trim().startsWith("@");
    }

    private static boolean identityWrapper(Node node) {
        return node.is("BdsPeopleCell","people_cell_content","messaging_thread_identity","messaging_thread_participants",
            "messaging_recipients","messaging_recipient_chip");
    }

    private static boolean recipientField(Node node) {
        return node.is("messaging_thread_username","messaging_thread_header_username","messaging_recipient_username",
            "thread_view_username","messaging_conversation_username","direct_thread_username","direct_thread_title_username",
            "action_bar_title_username","direct_recipient_username","username");
    }

    private List<Node> senderFields(Node root) {
        return find(root,n->n.is("current_account_username","messaging_sender_username","messaging_current_account","direct_current_account"));
    }

    private boolean accountAgrees(Node root) {
        List<Node> evidence=senderFields(root);
        if (evidence.isEmpty()) return !senderWasVisible;
        if (evidence.stream().anyMatch(node->!owner.equals(handleField(node)))) return false;
        senderWasVisible=true;
        return true;
    }

    private static String handle(String raw) {
        String candidate=raw.trim();
        if (candidate.startsWith("@")) candidate=candidate.substring(1);
        return candidate.matches("[A-Za-z0-9_.]{1,30}") ? candidate.toLowerCase(Locale.ROOT) : "";
    }

    private static String handleField(Node node) {
        String text=handle(node.text), description=handle(node.description);
        if (node.text.trim().isEmpty()) return description;
        return node.description.trim().isEmpty() || text.equals(description) ? text : "";
    }

    private Node composerScope(Node dialog) {
        if (dialog==null) return null;
        List<Node> composers=fields(dialog,n->instagram?n.is("direct_thread_composer","row_thread_composer","direct_composer_container"):
            n.is("messaging_composer","messaging_composer_container","messaging_message_composer","messaging_thread_composer"),
            n->n.is("messaging_thread_content","messaging_conversation_content","messaging_thread_body","direct_thread_content","direct_thread_body"));
        if (!composers.isEmpty()) return unique(composers);
        // Some versions expose the two controls directly on the typed dialog.
        return unique(fields(dialog,this::editorRole,n->false))!=null ? dialog : null;
    }

    private static boolean composerWrapper(Node node) {
        return node.is("messaging_message_actions","messaging_message_input_container","messaging_composer_controls",
            "messaging_composer_body","messaging_composer_input","direct_composer_input","direct_composer_controls");
    }

    private boolean editorRole(Node node) { return instagram?node.is("row_thread_composer_edittext"):node.is("messaging_message_box"); }

    private Node editor(Node dialog) {
        return unique(fields(composerScope(dialog),this::editorRole,ThreadsDirectMessage::composerWrapper));
    }

    private Node send(Node dialog) {
        Node button=unique(fields(composerScope(dialog),n->(requireProof||n.tap!=null) &&
            (instagram?n.is("row_thread_composer_send_button_container","direct_send_button"):n.is("messaging_send_button")),ThreadsDirectMessage::composerWrapper));
        return button!=null&&button.tap!=null?button:null;
    }

    private boolean entered(Node dialog) {
        Node editor=editor(dialog);
        return editor!=null && editor.input!=null && message.equals(editor.text);
    }

    private static final class History {
        final Set<String> all=new HashSet<>(), matching=new HashSet<>();
        boolean complete;
    }

    private History history(Node dialog) {
        History result=new History();
        List<Node> lists=ownEvidence(dialog,this::historyList,ThreadsDirectMessage::dialogWrapper);
        Node list=unique(lists);
        List<Node> totals=ownEvidence(dialog,ThreadsDirectMessage::countRole,n->dialogWrapper(n) || historyList(n));
        Node total=unique(totals);
        boolean sound=!requireProof || lists.size()<=1 && totals.size()<=1 &&
            lists.equals(find(dialog,this::historyList)) && totals.equals(find(dialog,ThreadsDirectMessage::countRole));
        String threadId=conversationId(dialog);
        List<Node> rows=ownEvidence(list,n->n.is("messaging_message_row","messaging_outgoing_message","messaging_incoming_message",
            "messaging_outgoing_message_row","messaging_incoming_message_row","message_row","direct_message_row",
            "direct_outgoing_message","direct_incoming_message","direct_outgoing_message_row","direct_incoming_message_row"),
            n->n.is("messaging_message_group","messaging_message_list_content","messaging_bubble_group","direct_message_group","direct_message_list_content"));
        for (Node row : rows) {
            String key;
            if (requireProof) key=provedId(row,ThreadsDirectMessage::messageIdRole,ThreadsDirectMessage::bubbleWrapper);
            else {
                Node id=unique(fields(row,ThreadsDirectMessage::messageIdRole,ThreadsDirectMessage::bubbleWrapper));
                key=id==null?null:agreed(id);
            }
            if (key==null || !key.matches("[A-Za-z0-9_:-]{1,128}") || !result.all.add(key)) {sound=false;continue;}
            List<Node> peers=evidence(row,n->n.is("messaging_recipient_username","messaging_message_recipient","direct_message_recipient"),ThreadsDirectMessage::bubbleWrapper);
            List<Node> senders=evidence(row,n->n.is("messaging_message_sender","messaging_message_author_username","direct_message_sender","direct_message_author_username"),ThreadsDirectMessage::bubbleWrapper);
            List<Node> threadClaims=evidence(row,ThreadsDirectMessage::threadIdRole,ThreadsDirectMessage::bubbleWrapper);
            if (peers.stream().anyMatch(n->!recipient.equals(handleField(n))) ||
                threadClaims.stream().anyMatch(n->threadId==null || threadId.isEmpty() || !threadId.equals(agreed(n)))) {
                sound=false;continue;
            }
            List<Node> directions=evidence(row,n->n.is("messaging_message_direction","message_direction","direct_message_direction"),ThreadsDirectMessage::bubbleWrapper);
            boolean incoming=row.is("messaging_incoming_message","messaging_incoming_message_row","direct_incoming_message","direct_incoming_message_row");
            List<Node> ownSenders=requireProof?ownEvidence(row,ThreadsDirectMessage::senderRole,ThreadsDirectMessage::bubbleWrapper):senders;
            boolean explicitOutgoing=!incoming && (row.is("messaging_outgoing_message","messaging_outgoing_message_row","direct_outgoing_message","direct_outgoing_message_row") ||
                (!ownSenders.isEmpty() && ownSenders.stream().allMatch(n->owner.equals(handleField(n)))));
            if (!explicitOutgoing || senders.stream().anyMatch(n->!owner.equals(handleField(n))) ||
                directions.stream().anyMatch(n->!agreed(n).equalsIgnoreCase("outgoing"))) continue;
            List<Node> body=ownEvidence(row,n->n.tap==null && (bodyRole(n) || n.is("ig_text")) && !agreed(n).isEmpty(),
                ThreadsDirectMessage::bodyWrapper);
            if (requireProof) {
                List<Node> declared=find(row,ThreadsDirectMessage::bodyRole);
                if (!declared.isEmpty()) {
                    if (ownEvidence(row,ThreadsDirectMessage::bodyRole,ThreadsDirectMessage::bodyWrapper).isEmpty()) continue;
                    body=declared;
                }
            }
            List<Node> statuses=evidence(row,ThreadsDirectMessage::statusRole,ThreadsDirectMessage::bubbleWrapper);
            boolean knownStatus=requireProof?!ownEvidence(row,ThreadsDirectMessage::statusRole,ThreadsDirectMessage::bubbleWrapper).isEmpty():statuses.size()<=1;
            if ((requireProof?!body.isEmpty():body.size()==1) && body.stream().allMatch(n->n.tap==null && message.equals(agreed(n))) &&
                knownStatus &&
                statuses.stream().allMatch(status->agreed(status).matches("(?iu)sent|delivered|seen|отправлено|доставлено|прочитано")))
                result.matching.add(key);
        }
        result.complete=sound && (list!=null || result.all.isEmpty()) &&
            ((total!=null && agreed(total).equals(String.valueOf(result.all.size()))) ||
            (total==null && result.all.isEmpty() && ownEvidence(dialog,n->n.is("messaging_empty_conversation","direct_empty_conversation"),
                ThreadsDirectMessage::dialogWrapper).size()==1));
        return result;
    }

    private static boolean bubbleWrapper(Node node) {
        return node.is("messaging_message_content","messaging_bubble_content","messaging_message_identity","messaging_message_metadata",
            "direct_message_content","direct_bubble_content","direct_message_identity","direct_message_metadata");
    }

    private static boolean bodyRole(Node node) {
        return node.is("messaging_message_text","messaging_bubble_text","direct_message_text","direct_bubble_text");
    }

    private static boolean bodyWrapper(Node node) {
        return node.is("messaging_message_content","messaging_bubble_content","direct_message_content","direct_bubble_content");
    }

    private static boolean countRole(Node node) {
        return node.is("messaging_message_count","messaging_thread_message_count","direct_thread_message_count","direct_message_count");
    }

    private static boolean messageIdRole(Node node) {
        return node.is("messaging_message_id","message_id","messaging_bubble_id","direct_message_id");
    }

    private static boolean senderRole(Node node) {
        return node.is("messaging_message_sender","messaging_message_author_username","direct_message_sender","direct_message_author_username");
    }

    private static boolean statusRole(Node node) {
        return node.is("messaging_message_status","message_delivery_status","direct_message_status");
    }

    private boolean historyList(Node node) {
        return instagram?node.is("direct_thread_recycler_view","direct_message_list","direct_thread_messages"):
            node.is("IgLazyColumn","messaging_message_list","messaging_thread_messages");
    }

    private static String agreed(Node node) {
        return node.text.isEmpty() ? node.description : node.description.isEmpty() || node.text.equals(node.description) ? node.text : "";
    }

    private static boolean consistent(History before,History now) {
        return !before.complete || !now.complete || before.all.equals(now.all);
    }

    private static boolean delivered(History before,History after) {
        return before.complete && after.complete && after.all.containsAll(before.all) &&
            after.matching.stream().anyMatch(id->!before.all.contains(id));
    }
}
