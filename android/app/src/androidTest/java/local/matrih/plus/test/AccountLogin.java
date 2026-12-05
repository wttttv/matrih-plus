package local.matrih.plus.test;

import android.accessibilityservice.AccessibilityServiceInfo;
import android.app.UiAutomation;
import android.graphics.Rect;
import android.os.Bundle;
import android.os.SystemClock;
import android.view.accessibility.AccessibilityNodeInfo;
import android.view.accessibility.AccessibilityWindowInfo;
import java.io.IOException;
import java.util.ArrayList;
import java.util.List;
import java.util.function.Predicate;
import org.json.JSONObject;

final class AccountLogin {
    private final UiAutomation ui;
    private final FeedPost.Host host;
    private final AccountSwitch profile;
    private final String pkg, username;
    private final boolean threads, verifyOnly;

    private AccountLogin(UiAutomation ui, JSONObject req, FeedPost.Host host) throws Exception {
        this.ui=ui;
        this.host=host;
        pkg=req.getString("package");
        username=req.getString("username");
        threads="threads".equals(req.getString("platform"));
        verifyOnly=req.optBoolean("verify_only");
        profile=new AccountSwitch(ui,req,ignored -> host.query(event("login_continue")));
    }

    static JSONObject run(UiAutomation ui, JSONObject req, FeedPost.Host host) {
        try {
            AccountLogin login=new AccountLogin(ui,req,host);
            AccessibilityServiceInfo service=ui.getServiceInfo();
            if (service==null) return status("unavailable");
            int flags=service.flags;
            try {
                if ((flags&AccessibilityServiceInfo.FLAG_RETRIEVE_INTERACTIVE_WINDOWS)==0) {
                    service.flags|=AccessibilityServiceInfo.FLAG_RETRIEVE_INTERACTIVE_WINDOWS;
                    ui.setServiceInfo(service);
                }
                return login.execute();
            } finally {
                if (flags!=service.flags) {
                    service.flags=flags;
                    ui.setServiceInfo(service);
                }
            }
        } catch (Exception error) {
            // Credential fields and accessibility exceptions can contain the typed input.
            try {return status("unconfirmed");} catch (Exception impossible) {return new JSONObject();}
        }
    }

    private static String text(CharSequence value) {return value==null?"":value.toString();}
    private static JSONObject status(String value) throws Exception {return new JSONObject().put("status",value);}
    private JSONObject event(String value) throws IOException {
        try {return new JSONObject().put("event",value).put("username",username);}
        catch (Exception e) {throw new IOException("Android's Incorrect Event");}
    }
    private boolean active() throws IOException {return "ok".equals(host.query(event("login_continue")));}

    private static final class View {
        final String component;
        final int window;
        final AccountMatch.Node tree;
        final AccountMatchPhone.Snapshot refs;
        View(String component, int window, AccountMatch.Node tree, AccountMatchPhone.Snapshot refs) {
            this.component=component;this.window=window;this.tree=tree;this.refs=refs;
        }
        AccessibilityNodeInfo node(AccountMatch.Node value) {return refs.sources.get(value);}
    }

    private View snapshot(String component) throws IOException {
        if (component.isEmpty()) return null;
        AccessibilityNodeInfo root=ui.getRootInActiveWindow();
        if (root==null || !root.isVisibleToUser() || !pkg.equals(text(root.getPackageName()))) return null;
        AccessibilityWindowInfo window=root.getWindow();
        int windowId=root.getWindowId();
        if (windowId<0 || window==null || !window.isActive() ||
                window.getType()!=AccessibilityWindowInfo.TYPE_APPLICATION) return null;
        AccountMatchPhone.Snapshot refs=new AccountMatchPhone.Snapshot();
        AccountMatch.Node tree=AccountMatchPhone.read(root,refs,0,pkg,true,windowId);
        return tree==null?null:new View(component,windowId,tree,refs);
    }

