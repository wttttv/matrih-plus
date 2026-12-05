package local.matrih.plus.test;

import android.app.*;
import android.content.*;
import android.net.*;
import android.os.*;
import android.view.*;
import android.view.accessibility.AccessibilityNodeInfo;
import java.io.*;
import java.nio.charset.StandardCharsets;
import org.json.*;
import local.matrih.plus.AgentService;
import local.matrih.plus.PhoneAgent;

/** A manual UI Automator session available over an authorized ADB transport. */
public final class PhoneRunner extends Instrumentation {
    @Override public void onCreate(Bundle arguments) { super.onCreate(arguments); start(); }
    @Override public void onStart() {
        Context app = getTargetContext();
        Bundle result = new Bundle();
        try (LocalServerSocket server = new LocalServerSocket("local.matrih.plus.agent")) {
            UiAutomation ui = getUiAutomation(); if (ui == null) throw new IOException("UiAutomation unavailable");
            androidx.test.uiautomator.Configurator.getInstance()
                    .setWaitForSelectorTimeout(0)
                    .setWaitForIdleTimeout(0)
                    .setActionAcknowledgmentTimeout(500)
                    .setScrollAcknowledgmentTimeout(200)
                    .setKeyInjectionDelay(0);
            Intent service = new Intent(app,AgentService.class);
            if (Build.VERSION.SDK_INT >= 26) app.startForegroundService(service); else app.startService(service);
            PhoneAgent.online = true;
            boolean stop = false;
            while (!stop) {
                try (LocalSocket client = server.accept()) {
                    int uid = client.getPeerCredentials().getUid();
                    if (uid != 0 && uid != 2000) continue;
                    client.setSoTimeout(5000);
                    InputStream stream = client.getInputStream();
                    ByteArrayOutputStream bytes = new ByteArrayOutputStream();
                    for (int b; bytes.size() < 32768 && (b=stream.read()) >= 0 && b != 10;) bytes.write(b);
                    JSONObject response = new JSONObject();
                    try {
                        JSONObject request = new JSONObject(bytes.toString("UTF-8"));
                        boolean script="2.0".equals(request.optString("jsonrpc")) && request.has("method");
                        if(script)response.put("id",request.get("id")).put("jsonrpc","2.0");
                        String op = script ? "warmup_script_rpc" : request.getString("action");
                        if (op.equals("stop")) { stop = true; response.put("ok",true); }
                        else response.put("result",execute(ui,op,request,client));
                    } catch (Exception e) {
                        String message=String.valueOf(e.getMessage());
                        response.put("error",response.has("jsonrpc")
                            ? new JSONObject().put("code","method not found".equals(message)?-32601:"method parameters invalid".equals(message)?-32602:-32603).put("message",message)
                            : message);
                    }
                    client.getOutputStream().write((response.toString()+"\n").getBytes(StandardCharsets.UTF_8));
                } catch (IOException lostClient) { /* The next ADB connection can continue the session. */ }
            }
        } catch (Exception e) { result.putString("error",String.valueOf(e)); }
        finally {
            PhoneAgent.online = false;
            app.stopService(new Intent(app,AgentService.class));
            finish(result.containsKey("error") ? Activity.RESULT_CANCELED : Activity.RESULT_OK,result);
        }
    }
    private Object execute(UiAutomation ui,String op,JSONObject req,LocalSocket client) throws Exception {
        if (op.equals("ping")) return "ready";
        if (op.equals("device_diagnostic_tree")) return DeviceDiagnostic.tree(ui);
        if (op.equals("profile_stats_version")) return 4;
        if (op.equals("account_profile_stats")) return ProfileReader.run(ui,req,node -> {
            android.graphics.Rect bounds=new android.graphics.Rect();
            node.getBoundsInScreen(bounds);
            return !bounds.isEmpty() && tapBounds(ui,bounds);
        });
        FeedPost.Host host = event -> {
            client.getOutputStream().write((event.toString()+"\n").getBytes(StandardCharsets.UTF_8));
            String reply = new BufferedReader(new InputStreamReader(client.getInputStream(),StandardCharsets.UTF_8)).readLine();
            if (reply == null) throw new IOException("Mac connection closed");
            return reply;
        };
        if (op.equals("device_diagnostic_tap_v2")) {
            client.setSoTimeout(20000);
            return DeviceDiagnostic.tap(ui,req.getString("package"),req.getString("platform"),req.getInt("android_user"),
                () -> "permit".equals(host.query(new JSONObject().put("event","device_diagnostic_tap_ready"))));
        }
        if (op.equals("instagram_delete_reels_version")) return 1;
        if (op.equals("instagram_delete_reels")) {
            if (!targetPackage.equals(req.getString("package"))) throw new IOException("Instagram session not prepared");
            return DeleteReelsPhone.run(ui,androidx.test.uiautomator.UiDevice.getInstance(this),targetPackage,req,host);
        }
        if (op.equals("boost_comment_version")) return 7;
        if (op.equals("saved_account_login_version")) return 5;
        if (op.equals("login_saved_account")) {
            client.setSoTimeout(20000);
            return AccountLogin.run(ui,req,host);
        }
        if (op.equals("switch_saved_account_version")) return 3;
        if (op.equals("switch_saved_account")) {
            client.setSoTimeout(20000);
            return AccountSwitch.run(ui,req,host);
        }
        if (op.equals("threads_message_version")) return 3;
        if (op.equals("post_action_version")) return 7;
        if (op.equals("post_action_run")) {
            client.setSoTimeout(20000);
            return PostActionsPhone.run(ui,req,host);
        }
        if (op.equals("unfollow_all_scan_version")) return 15;
        if (op.equals("unfollow_all_scan")) {
            client.setSoTimeout(20000);
            return UnfollowAllPhone.run(ui,req,host);
        }
        if (op.equals("profile_action_version")) return 7;
        if (op.equals("profile_action_run")) {
            client.setSoTimeout(20000);
            return ProfileActionPhone.run(ui,androidx.test.uiautomator.UiDevice.getInstance(this),req,host);
        }
        if (op.equals("follow_back_version")) return 9;
        if (op.equals("follow_back_run")) {
            client.setSoTimeout(20000);
            return FollowBackPhone.run(ui,androidx.test.uiautomator.UiDevice.getInstance(this),req,host);
        }
        if (op.equals("super_marketing_version")) return 4;
        if (op.equals("super_marketing_message")) {
            client.setSoTimeout(20000);
            return FollowBackPhone.campaignMessage(ui,androidx.test.uiautomator.UiDevice.getInstance(this),req,host);
        }
        if (op.equals("super_marketing_posts")) {
            client.setSoTimeout(20000);
            return ProfileActionPhone.campaignPosts(ui,androidx.test.uiautomator.UiDevice.getInstance(this),req,host);
        }
        if (op.equals("super_marketing_context")) {
            client.setSoTimeout(20000);
            return PostActionsPhone.campaignContext(ui,req,host);
        }
        if (op.equals("scrape_users_version")) return 4;
        if (op.equals("scrape_users_scan"))
            return ScrapeUsersPhone.run(ui,androidx.test.uiautomator.UiDevice.getInstance(this),req,host);
        if (op.equals("match_accounts_version")) return 9;
        if (op.equals("match_accounts_scan")) {
            String pkg=req.getString("package");
            if (!pkg.matches("[A-Za-z0-9_]+([.][A-Za-z0-9_]+)+")) throw new IOException("Invalid package");
            return AccountMatchPhone.run(ui,androidx.test.uiautomator.UiDevice.getInstance(this),
                pkg,req.getString("platform"),req.getInt("android_user"),req.getBoolean("keep_app_open"),host);
        }
        if (op.equals("threads_message_send")) {
            if (!targetPackage.equals(req.getString("package"))) throw new IOException("Threads message session not prepared");
            return ThreadsMessagePhone.run(ui,androidx.test.uiautomator.UiDevice.getInstance(this),targetPackage,req,host);
        }
        if (op.equals("boost_comment_owner") || op.equals("threads_message_owner")) {
            if (!targetPackage.equals(req.getString("package"))) throw new IOException("Comment session not prepared");
            return new AutoReplyPhone(androidx.test.uiautomator.UiDevice.getInstance(this),ui,targetPackage,
                req.getString("platform"),bounds -> tapBounds(ui,bounds)).run("owner",null);
        }
        if (op.equals("boost_comment")) {
            if (!targetPackage.equals(req.getString("package"))) throw new IOException("Comment session not prepared");
            return SelectedCommentsPhone.run(ui,targetPackage,req,host);
        }
        if (op.equals("auto_reply_version")) return 1;
        if (op.equals("auto_reply_phone")) {
            if (!targetPackage.equals(req.getString("package"))) throw new IOException("Auto-reply session not prepared");
            if (autoReply == null) autoReply = new AutoReplyPhone(
                androidx.test.uiautomator.UiDevice.getInstance(this), ui, targetPackage,
                req.getString("platform"), bounds -> tapBounds(ui,bounds));
            if (!autoReply.platform().equals(req.getString("platform"))) throw new IOException("Auto-reply platform mismatch");
            return autoReply.run(req.getString("step"), req.optJSONObject("data"));
        }
        if (op.equals("instagram_profile_version")) return 2;
        if (op.equals("instagram_profile_edit")) {
            if (!targetPackage.equals(req.getString("package"))) throw new IOException("Instagram session not prepared");
            androidx.test.uiautomator.UiDevice device = androidx.test.uiautomator.UiDevice.getInstance(this);
            return InstagramProfileEditor.from(getContext(),device,targetPackage,hierarchy.language).run(req);
        }
        if (op.equals("threads_profile_version")) return 2;
        if (op.equals("threads_profile_edit")) {
            if (!targetPackage.equals(req.getString("package"))) throw new IOException("Threads session not prepared");
            androidx.test.uiautomator.UiDevice device = androidx.test.uiautomator.UiDevice.getInstance(this);
            return ThreadsProfileEditor.from(device).run(req.getString("step"));
        }
        if (op.equals("threads_post_version")) return 2;
        if (op.equals("threads_publish_guarded")) {
            if (threadsWarmup == null || !targetPackage.equals(req.getString("package"))) throw new IOException("Threads session not prepared");
            return threadsWarmup.publish(req,host);
        }
        if (op.equals("reel_post_version")) return 3;
        if (op.equals("story_post_version")) return 6;
        if (op.equals("feed_post_version")) return 3;
        if (op.equals("instagram_feed_post") || op.equals("instagram_publish_guarded")) {
            boolean finalStep = java.util.Arrays.asList("share","story_share","reel_share","reel_schedule","reel_schedule_controls").contains(req.getString("step"));
            if (finalStep != op.equals("instagram_publish_guarded")) throw new IOException("Incompatible Protocol of Publication");
            androidx.test.uiautomator.UiDevice device = androidx.test.uiautomator.UiDevice.getInstance(this);
            PostTyping.User user = () -> {
                String id = req.optString("work_user","0");
                if (req.optBoolean("live_work_user")) {
                    client.getOutputStream().write("{\"event\":\"work_profile_user\"}\n".getBytes(StandardCharsets.UTF_8));
                    BufferedReader reader = new BufferedReader(new InputStreamReader(client.getInputStream(),StandardCharsets.UTF_8));
                    String response = reader.readLine();
                    if(response == null || !response.matches("[0-9]+")) throw new IOException("Wrong profile number");
                    id = response;
                }
                return id.matches("[0-9]+") && !id.equals("0") ? " --user "+id : "";
            };
            PostTyping.Capability typing = () -> {
                java.io.OutputStream out = client.getOutputStream();
                BufferedReader input = new BufferedReader(new InputStreamReader(client.getInputStream(),StandardCharsets.UTF_8));
                out.write("{\"event\":\"typing_version\"}\n".getBytes(StandardCharsets.UTF_8));
                for (;;) {
                    String line=input.readLine();
                    if ("0".equals(line) || "1".equals(line)) return "1".equals(line);
                    if(line==null)throw new IOException("Mac connection closed");
                    JSONObject result=new JSONObject();
                    try {
                        result.put("jsonrpc","2.0").put("id","typing-version");
                        JSONObject query=new JSONObject(line);
                        if (!"fastInputApiVersion".equals(query.getString("method"))) throw new IOException("Wrong version request");
                        result.put("result",warmup(ui,"warmup_script_rpc",query));
                    } catch(Exception invalid) {
                        try {result.put("error",new JSONObject().put("code",invalid instanceof JSONException ? -32700 : -32603));}
                        catch(JSONException failed){throw new IOException(failed);}
                    }
                    out.write((result.toString()+"\n").getBytes(StandardCharsets.UTF_8));
                }
            };
            return new FeedPost(getContext(), device, req.getString("package"), hierarchy.language,user,typing,host).run(req);
        }
        if (op.startsWith("warmup_")) return warmup(ui,op,req);
        if (op.equals("tap") || op.equals("swipe")) {
            int x = req.getInt("x"), y = req.getInt("y");
            int endX = req.optInt("endX",x), endY = req.optInt("endY",y);
            long down = SystemClock.uptimeMillis();
            boolean success = send(ui,down,MotionEvent.ACTION_DOWN,x,y);
            if (op.equals("swipe")) {
                for (int i=1;i<=12;i++) {
                    SystemClock.sleep(16);
                    success &= send(ui,down,MotionEvent.ACTION_MOVE,x+(endX-x)*i/12f,y+(endY-y)*i/12f);
                }
            }
            return send(ui,down,MotionEvent.ACTION_UP,endX,endY) && success;
        }
        AccessibilityNodeInfo root = ui.getRootInActiveWindow();
        if (root == null) throw new IOException("No active window");
        try {
            if (op.equals("tree")) return describe(root,0);
            if (!op.equals("find") && !op.equals("click")) throw new IOException("Unknown action");
            String id = req.optString("id"), text = req.optString("text");
            if (id.isEmpty() && text.isEmpty()) throw new IOException("Supply id or text");
            java.util.List<AccessibilityNodeInfo> nodes = id.isEmpty() ?
                    root.findAccessibilityNodeInfosByText(text) : root.findAccessibilityNodeInfosByViewId(id);
            try {
                if (nodes.isEmpty()) return JSONObject.NULL;
                if (op.equals("find")) return describe(nodes.get(0),64);
                return nodes.get(0).performAction(AccessibilityNodeInfo.ACTION_CLICK);
            } finally { for (AccessibilityNodeInfo n : nodes) n.recycle(); }
        } finally { root.recycle(); }
    }
    private final WarmupHierarchy hierarchy = new WarmupHierarchy();
    private ThreadsWarmup threadsWarmup;
    private AutoReplyPhone autoReply;
    private String targetPackage = "com.instagram.android";