    private View read() throws IOException {
        View observed=snapshot(profile.currentComponent());
        if (observed==null) return null;
        View fresh=snapshot(profile.currentComponent());
        if (fresh==null) return null;
        if (operatorStep(blocker(fresh))) return fresh;
        return observed.window==fresh.window && observed.component.equals(fresh.component) &&
            observed.node(observed.tree).equals(fresh.node(fresh.tree))?fresh:null;
    }

    private boolean id(AccountMatch.Node node, String... names) {
        for (String name:names) if (node.id.equals(pkg+":id/"+name) || (threads && node.id.equals(name))) return true;
        return false;
    }

    private static AccountMatch.Node sole(List<AccountMatch.Node> found) {return found.size()==1?found.get(0):null;}
    private boolean exists(View view, Predicate<AccountMatch.Node> predicate) {
        return !AccountMatch.find(view.tree,predicate).isEmpty();
    }
    private String blocker(View view) {
        if (view==null) return "unavailable";
        if (view.component.endsWith(".ChallengeActivity") || exists(view,n -> id(n,"challenge_webview",
                "challenge_screen","security_challenge_screen","login_challenge_container","checkpoint_container")))
            return "challenge";
        if (view.component.endsWith(".TwoFactorActivity") || exists(view,n -> id(n,"two_factor_login",
                "two_factor_code","two_factor_code_input","login_two_factor_code","verification_code_input",
                "verification_code","otp_input","approvals_code_input","TwoFactorAuthenticationScreen")))
            return "mfa";
        if (exists(view,n -> id(n,"login_error_message","incorrect_password_error","invalid_credentials_error",
                "alertTitle","igds_alert_dialog_title","igds_alert_dialog_body") &&
                (n.text+" "+n.description).matches("(?isu).*?(?:incorrect password|wrong password|invalid password|password you entered is incorrect|неверный пароль|неправильный пароль|пароль введ[её]н неверно).*")))
            return "wrong_credentials";
        if (exists(view,n -> id(n,"alertTitle","alert_dialog","igds_alert_dialog","dialog_root"))) return "unavailable";
        return "";
    }

    private static boolean operatorStep(String state) {
        return "challenge".equals(state) || "mfa".equals(state) || "wrong_credentials".equals(state);
    }

    private boolean loginActivity(View view) {
        return view.component.endsWith(".LoginActivity") || view.component.endsWith(".LoginScreenActivity") ||
            view.component.endsWith(".BloksSignedOutFragmentActivity") || view.component.endsWith(".ModalActivity");
    }
    private boolean wrapper(AccountMatch.Node n) {
        return AccountMatch.layoutBlank(n) && (n.id.isEmpty() || id(n,"login_content","login_screen_content",
            "login_form_fields","login_form_body","login_input_container","login_username_container",
            "login_password_container","login_button_container","layout_container_main","fragment_container",
            "login_landing_content","login_landing_panel","main_container","content_container","bloks_container",
            "login_container","login_scroll_view","login_layout"));
    }

    private boolean paneRole(AccountMatch.Node node) {
        return id(node,"LoginScreen","login_screen","login_form","login_form_container",
            "LoginLandingScreen","login_landing_screen","login_landing");
    }

    private AccountMatch.Node pane(View view) {
        AccountMatch.Node root=view.tree, form=null;
        while (true) {
            if (paneRole(root)) {
                if (!AccountMatch.layoutBlank(root)) return null;
                form=root;
            }
            List<AccountMatch.Node> found=AccountMatch.local(root,this::paneRole,this::wrapper);
            if (found.isEmpty()) return form;
            if (found.size()!=1) return null;
            root=found.get(0);
        }
    }
    private boolean eligible(View view, AccessibilityNodeInfo node) {
        if (node==null || !node.isEnabled() || !node.isVisibleToUser() || !pkg.equals(text(node.getPackageName()))
                || node.getWindowId()!=view.window) return false;
        Rect rect=new Rect();
        node.getBoundsInScreen(rect);
        return !rect.isEmpty();
    }
    private boolean isField(AccessibilityNodeInfo node) {
        return node!=null && "android.widget.EditText".equals(text(node.getClassName()));
    }
    private boolean loginLabel(String label) {
        if (label.equalsIgnoreCase("Log in") || label.equalsIgnoreCase("Войти")) return true;
        if (threads) for (String language:ThreadsLabels.LANGUAGES) {
            if (label.equals(ThreadsLabels.get("th:Log in",language))) return true;
        }
        return false;
    }
    private boolean namedLoginAction(AccountMatch.Node n) {
        return id(n,"login_button","login_submit_button","login_screen_login_button","LoginButton");
    }
    private boolean submitLabel(AccountMatch.Node n) {
        if ((!n.text.trim().isEmpty() && !loginLabel(n.text.trim())) || (!n.description.trim().isEmpty() && !loginLabel(n.description.trim())))
            return false;
        boolean listed=loginLabel(n.text.trim()) || loginLabel(n.description.trim());
        for (AccountMatch.Node child:n.children) {
            if (child.clickable || !child.children.isEmpty()) return false;
            if (!child.text.trim().isEmpty() || !child.description.trim().isEmpty()) {
                if (!submitLabel(child)) return false;
                listed=true;
            }
        }
        return namedLoginAction(n) || listed;
    }

    private static final class Form {
        final AccountMatch.Node pane, user, password, submit;
        Form(AccountMatch.Node pane, AccountMatch.Node user, AccountMatch.Node password, AccountMatch.Node submit) {
            this.pane=pane;this.user=user;this.password=password;this.submit=submit;
        }
    }
    private Form form(View view) {
        if (!blocker(view).isEmpty()) return null;
        AccountMatch.Node pane=pane(view);
        if (pane==null) return null;
        List<AccountMatch.Node> fields=AccountMatch.local(pane,n -> isField(view.node(n)),this::wrapper);
        if (fields.size()!=2 || AccountMatch.find(pane,n -> isField(view.node(n))).size()!=2) return null;
        AccountMatch.Node user=fields.get(0), secret=fields.get(1);
        AccessibilityNodeInfo u=view.node(user), p=view.node(secret);
        if (!eligible(view,u) || !eligible(view,p) || !u.isEditable() || !p.isEditable() || u.isPassword() || !p.isPassword()) return null;
        boolean typed=id(user,"login_username","login_username_input","login_screen_username","username_field")
            && id(secret,"login_password","login_password_input","login_screen_password","password_field");
        if (!typed && (!loginActivity(view) || !user.id.isEmpty() || !secret.id.isEmpty())) return null;
        AccountMatch.Node submit=sole(AccountMatch.local(pane,n -> {
            AccessibilityNodeInfo control=view.node(n);
            return (namedLoginAction(n) || control.isClickable() ||
                    "android.widget.Button".equals(text(control.getClassName()))) && submitLabel(n);
        },this::wrapper));
        if (submit==null || view.node(submit).isEditable() || view.node(submit).isPassword()) return null;
        return new Form(pane,user,secret,submit);
    }