    private static boolean containsLabel(androidx.test.uiautomator.UiDevice device, String... labels) {
        for(String label:labels)
            if(device.hasObject(androidx.test.uiautomator.By.textContains(label)) || device.hasObject(androidx.test.uiautomator.By.descContains(label)))return true;
        return false;
    }

    private static StartupConsent.Screen consentScreen(androidx.test.uiautomator.UiDevice device) {
        return new StartupConsent.Screen() {
            public boolean contains(String... labels){return containsLabel(device, labels);}
            public void waitMs(int delay){SystemClock.sleep(delay);}
            public boolean find(java.util.regex.Pattern labels,int timeoutMs,boolean click){
                androidx.test.uiautomator.UiObject2 item=device.wait(androidx.test.uiautomator.Until.findObject(androidx.test.uiautomator.By.text(labels)),timeoutMs);
                if(item==null)return false;
                if(click)item.click();
                return true;
            }
            public boolean mandatoryStep() {
                androidx.test.uiautomator.BySelector button=androidx.test.uiautomator.By.clazz("android.widget.Button").enabled(true);
                for(androidx.test.uiautomator.UiObject2 accept:device.findObjects(button)){
                    if("I agree".equals(accept.getText()) || "I agree".equals(accept.getContentDescription())){
                        accept.click();SystemClock.sleep(3000);return true;
                    }
                }
                java.util.List<androidx.test.uiautomator.UiObject2> labels=new java.util.ArrayList<>();
                for(androidx.test.uiautomator.UiObject2 node:device.findObjects(androidx.test.uiautomator.By.clazz(java.util.regex.Pattern.compile(".*")))){
                    String text=String.valueOf(node.getText())+" "+String.valueOf(node.getContentDescription());
                    if(text.contains("[Optional]") || text.contains("[Mandatory]"))labels.add(node);
                }
                int[] tops=new int[labels.size()];
                boolean[] optional=new boolean[tops.length];
                for(int i=0;i<tops.length;i++){
                    androidx.test.uiautomator.UiObject2 label=labels.get(i);
                    tops[i]=label.getVisibleBounds().top;
                    optional[i]=String.valueOf(label.getText()).contains("[Optional]") || String.valueOf(label.getContentDescription()).contains("[Optional]");
                }
                java.util.List<android.graphics.Point> centers=new java.util.ArrayList<>();
                for(androidx.test.uiautomator.UiObject2 item:device.findObjects(androidx.test.uiautomator.By.clazz("android.widget.ToggleButton").checked(false).enabled(true))) {
                    android.graphics.Rect rect=item.getVisibleBounds();
                    if(StartupConsent.mandatoryCandidate(rect.top,rect.height(),tops,optional))centers.add(new android.graphics.Point(rect.centerX(),rect.centerY()));
                }
                if(!centers.isEmpty()){
                    for(android.graphics.Point center:centers){device.click(center.x,center.y);SystemClock.sleep(800);}
                    return true;
                }
                android.graphics.Rect best=null;
                for(androidx.test.uiautomator.UiObject2 panel:device.findObjects(androidx.test.uiautomator.By.scrollable(true))){
                    android.graphics.Rect rect=panel.getVisibleBounds();
                    if(!rect.isEmpty() && (best==null || ((long)rect.width()*rect.height() < (long)best.width()*best.height())))best=rect;
                }
                if(best!=null)device.swipe(best.centerX(),best.top+4*best.height()/5,best.centerX(),best.top+best.height()/5,20);
                else throw new StartupConsent.ScrollOnHost();
                SystemClock.sleep(1000);
                return true;
            }
        };
    }