    private boolean matchesSame(View before, AccountMatch.Node proof, View after, AccountMatch.Node fresh) {
        if (before==null || after==null || proof==null || fresh==null || before.window!=after.window ||
                !before.component.equals(after.component)) return false;
        List<AccountMatch.Node> previous=new ArrayList<>(), observed=new ArrayList<>();
        if (!path(before.tree,proof,previous) || !path(after.tree,fresh,observed) || previous.size()!=observed.size()) return false;
        for (int i=0;i<previous.size();i++) {
            AccountMatch.Node left=previous.get(i), right=observed.get(i);
            AccessibilityNodeInfo a=before.node(left), b=after.node(right);
            if (a==null || b==null || !a.equals(b) || left.clickable!=right.clickable ||
                    !left.id.equals(right.id) || !left.text.equals(right.text) || !left.description.equals(right.description)
                    || a.isEditable()!=b.isEditable() || a.isPassword()!=b.isPassword()
                    || !text(a.getClassName()).equals(text(b.getClassName()))) return false;
        }
        AccessibilityNodeInfo a=before.node(proof), b=after.node(fresh);
        Rect old=new Rect(), current=new Rect();
        a.getBoundsInScreen(old);b.getBoundsInScreen(current);
        return !old.isEmpty() && old.equals(current);
    }
    private static boolean path(AccountMatch.Node start, AccountMatch.Node goal, List<AccountMatch.Node> result) {
        result.add(start);
        if (start==goal) return true;
        for (AccountMatch.Node child:start.children) if (path(child,goal,result)) return true;
        result.remove(result.size()-1);
        return false;
    }
    private boolean sameForm(View before, Form first, View after, Form second) {
        return second!=null && matchesSame(before,first.pane,after,second.pane) &&
            matchesSame(before,first.user,after,second.user) && matchesSame(before,first.password,after,second.password);
    }
    private void pause() {SystemClock.sleep(400);}
    private static boolean set(AccessibilityNodeInfo node, String value) {
        Bundle input=new Bundle();
        input.putCharSequence(AccessibilityNodeInfo.ACTION_ARGUMENT_SET_TEXT_CHARSEQUENCE,value);
        return node.performAction(AccessibilityNodeInfo.ACTION_SET_TEXT,input);
    }

    private boolean ownIdentifier(String value, String identifier) {
        return username.equals(AccountMatch.handle(value)) || identifier.equals(value);
    }

    private static int inputLength(AccessibilityNodeInfo node) {
        CharSequence value=node.getText();
        return value==null?0:value.length();
    }

    private JSONObject withPassword(View original, Form fields) throws Exception {
        String initialUser=text(original.node(fields.user).getText());
        if (!initialUser.isEmpty() && !initialUser.contains("@") &&
                !username.equals(AccountMatch.handle(initialUser))) return status("wrong_account");
        if (inputLength(original.node(fields.password))!=0) return status("not_tapped");
        JSONObject answer=new JSONObject(host.query(event("login_credentials")));
        String identifier=answer.getString("identifier"), password=answer.getString("password");
        if (identifier.isEmpty() || password.isEmpty()) return status("unavailable");
        if (!initialUser.isEmpty() && !ownIdentifier(initialUser,identifier)) return status("wrong_account");
        View ready=read();
        String blocking=blocker(ready);
        if (operatorStep(blocking)) return status(blocking);
        Form first=form(ready);
        if (!sameForm(original,fields,ready,first) ||
                !initialUser.equals(text(ready.node(first.user).getText())) ||
                inputLength(ready.node(first.password))!=0) return status("not_tapped");
        if (initialUser.isEmpty() && !set(ready.node(first.user),identifier)) return status("not_tapped");

        View named=read();
        blocking=blocker(named);
        if (operatorStep(blocking)) return status(blocking);
        Form namedForm=form(named);
        if (!sameForm(ready,first,named,namedForm) ||
                !ownIdentifier(text(named.node(namedForm.user).getText()),identifier) ||
                inputLength(named.node(namedForm.password))!=0) return status("not_tapped");
        if (!set(named.node(namedForm.password),password)) return status("not_tapped");

        View staged=read();
        Form stagedForm=form(staged);
        String block=blocker(staged);
        if (!block.isEmpty()) return status(block);
        if (!sameForm(named,namedForm,staged,stagedForm) ||
                !ownIdentifier(text(staged.node(stagedForm.user).getText()),identifier) ||
                !eligible(staged,staged.node(stagedForm.submit)) ||
                !staged.node(stagedForm.submit).isClickable()) return status("not_tapped");
        int stagedLength=inputLength(staged.node(stagedForm.password));
        if (stagedLength==0) return status("not_tapped");
        if (!"permit".equals(host.query(event("login_submit").put("method","password")))) return status("not_tapped");
        View fresh=read();
        String stopped=blocker(fresh);
        if (operatorStep(stopped)) return status(stopped);
        Form found=form(fresh);
        if (!sameForm(staged,stagedForm,fresh,found) || !matchesSame(staged,stagedForm.submit,fresh,found.submit) ||
                !eligible(fresh,fresh.node(found.submit)) || !fresh.node(found.submit).isClickable() ||
                !ownIdentifier(text(fresh.node(found.user).getText()),identifier) ||
                inputLength(fresh.node(found.password))!=stagedLength)
            return status("not_tapped");
        return fresh.node(found.submit).performAction(AccessibilityNodeInfo.ACTION_CLICK)
            ? readback(true) : status("unconfirmed");
    }

    private AccountMatch.Node remembered(View view) {
        if (!threads || !blocker(view).isEmpty()) return null;
        AccountMatch.Node pane=pane(view);
        if (pane==null) return null;
        return sole(AccountMatch.local(pane,n -> id(n,"login_screen_continue_with_ig_button"),this::wrapper));
    }
    private String rememberedName(AccountMatch.Node button) {
        if (button==null) return "";
        List<AccountMatch.Node> own=AccountMatch.local(button,n -> id(n,"ig_text","login_account_username") &&
            n.children.isEmpty() && !n.clickable,n -> AccountMatch.layoutBlank(n) &&
            (n.id.isEmpty() || id(n,"login_screen_remembered_account_content",
                "login_screen_remembered_account_label","login_account_name_container")));
        List<String> handles=new ArrayList<>();
        boolean field=false;
        for (AccountMatch.Node node:AccountMatch.find(button,n -> n!=button)) {
            if (node.clickable || node.scrollable) return "";
            for (String label:new String[]{node.text,node.description}) {
                String handle=rememberedHandle(label);
                if (handle==null) return "";
                if (!handle.isEmpty()) {
                    handles.add(handle);
                    if (own.contains(node)) field=true;
                }
            }
        }
        for (String label:new String[]{button.text,button.description}) {
            String handle=rememberedHandle(label);
            if (handle==null) return "";
            if (!handle.isEmpty()) handles.add(handle);
        }
        if (!field || handles.isEmpty()) return "";
        String handle=handles.get(0);
        return handles.stream().allMatch(handle::equals)?handle:"";
    }

    private String rememberedHandle(String value) {
        String label=value.trim();
        if (label.isEmpty() || loginLabel(label) || label.matches(
                "(?iu)^(Continue|Continue with Instagram|Продолжить|Продолжить с Instagram|Instagram|Threads)$"))
            return "";
        String handle=AccountMatch.handle(label.replaceFirst(
            "(?iu)^(continue as|log in as|продолжить как|войти как)\\s+",""));
        return handle.isEmpty()?null:handle;
    }

    private boolean alternateLabel(String value) {
        return threads
            ? value.matches("(?iu)^(Use a different account|Use another account|Use a different profile|Войти в другой аккаунт|Войти в другой профиль|Использовать другой аккаунт)$")
            : value.matches("(?iu)^(Log into existing account|Log in to existing account|Войти в существующий аккаунт)$");
    }

    private boolean alternateCopy(AccountMatch.Node control) {
        for (AccountMatch.Node node:AccountMatch.find(control,n -> true)) {
            if (node!=control && (node.clickable || node.scrollable)) return false;
            for (String label:new String[]{node.text.trim(),node.description.trim()}) {
                if (!label.isEmpty() && !alternateLabel(label)) return false;
            }
        }
        return true;
    }

    private AccountMatch.Node different(View view) {
        if (!blocker(view).isEmpty()) return null;
        AccountMatch.Node pane=pane(view);
        if (pane==null) return null;
        // Changing the form applies only to a signed-out landing page with no credential inputs.
        if (!AccountMatch.find(pane,n -> isField(view.node(n))).isEmpty()) return null;
        return sole(AccountMatch.local(pane,n -> {
            boolean typed=threads?id(n,"login_screen_use_different_account_button",
                "login_screen_switch_account_button","login_screen_use_another_account_button"):
                id(n,"login_screen_existing_account_button","join_instagram_login_button","existing_account_login_button");
            boolean nativeButton=threads && loginActivity(view) && id(n,"ig_text") &&
                "android.widget.Button".equals(text(view.node(n).getClassName())) && alternateLabel(n.text.trim());
            return (typed || nativeButton) && n.clickable && !view.node(n).isEditable() && alternateCopy(n);
        },this::wrapper));
    }