    private static boolean chooseExistingProfile(androidx.test.uiautomator.UiDevice device) {
        String[] variants={"I already have a profile","У меня уже есть профиль","我已有主页","Saya sudah punya profil","У мене вже є профіль",
            "I already have an account","У меня уже есть аккаунт","我已有账号","Saya sudah punya akun","У мене вже є акаунт"};
        for(String variant:variants) {
            androidx.test.uiautomator.UiObject2 item=device.wait(androidx.test.uiautomator.Until.findObject(androidx.test.uiautomator.By.textContains(variant)),3000L);
            if(item==null)continue;
            item.click();
            androidx.test.uiautomator.UiObject2 accept=device.wait(androidx.test.uiautomator.Until.findObject(androidx.test.uiautomator.By.res("android","button1")),2000L);
            if(accept!=null && device.hasObject(androidx.test.uiautomator.By.res("android","button2")))accept.click();
            return true;
        }
        return false;
    }
    private Object warmup(UiAutomation ui,String op,JSONObject request) throws Exception {
        if (op.equals("warmup_script_rpc")) {
            androidx.test.uiautomator.UiDevice device=androidx.test.uiautomator.UiDevice.getInstance(this);
            JSONArray params=request.getJSONArray("params");
            String method=request.getString("method");
            int arity=params.length();
            if((method.equals("deviceInfo") && arity!=0)
                || (method.equals("pressKeyCode") && (arity<1 || arity>2))
                || (method.equals("pressKey") && arity!=1))
                throw new IOException("method parameters invalid");
            switch(request.getString("method")) {
                case "fastInputApiVersion": return "fast_input_v2";
                case "deviceInfo": return new JSONObject().put("currentActivityName",device.getCurrentActivityName()).put("displaySizeDpX",device.getDisplaySizeDp().x).put("displaySizeDpY",device.getDisplaySizeDp().y).put("displayWidth",device.getDisplayWidth()).put("displayHeight",device.getDisplayHeight())
                    .put("displayRotation",device.getDisplayRotation()).put("currentPackageName",device.getCurrentPackageName())
                    .put("productName",android.os.Build.PRODUCT).put("sdkInt",android.os.Build.VERSION.SDK_INT)
                    .put("screenOn",device.isScreenOn()).put("naturalOrientation",device.isNaturalOrientation());
                case "getWindowSize":throw new IOException("method not found");
                case "click":return device.click(params.getInt(0),params.getInt(1));
                case "swipe":return device.swipe(params.getInt(0),params.getInt(1),params.getInt(2),params.getInt(3),params.optInt(4,55));
                case "pressKeyCode":return params.length()==2?device.pressKeyCode(params.getInt(0),params.getInt(1)):device.pressKeyCode(params.getInt(0));
                case "pressKey":
                    switch(params.getString(0).toLowerCase(java.util.Locale.ROOT)) {
                        case "back":return device.pressBack();
                        case "home":return device.pressHome();
                        case "enter":return device.pressEnter();
                        case "left":return device.pressDPadLeft();
                        case "right":return device.pressDPadRight();
                        case "up":return device.pressDPadUp();
                        case "down":return device.pressDPadDown();
                        case "center":return device.pressDPadCenter();
                        case "menu":return device.pressMenu();
                        case "search":return device.pressSearch();
                        case "recent":return device.pressRecentApps();
                        case "del":case "delete":return device.pressDelete();
                        case "power":return device.pressKeyCode(26);
                        case "volume_up":return device.pressKeyCode(24);
                        case "volume_down":return device.pressKeyCode(25);
                        case "volume_mute":return device.pressKeyCode(164);
                        case "camera":return device.pressKeyCode(27);
                        default:return false;
                    }
                default:throw new IOException("method not found");
            }
        }
        if (op.equals("warmup_threads")) {
            if (threadsWarmup == null) threadsWarmup = new ThreadsWarmup(androidx.test.uiautomator.UiDevice.getInstance(this), targetPackage, bounds -> tapBounds(ui,bounds));
            return threadsWarmup.run(request.getString("step"), request.optString("value"), request.optBoolean("alreadyOpen"));
        }
        if (op.equals("warmup_config")) {
            targetPackage = request.getString("package");
            threadsWarmup = null;
            autoReply = null;
            hierarchy.targetPackage = targetPackage;
            return true;
        }
        if (op.equals("warmup_step") && request.optString("step").equals("startup_dialogs")) {
            androidx.test.uiautomator.UiDevice device = androidx.test.uiautomator.UiDevice.getInstance(this);
            int attempts=request.optInt("outerAttempt",0);
            if(request.has("resumeMandatory")){
                try {
                    if(!StartupConsent.mandatory(consentScreen(device),request.getInt("resumeMandatory")))return false;
                    attempts++;
                } catch(StartupConsent.ScrollOnHost scroll){
                    return new JSONObject().put("mandatoryScroll",scroll.next).put("outerAttempt",attempts);
                }
            }
            java.util.regex.Pattern deny = java.util.regex.Pattern.compile("^.*:id/permission_deny(_and_dont_ask_again)?_button$");
            java.util.regex.Pattern prompt = java.util.regex.Pattern.compile("(?i)Not now|暂不|Не сейчас|Nanti saja|Не зараз|Got it|知道了|Понятно|Mengerti|Зрозуміло|Next|下一步|Далее|Berikutnya|Далі|Done|完成|Готово|Selesai|Skip|跳过|Пропустить|Lewati|Пропустити|Allow|允许|Разрешить|Izinkan|Дозволити|OK|确定|ОК|Cancel|取消|Отмена|Batal|Скасувати|Close|关闭|Закрыть|Tutup|Закрити|Get started|开始|Начать|Mulai|Почати|Agree|同意|Принять|Setuju|Погодитися|Continue|继续|Продолжить|Lanjutkan|Продовжити|Allow all cookies|允许所有 Cookie|Разрешить все файлы cookie|Izinkan semua cookie|Дозволити всі файли cookie|Save|保存|Сохранить|Simpan|Зберегти");
            for(;;attempts++) {
                if ("com.android.settings".equals(device.getCurrentPackageName())) {
                    if("trial".equals(request.optString("value")))throw new IOException("Testing stopped: system settings");
                    if(!device.pressBack())break;
                    SystemClock.sleep(2000);
                    continue;
                }
                if(attempts>=12)break;
                if(containsLabel(device,"We suspended your account","我们已暂停你的账号","Мы заблокировали ваш аккаунт","Kami menangguhkan akun kamu","Ми призупинили ваш акаунт") && containsLabel(device,"What this means","这意味着什么","Что это значит","Apa artinya ini","Що це означає") && containsLabel(device,"Appeal","申诉","Подать апелляцию","Ajukan banding","Подати апеляцію")) {
                    throw new IOException("Instagram account suspended: detected appeal screen after login");
                }
                StartupConsent.Screen choices=consentScreen(device);
                if(StartupConsent.isChoiceScreen(choices)) {
                    if("trial".equals(request.optString("value")))throw new IOException("Test halted: Consent screen");
                    boolean mandatory=choices.contains(StartupConsent.MANDATORY);
                    try {
                        boolean handled=StartupConsent.handle(choices);
                        if(mandatory && handled)continue;
                        return handled;
                    } catch(StartupConsent.ScrollOnHost scroll){
                        return new JSONObject().put("mandatoryScroll",scroll.next).put("outerAttempt",attempts);
                    }
                }
                if(containsLabel(device,"Join Instagram","加入 Instagram","Присоединяйтесь к Instagram","Gabung ke Instagram","Приєднатися до Instagram") || containsLabel(device,"I already have a profile","У меня уже есть профиль","我已有主页","Saya sudah punya profil","У мене вже є профіль","I already have an account","У меня уже есть аккаунт","我已有账号","Saya sudah punya akun","У мене вже є акаунт")) {
                    if("trial".equals(request.optString("value")))throw new IOException("Test stopped: registration");
                    if(!chooseExistingProfile(device))break;
                    continue;
                }
                if(containsLabel(device,"Set up on new device","在新设备上设置","Настройка на новом устройстве","Siapkan di perangkat baru","Налаштування на новому пристрої")) {
                    if("trial".equals(request.optString("value")))throw new IOException("Test halted: dialog discovered");
                    if(!device.pressBack())break;
                    SystemClock.sleep(2000);
                    continue;
                }
                if(containsLabel(device,"What happened","发生了什么","Что произошло","Apa yang terjadi","Що сталося","We added a restriction to your account","我们对你的账号添加了限制","Мы добавили ограничение для вашего аккаунта","Kami menambahkan pembatasan ke akun kamu","Ми додали обмеження для вашого акаунта")){
                    if("trial".equals(request.optString("value")))throw new IOException("Trial Stopped: Account Limitation");
                    androidx.test.uiautomator.UiObject2 cancel=device.findObject(androidx.test.uiautomator.By.desc(java.util.regex.Pattern.compile("Cancel|取消|Отмена|Batal|Скасувати")));
                    if(cancel==null)break;
                    cancel.click(); continue;
                }
                androidx.test.uiautomator.UiObject2 button = device.wait(androidx.test.uiautomator.Until.findObject(androidx.test.uiautomator.By.res(deny)), 2000L);
                boolean permission=button!=null;
                if (button == null) button = device.wait(androidx.test.uiautomator.Until.findObject(androidx.test.uiautomator.By.text(prompt)), 5000L);
                if (button == null) break;
                if ("trial".equals(request.optString("value"))) throw new IOException("Test halted: dialog discovered");
                button.click();
                SystemClock.sleep(permission ? 1000 : 3000);
            }
            return true;
        }
        if(op.equals("warmup_activity")) return currentActivity(ui);
        if(op.equals("warmup_hierarchy")) {
            String operation = request.getString("operation");
            if (operation.equals("available")) {
                try {
                    return ui.getServiceInfo() != null && (ui.getServiceInfo().getCapabilities()
                            & android.accessibilityservice.AccessibilityServiceInfo.CAPABILITY_CAN_RETRIEVE_WINDOW_CONTENT) != 0;
                } catch (RuntimeException unavailable) { return false; }
            }
            androidx.test.uiautomator.UiDevice device = androidx.test.uiautomator.UiDevice.getInstance(this);
            switch(operation) {
                case "snapshot": return hierarchy.refresh(device);
                case "clear": hierarchy.clear(); return true;
                case "match": return hierarchy.matches(device, request.getString("marker"), request.getBoolean("fresh"));
                default: throw new IOException("Unknown Hierarchy Operation");
            }
        }
        if(op.equals("warmup_size")) {
            androidx.test.uiautomator.UiDevice device = androidx.test.uiautomator.UiDevice.getInstance(this);
            return new JSONArray().put(device.getDisplayWidth()).put(device.getDisplayHeight());
        }
        if(op.equals("warmup_swipe")) {
            androidx.test.uiautomator.UiDevice device=androidx.test.uiautomator.UiDevice.getInstance(this);
            if (request.optBoolean("reelsOnly")) {
                AccessibilityNodeInfo window = ui.getRootInActiveWindow();
                if (window == null) throw new IOException("Test stopped: no active window");
                try {
                    if (!targetPackage.contentEquals(String.valueOf(window.getPackageName()))
                            || hasId(window,"layout_comment_thread_edittext") || hasId(window,"bottom_sheet_container")
                            || (!hasId(window,"clips_caption_component") && !selectedId(window,"clips_tab"))) {
                        throw new IOException("Test stopped: Reels screen changed");
                    }
                    checkScreen(ui,window,true);
                } finally { window.recycle(); }
            }
            JSONArray path=request.getJSONArray("points");
            android.graphics.Point[] points=new android.graphics.Point[path.length()];
            for(int i=0;i<points.length;i++){
                JSONArray point=path.getJSONArray(i);
                points[i]=new android.graphics.Point(point.getInt(0),point.getInt(1));
            }
            return device.swipe(points,request.getInt("steps"));
        }
        AccessibilityNodeInfo root=ui.getRootInActiveWindow();
        if(root==null) throw new IOException("No active window");
        try {
            if (op.equals("warmup_step") && request.optString("step").equals("check_screen")) return checkScreen(ui,root,request.optString("value").equals("trial"));
            if(!targetPackage.contentEquals(String.valueOf(root.getPackageName())))
                throw new IOException("The active window does not belong to Instagram");
            if(op.equals("warmup_switch")) return switchStep(request.getString("username"),request.getString("phase"));
            if(op.equals("warmup_open")) {
                if(hasId(root,"bottom_sheet_container")){back(ui);return false;}
                java.util.List<AccessibilityNodeInfo> tabs=root.findAccessibilityNodeInfosByViewId(targetPackage+":id/clips_tab");
                try{for(AccessibilityNodeInfo tab:tabs)if(tapNode(tab))return true;}
                finally{for(AccessibilityNodeInfo tab:tabs)tab.recycle();}
                if(hasId(root,"clips_caption_component") || hasId(root,"action_bar_search_edit_text"))back(ui);
                return false;
            }
            if(op.equals("warmup_step"))return step(ui,root,request);
            if(op.equals("warmup_interact")){
                JSONObject outcome=new JSONObject();
                if(request.optBoolean("like"))outcome.put("like",xpathClick(ui,"like_button",request.optBoolean("fresh")));
                if(request.optBoolean("follow")) {
                    boolean clicked = xpathClick(ui,"inline_follow_button",request.optBoolean("fresh"));
                    outcome.put("follow",clicked);
                    if (clicked) {
                        androidx.test.uiautomator.UiDevice device = androidx.test.uiautomator.UiDevice.getInstance(this);
                        androidx.test.uiautomator.UiObject2 ok = device.wait(androidx.test.uiautomator.Until.findObject(androidx.test.uiautomator.By.text("OK")),5000L);
                        if (ok != null) ok.click();
                        if (device.wait(androidx.test.uiautomator.Until.hasObject(androidx.test.uiautomator.By.text("Collaborators")),5000L)) back(ui);
                    }
                }
                return outcome;
            }
            throw new IOException("Unknown heating operation");
        }finally{root.recycle();}
    }
    private boolean xpathClick(UiAutomation ui,String id,boolean fresh) throws Exception {
        androidx.test.uiautomator.UiDevice device=androidx.test.uiautomator.UiDevice.getInstance(this);
        android.graphics.Rect bounds=hierarchy.bounds(device,targetPackage+":id/"+id,fresh);
        return tapBounds(ui,bounds);
    }
    private boolean tapBounds(UiAutomation ui,android.graphics.Rect bounds) {
        if(bounds==null || bounds.centerX()<0 || bounds.centerY()<0)return false;
        java.util.concurrent.ThreadLocalRandom random=java.util.concurrent.ThreadLocalRandom.current();
        int x=Math.max(0,bounds.centerX()+random.nextInt(11)-5);
        int y=Math.max(0,bounds.centerY()+random.nextInt(11)-5);
        long down=SystemClock.uptimeMillis();
        send(ui,down,MotionEvent.ACTION_DOWN,x,y);
        SystemClock.sleep(70+random.nextInt(61));
        return send(ui,down,MotionEvent.ACTION_UP,x,y);
    }
    private Object switchStep(String username,String phase) {
        androidx.test.uiautomator.UiDevice device=androidx.test.uiautomator.UiDevice.getInstance(this);
        String name=java.util.regex.Pattern.quote(username.trim().replaceFirst("^@",""));
        java.util.regex.Pattern user=java.util.regex.Pattern.compile("(?i)^\\s*@?"+name+"\\s*$");
        java.util.regex.Pattern desc=java.util.regex.Pattern.compile("(?i)^\\s*@?"+name+"(,.*)?\\s*$");
        androidx.test.uiautomator.BySelector profile=androidx.test.uiautomator.By.res(targetPackage,"profile_tab");
        androidx.test.uiautomator.BySelector sheet=androidx.test.uiautomator.By.res(targetPackage,"recycler_view_container_id");
        switch(phase){
            case "check_name": return isCurrentUser(device,user);
            case "open_after_switch": {
                androidx.test.uiautomator.UiObject2 tab=device.wait(androidx.test.uiautomator.Until.findObject(profile),10000L);
                if(tab==null)return false;
                tab.click();
                return true;
            }
            case "verify": {
                androidx.test.uiautomator.UiObject2 tab=device.wait(androidx.test.uiautomator.Until.findObject(profile),5000L);
                if(tab==null)return false;
                tab.click();return isCurrentUser(device,user);
            }
            case "home":return returnToFeed(device);
            case "profile": {
                androidx.test.uiautomator.UiObject2 tab=device.findObject(profile);
                if(tab==null)return false;
                tab.longClick();
                for(String id:new String[]{"action_bar_title_chevron","action_bar_title"}){
                    if(device.wait(androidx.test.uiautomator.Until.hasObject(androidx.test.uiautomator.By.res(targetPackage,"recycler_view_container_id").hasDescendant(androidx.test.uiautomator.By.clickable(true))),2000L))return true;
                    androidx.test.uiautomator.UiObject2 title=device.findObject(androidx.test.uiautomator.By.res(targetPackage,id));
                    if(title!=null)title.click();
                }
                return device.hasObject(sheet.hasDescendant(androidx.test.uiautomator.By.clickable(true)));
            }
            case "settings": {
                androidx.test.uiautomator.UiObject2 tab=device.findObject(profile);if(tab==null)return false;tab.click();
                androidx.test.uiautomator.UiObject2 options=device.findObject(androidx.test.uiautomator.By.desc(java.util.regex.Pattern.compile("Options|Параметры|Настройки|Opsi|选项|Параметри")));
                if(options==null)options=device.findObject(androidx.test.uiautomator.By.res(targetPackage,"action_bar_button_settings"));
                if(options==null)return false; options.click();
                androidx.test.uiautomator.UiObject2 menu=device.findObject(androidx.test.uiautomator.By.text(java.util.regex.Pattern.compile("Settings and activity|Settings and privacy|Settings|Настройки и действия|Настройки и конфиденциальность|Настройки")));
                if(menu!=null)menu.click();
                return true;
            }
            case "sheet_open":return device.hasObject(sheet.hasDescendant(androidx.test.uiautomator.By.clickable(true)));
            case "dismiss": {
                androidx.test.uiautomator.UiObject2 dismiss=device.wait(androidx.test.uiautomator.Until.findObject(androidx.test.uiautomator.By.desc("Dismiss")),2000L);
                if(dismiss==null)return false;
                dismiss.click();return true;
            }
            case "count":{
                androidx.test.uiautomator.UiObject2 list=device.findObject(sheet);
                if(list==null)return 0;
                int count=0;
                for(androidx.test.uiautomator.UiObject2 item:list.findObjects(androidx.test.uiautomator.By.clickable(true))){
                    String label=item.getContentDescription();
                    if(label==null || label.trim().isEmpty())label=item.getText();
                    if(label==null || label.trim().isEmpty())continue;
                    boolean account=true;
                    for(String excluded:new String[]{"Add Instagram account","Go to Accounts Center","Your Facebook profile","Add Facebook profile","Accounts Center"})
                        if(label.startsWith(excluded)){account=false;break;}
                    if(account)count++;
                }
                return count;
            }
            case "select":{
                androidx.test.uiautomator.UiObject2 row=device.findObject(androidx.test.uiautomator.By.text(username));
                if(row==null)row=device.findObject(androidx.test.uiautomator.By.text(user));
                if(row==null)row=device.findObject(androidx.test.uiautomator.By.desc(desc));
                if(row==null)return false;
                row.click();return true;
            }
            default: return false;
        }
    }
    private boolean isCurrentUser(androidx.test.uiautomator.UiDevice device,java.util.regex.Pattern username) {
        if (device.wait(androidx.test.uiautomator.Until.hasObject(androidx.test.uiautomator.By.text(username)),5000L)) return true;
        androidx.test.uiautomator.UiObject2 title=device.findObject(androidx.test.uiautomator.By.res(targetPackage,"action_bar_title"));
        return title!=null && ((title.getText()!=null && username.matcher(title.getText()).matches())
            || (title.getContentDescription()!=null && username.matcher(title.getContentDescription()).matches()));
    }
    private boolean returnToFeed(androidx.test.uiautomator.UiDevice device) {
        androidx.test.uiautomator.UiObject2 home=device.findObject(androidx.test.uiautomator.By.res(targetPackage,"feed_tab"));
        if(home==null)return false;
        home.click();
        return true;
    }
    private Object step(UiAutomation ui, AccessibilityNodeInfo root, JSONObject request) throws Exception {
        String step=request.getString("step");
        switch(step){
            case "back": return back(ui);
            case "clear_cache": hierarchy.clear();return true;
            case "home_language": {
                if (hierarchy.setLanguage(request.optString("value"))) return true;
                androidx.test.uiautomator.UiDevice device=androidx.test.uiautomator.UiDevice.getInstance(this);
                for (int attempt=0; attempt<3; attempt++) {
                    if (attempt>0) SystemClock.sleep(2000);
                    try { if (hierarchy.detectLanguage(device,targetPackage)) return true; }
                    catch (IOException | org.xmlpull.v1.XmlPullParserException ignored) { /* another tree is requested on retry */ }
                }
                return false;
            }
            case "for_you": {
                androidx.test.uiautomator.UiDevice device=androidx.test.uiautomator.UiDevice.getInstance(this);
                androidx.test.uiautomator.UiObject2 tab = device.wait(androidx.test.uiautomator.Until.findObject(
                        androidx.test.uiautomator.By.res(targetPackage,"clips_tab")), 10000L);
                if(tab != null) {
                    android.graphics.Rect bounds;
                    try {
                        bounds = tab.getVisibleBounds();
                    } catch (androidx.test.uiautomator.StaleObjectException stale) {
                        androidx.test.uiautomator.UiSelector selector =
                                new androidx.test.uiautomator.UiSelector().resourceId(targetPackage + ":id/clips_tab");
                        bounds = device.findObject(selector).getBounds();
                    }
                    java.util.concurrent.ThreadLocalRandom random = java.util.concurrent.ThreadLocalRandom.current();
                    float x = 0.3f + random.nextFloat() * 0.4f;
                    float y = 0.3f + random.nextFloat() * 0.4f;
                    return device.click(bounds.left + (int)(bounds.width() * x), bounds.top + (int)(bounds.height() * y));
                }
                android.graphics.Rect fallback = hierarchy.bounds(device, targetPackage+":id/clips_tab");
                return fallback != null && !fallback.isEmpty() && device.click(fallback.centerX(), fallback.centerY());
            }
            case "check_screen":return checkScreen(ui,root,request.optString("value").equals("trial"));
            case "save": {
                if(saved(root))return "saved";
                if(clickSave(root))return "verify";
                return "missing";
            }
            case "save_more": return label(root,true,"More","Ещё","Еще","Більше","Lainnya","更多") || clickId(root,"media_option_button");
            case "saved":return saved(root) || savedText(root);
            case "save_menu": {
                if(label(root,false,UNSAVE))return "already";
                return label(root,true,SAVE) ? "saved" : false;
            }
            case "menu_closed": return !hasId(root,"bottom_sheet_container");
            case "menu_close": return !hasId(root,"bottom_sheet_container") || back(ui);
            case "caption": {
                androidx.test.uiautomator.UiDevice device = androidx.test.uiautomator.UiDevice.getInstance(this);
                return hierarchy.caption(device, "fresh".equals(request.optString("value")));
            }
            case "comments_open":return clickId(root,"comment_button");
            case "reply": {
                androidx.test.uiautomator.UiDevice device=androidx.test.uiautomator.UiDevice.getInstance(this);
                androidx.test.uiautomator.UiObject2 item=device.wait(androidx.test.uiautomator.Until.findObject(androidx.test.uiautomator.By.text("Reply")),5000L);
                if(item==null)return false;
                item.click();return true;
            }
            case "search_text":
            case "comment_text_exact":
            case "comment_text": {
                boolean search=step.equals("search_text");
                String id=targetPackage+":id/"+(search?"action_bar_search_edit_text":"layout_comment_thread_edittext");
                java.util.regex.Pattern pattern=java.util.regex.Pattern.compile(java.util.regex.Pattern.quote(id)+(step.equals("comment_text")?".*":""));
                androidx.test.uiautomator.UiDevice device=androidx.test.uiautomator.UiDevice.getInstance(this);
                androidx.test.uiautomator.UiObject2 editor=device.wait(androidx.test.uiautomator.Until.findObject(androidx.test.uiautomator.By.res(pattern)),5000L);
                if(editor==null)return false;
                editor.click();
                if(!search)SystemClock.sleep(2000L);
                String value=android.util.Base64.encodeToString(request.getString("value").getBytes(StandardCharsets.UTF_8),android.util.Base64.NO_WRAP);
                try (ParcelFileDescriptor fd=ui.executeShellCommand("am broadcast -a MATRIH_SIMULATE_TYPING -p local.matrih.plus --es text "+value);
                     BufferedReader lines=new BufferedReader(new InputStreamReader(new ParcelFileDescriptor.AutoCloseInputStream(fd),StandardCharsets.UTF_8))) {
                    while(lines.readLine()!=null) { /* wait for delivery to the keyboard */ }
                    return true;
                }

            }
            case "comment_post":
                return clickId(root,"layout_comment_thread_post_button_icon");
            case "comments_closed":return !hasId(root,"layout_comment_thread_edittext");
            case "comments_close":
                if(hasId(root,"layout_comment_thread_edittext"))return back(ui);
                return true;
            case "reels_title":{
                androidx.test.uiautomator.UiDevice device=androidx.test.uiautomator.UiDevice.getInstance(this);
                androidx.test.uiautomator.UiObject2 title=device.wait(androidx.test.uiautomator.Until.findObject(androidx.test.uiautomator.By.clazz("android.widget.TextView").text("Reels")),5000L);
                if(title==null)return false;
                title.click();return true;
            }
            case "following": {
                androidx.test.uiautomator.UiDevice device=androidx.test.uiautomator.UiDevice.getInstance(this);
                androidx.test.uiautomator.UiObject2 item=device.wait(androidx.test.uiautomator.Until.findObject(androidx.test.uiautomator.By.text(hierarchy.following)),5000L);
                if(item==null)return false;
                item.click();return true;
            }
            case "search_tab":return clickId(root,"search_tab");
            case "search_submit": {
                try (ParcelFileDescriptor fd=ui.executeShellCommand("am broadcast -a ADB_EDITOR_CODE -p local.matrih.plus --ei code 62");
                     BufferedReader lines=new BufferedReader(new InputStreamReader(new ParcelFileDescriptor.AutoCloseInputStream(fd),StandardCharsets.UTF_8))) {
                    while (lines.readLine()!=null) { /* wait for the ordered broadcast */ }
                }
                return true;
            }
            case "search_button":
            case "search_label": {
                androidx.test.uiautomator.UiDevice device=androidx.test.uiautomator.UiDevice.getInstance(this);
                androidx.test.uiautomator.BySelector selector=androidx.test.uiautomator.By.text("Reels");
                if(step.equals("search_button"))selector.clazz("android.widget.Button");
                androidx.test.uiautomator.UiObject2 item=device.wait(androidx.test.uiautomator.Until.findObject(selector),Long.parseLong(request.getString("value")));
                if(item==null)return false;
                item.click();return true;
            }
            case "search_image": {
                androidx.test.uiautomator.UiDevice device=androidx.test.uiautomator.UiDevice.getInstance(this);
                androidx.test.uiautomator.UiObject2 image=device.wait(androidx.test.uiautomator.Until.findObject(androidx.test.uiautomator.By.res(targetPackage,request.getString("value"))),5000L);
                if(image==null)return false;
                image.click();return true;
            }
            case "is_reel_trial":
                checkScreen(ui,root,true);
            case "is_reel":return !hasId(root,"bottom_sheet_container") && (hasId(root,"clips_caption_component") || selectedId(root,"clips_tab"));
            case "search_result": {
                androidx.test.uiautomator.UiDevice device=androidx.test.uiautomator.UiDevice.getInstance(this);
                androidx.test.uiautomator.BySelector result=androidx.test.uiautomator.By.res(targetPackage,"layout_container").hasParent(androidx.test.uiautomator.By.res(targetPackage,"recycler_view"));
                androidx.test.uiautomator.UiObject2 item=device.wait(androidx.test.uiautomator.Until.findObject(result),10000L);
                if(item==null)return false;
                item.click();return true;
            }
            default:throw new IOException("Unknown step of warming up");
        }
    }
    private String currentActivity(UiAutomation ui) throws IOException {

        try (ParcelFileDescriptor descriptor = ui.executeShellCommand("dumpsys activity activities");
                BufferedReader reader = new BufferedReader(new InputStreamReader(
                        new ParcelFileDescriptor.AutoCloseInputStream(descriptor), StandardCharsets.UTF_8))) {
            String line;
            while ((line = reader.readLine()) != null) {
                if (line.contains("mResumedActivity") || line.contains("topResumedActivity") || line.contains("ResumedActivity:")) {
                    java.util.regex.Matcher component = java.util.regex.Pattern.compile("([A-Za-z0-9_.]+/[A-Za-z0-9_.$]+)").matcher(line);
                    if (component.find()) return component.group(1);
                }
            }
        }
        return "";
    }
    private boolean checkScreen(UiAutomation ui, AccessibilityNodeInfo root, boolean trial) throws IOException {
        String current = currentActivity(ui);
        if (!current.startsWith(targetPackage+"/")) {
            if (trial) throw new IOException("Test halted: Another appendix");
            Intent launch = new Intent().setComponent(new ComponentName(targetPackage,"com.instagram.mainactivity.LauncherActivity")).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK);
            getTargetContext().startActivity(launch);
        }
        String component = current.startsWith(targetPackage+"/") ? current.substring(targetPackage.length()) : current;
        if (component.equals("/.activity.MainTabActivity") || component.equals("/com.instagram.mainactivity.InstagramMainActivity")
                || component.equals("/com.instagram.android.activity.MainTabActivity") || component.equals("/com.instagram.clips.viewer.ClipsViewerActivity")
                || component.contains("MainActivity") || component.contains("ClipsViewerActivity")) return true;
        if (trial) throw new IOException("The trial stopped: another Activity");
        if (component.equals("/com.instagram.search.activity.SearchActivity")) {
            androidx.test.uiautomator.UiDevice device = androidx.test.uiautomator.UiDevice.getInstance(this);
            androidx.test.uiautomator.UiSelector list = new androidx.test.uiautomator.UiSelector().packageName(targetPackage).resourceId(targetPackage+":id/recycler_view");
            androidx.test.uiautomator.UiObject child = device.findObject(list.childSelector(new androidx.test.uiautomator.UiSelector().className("android.widget.FrameLayout").index(0)));
            try {
                if (child.waitForExists(5000) && child.click()) return true;
                java.util.List<AccessibilityNodeInfo> lists = root.findAccessibilityNodeInfosByViewId(targetPackage+":id/recycler_view");
                try {
                    for (AccessibilityNodeInfo parent:lists) {
                        AccessibilityNodeInfo first = parent.getChildCount()==0 ? null : parent.getChild(0);
                        if (first==null) continue;
                        try { if ("android.widget.FrameLayout".contentEquals(first.getClassName())) return tapNode(first); }
                        finally {first.recycle();}
                    }
                } finally { for (AccessibilityNodeInfo parent:lists) parent.recycle(); }
                return false;
            }
            catch (androidx.test.uiautomator.UiObjectNotFoundException missing) { return false; }
        }
        return back(ui);
    }
    private boolean textNode(AccessibilityNodeInfo root,String className,String... choices){
        for(String text:choices){
            java.util.List<AccessibilityNodeInfo> nodes=root.findAccessibilityNodeInfosByText(text);
            try{
                for(AccessibilityNodeInfo node:nodes)if(text.contentEquals(String.valueOf(node.getText()))
                        && (className==null || className.contentEquals(String.valueOf(node.getClassName()))))return tapNode(node);
            }finally{for(AccessibilityNodeInfo node:nodes)node.recycle();}
        }
        return false;
    }
    private static final String[] SAVE={"Save","Сохранить","Зберегти","Simpan","保存"};
    private static final String[] UNSAVE={"Unsave","Remove from saved","Удалить из сохранённых","Удалить из сохранённого","Удалить из сохраненного","Видалити зі збереженого","Batal simpan","取消收藏"};
    private static final String[] SAVED={"Saved","Сохранённое","Сохранено","Збережене","Tersimpan","已保存"};
    private boolean savedText(AccessibilityNodeInfo root){
        for(String text:SAVED)if(hasText(root,text))return true;
        return false;
    }
    private boolean saved(AccessibilityNodeInfo root){
        java.util.List<AccessibilityNodeInfo> nodes=root.findAccessibilityNodeInfosByViewId(targetPackage+":id/save_button");
        try{
            for(AccessibilityNodeInfo node:nodes){
                String desc=String.valueOf(node.getContentDescription());
                if(node.isSelected() || node.isChecked() || java.util.Arrays.asList(UNSAVE).contains(desc)
                        || java.util.Arrays.asList(SAVED).contains(desc))return true;
            }
            return false;
        }finally{for(AccessibilityNodeInfo node:nodes)node.recycle();}
    }
    private boolean clickSave(AccessibilityNodeInfo root){
        java.util.List<AccessibilityNodeInfo> nodes=root.findAccessibilityNodeInfosByViewId(targetPackage+":id/save_button");
        try{
            for(AccessibilityNodeInfo node:nodes)if(!node.isSelected() && !node.isChecked() &&
                    java.util.Arrays.asList(SAVE).contains(String.valueOf(node.getContentDescription())))return tapNode(node);
            return false;
        }finally{for(AccessibilityNodeInfo node:nodes)node.recycle();}
    }
    private java.util.List<AccessibilityNodeInfo> fields(AccessibilityNodeInfo root,String id){
        if(!id.equals("layout_comment_thread_edittext"))return root.findAccessibilityNodeInfosByViewId(targetPackage+":id/"+id);
        java.util.List<AccessibilityNodeInfo> result=new java.util.ArrayList<>();
        collectFields(root,targetPackage+":id/"+id,result,0);
        return result;
    }
    private void collectFields(AccessibilityNodeInfo node,String prefix,java.util.List<AccessibilityNodeInfo> out,int depth){
        String id=node.getViewIdResourceName();
        if(id!=null && id.startsWith(prefix))out.add(AccessibilityNodeInfo.obtain(node));
        if(depth>=64)return;
        for(int i=0;i<node.getChildCount();i++){
            AccessibilityNodeInfo child=node.getChild(i);
            if(child!=null)try{collectFields(child,prefix,out,depth+1);}finally{child.recycle();}
        }
    }
    private boolean tapNode(AccessibilityNodeInfo node){
        if(!node.isVisibleToUser() || !node.isEnabled())return false;
        if(node.performAction(AccessibilityNodeInfo.ACTION_CLICK))return true;
        android.graphics.Rect bounds=new android.graphics.Rect();node.getBoundsInScreen(bounds);
        if(bounds.isEmpty())return false;
        long now=SystemClock.uptimeMillis();
        boolean down=send(getUiAutomation(),now,MotionEvent.ACTION_DOWN,bounds.centerX(),bounds.centerY());
        return send(getUiAutomation(),now,MotionEvent.ACTION_UP,bounds.centerX(),bounds.centerY()) && down;
    }
    private boolean fieldContains(AccessibilityNodeInfo root,String id,String value){
        java.util.List<AccessibilityNodeInfo> nodes=fields(root,id);
        try{for(AccessibilityNodeInfo n:nodes)if(value.contentEquals(String.valueOf(n.getText())))return true;return false;}
        finally{for(AccessibilityNodeInfo n:nodes)n.recycle();}
    }
    private boolean setText(AccessibilityNodeInfo root,String id,String value){
        java.util.List<AccessibilityNodeInfo> nodes=fields(root,id);
        try{
            Bundle args=new Bundle();args.putCharSequence(AccessibilityNodeInfo.ACTION_ARGUMENT_SET_TEXT_CHARSEQUENCE,value);
            for(AccessibilityNodeInfo node:nodes)if(node.isVisibleToUser() && node.isEditable())return node.performAction(AccessibilityNodeInfo.ACTION_SET_TEXT,args);
            return false;
        }finally{for(AccessibilityNodeInfo n:nodes)n.recycle();}
    }
    private boolean back(UiAutomation ui){return key(ui,KeyEvent.KEYCODE_BACK);}
    private boolean key(UiAutomation ui,int code){
        long now=SystemClock.uptimeMillis();
        boolean down=ui.injectInputEvent(new KeyEvent(now,now,KeyEvent.ACTION_DOWN,code,0),true);
        return ui.injectInputEvent(new KeyEvent(now,SystemClock.uptimeMillis(),KeyEvent.ACTION_UP,code,0),true) && down;
    }
    private boolean label(AccessibilityNodeInfo root,boolean click,String... labels){
        for(String wanted:labels){
            java.util.List<AccessibilityNodeInfo> nodes=root.findAccessibilityNodeInfosByText(wanted);
            try{
                for(AccessibilityNodeInfo node:nodes){
                    if(!node.isVisibleToUser() || !(wanted.contentEquals(String.valueOf(node.getText())) ||
                            wanted.contentEquals(String.valueOf(node.getContentDescription()))))continue;
                    if(!click || tapNode(node))return true;
                }
            }finally{for(AccessibilityNodeInfo node:nodes)node.recycle();}
        }
        return false;
    }
    private boolean hasText(AccessibilityNodeInfo root,String text){
        java.util.List<AccessibilityNodeInfo> nodes=root.findAccessibilityNodeInfosByText(text);
        try{for(AccessibilityNodeInfo n:nodes)if(text.contentEquals(String.valueOf(n.getText())))return true;return false;}
        finally{for(AccessibilityNodeInfo n:nodes)n.recycle();}
    }
    private boolean hasId(AccessibilityNodeInfo root,String id){
        java.util.List<AccessibilityNodeInfo> nodes=fields(root,id);
        try{return !nodes.isEmpty();}finally{for(AccessibilityNodeInfo n:nodes)n.recycle();}
    }
    private boolean selectedId(AccessibilityNodeInfo root,String id){
        java.util.List<AccessibilityNodeInfo> nodes=root.findAccessibilityNodeInfosByViewId(targetPackage+":id/"+id);
        try{for(AccessibilityNodeInfo n:nodes)if(n.isSelected()||n.isChecked())return true;return false;}
        finally{for(AccessibilityNodeInfo n:nodes)n.recycle();}
    }
    private boolean clickId(AccessibilityNodeInfo root,String id){
        java.util.List<AccessibilityNodeInfo> nodes=root.findAccessibilityNodeInfosByViewId(targetPackage+":id/"+id);
        try{
            for(AccessibilityNodeInfo n:nodes){
                if(!n.isVisibleToUser() || !n.isEnabled() || n.isSelected() || n.isChecked())continue;
                if(tapNode(n))return true;
            }
            return false;
        }finally{for(AccessibilityNodeInfo n:nodes)n.recycle();}
    }
    private JSONObject describe(AccessibilityNodeInfo node,int depth) throws JSONException {
        JSONObject o = new JSONObject(); android.graphics.Rect bounds = new android.graphics.Rect();
        node.getBoundsInScreen(bounds); o.put("bounds",bounds.flattenToString());
        o.put("id",node.getViewIdResourceName()); o.put("class",node.getClassName());
        if (!node.isPassword()) o.put("text",node.getText());
        o.put("description",node.getContentDescription()); o.put("clickable",node.isClickable());
        JSONArray children = new JSONArray();
        if (depth < 64) for (int i=0;i<node.getChildCount();i++) {
            AccessibilityNodeInfo child = node.getChild(i);
            if (child != null) try { children.put(describe(child,depth+1)); } finally { child.recycle(); }
        }
        return o.put("children",children);
    }
    private boolean send(UiAutomation ui,long down,int action,float x,float y) {
        MotionEvent e = MotionEvent.obtain(down,SystemClock.uptimeMillis(),action,x,y,0);
        e.setSource(InputDevice.SOURCE_TOUCHSCREEN);
        try { return ui.injectInputEvent(e,true); } finally { e.recycle(); }
    }
}