    private JSONObject withRemembered(View original, AccountMatch.Node candidate) throws Exception {
        if (!eligible(original,original.node(candidate)) || !candidate.clickable) return status("not_tapped");
        if (!"permit".equals(host.query(event("login_submit").put("method","remembered")))) return status("not_tapped");
        View fresh=read();
        String stopped=blocker(fresh);
        if (operatorStep(stopped)) return status(stopped);
        AccountMatch.Node live=remembered(fresh);
        if (!username.equals(rememberedName(live)) || !matchesSame(original,candidate,fresh,live) ||
                !eligible(fresh,fresh.node(live)) || !live.clickable) return status("not_tapped");
        return fresh.node(live).performAction(AccessibilityNodeInfo.ACTION_CLICK)
            ? readback(true) : status("unconfirmed");
    }
    private String changeAccount(View original, AccountMatch.Node action) throws Exception {
        if (!eligible(original,original.node(action)) || !active()) return "not_tapped";
        View fresh=read();
        String stopped=blocker(fresh);
        if (operatorStep(stopped)) return stopped;
        AccountMatch.Node live=different(fresh);
        return matchesSame(original,action,fresh,live) && eligible(fresh,fresh.node(live))
            && fresh.node(live).performAction(AccessibilityNodeInfo.ACTION_CLICK)?"":"not_tapped";
    }

    private boolean signedOut(View view) {
        return loginActivity(view) || pane(view)!=null ||
            exists(view,n -> id(n,"login_username","login_password","login_screen_continue_with_ig_button"));
    }

    private JSONObject readback(boolean switched) throws Exception {
        for (int check=0;check<30;check++) {
            if (!active()) return status("unconfirmed");
            View result=read();
            String block=blocker(result);
            if (operatorStep(block)) return status(block);
            if (block.isEmpty() && !signedOut(result)) {
                AccountSwitch.ProfileObservation actual=profile.readActiveProfile(true);
                View fresh=read();
                String stopped=blocker(fresh);
                if (operatorStep(stopped))
                    return status(stopped);
                if (stopped.isEmpty() && !signedOut(fresh) && actual!=null &&
                        actual.matchesWindow(fresh.component,fresh.window) &&
                        actual.sameProfile(profile.readActiveProfile(false))) {
                    if (!username.equals(actual.handle)) return status("wrong_account");
                    return status(switched?"signed_in":"already").put("username",username);
                }
            }
            if (!switched && (result==null || signedOut(result))) break;
            pause();
        }
        return status("unconfirmed");
    }

    private JSONObject execute() throws Exception {
        if (!active()) return status("unavailable");
        boolean navigated=false;
        for (int check=0;check<16;check++) {
            View view=read();
            String blocking=blocker(view);
            if (operatorStep(blocking)) return status(blocking);
            if (!blocking.isEmpty()) {pause();continue;}
            if (!signedOut(view)) return readback(false);
            if (verifyOnly) return status("unconfirmed");
            Form form=form(view);
            if (form!=null) return withPassword(view,form);
            AccountMatch.Node remembered=remembered(view);
            String name=rememberedName(remembered);
            if (username.equals(name)) return withRemembered(view,remembered);
            AccountMatch.Node alternate=different(view);
            if (!navigated && alternate!=null) {
                String stopped=changeAccount(view,alternate);
                if (!stopped.isEmpty()) return status(stopped);
                navigated=true;
                pause();
                continue;
            }
            if (!name.isEmpty()) return status("wrong_account");
            if (threads && (remembered!=null || loginActivity(view))) {pause();continue;}
            pause();
        }
        return status(threads?"manual_sso":"unavailable");
    }
}
