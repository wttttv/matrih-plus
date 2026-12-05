package local.matrih.plus.test;

import android.app.UiAutomation;
import android.graphics.Rect;
import android.os.Build;
import android.os.Bundle;
import android.os.SystemClock;
import android.view.accessibility.AccessibilityNodeInfo;
import android.view.accessibility.AccessibilityWindowInfo;
import java.io.IOException;
import java.util.ArrayList;
import java.util.HashMap;
import java.util.List;
import java.util.Map;
import org.json.JSONObject;

final class SelectedCommentsPhone implements SelectedComments.Screen {
    private final UiAutomation automation;
    private final String pkg;
    private final Integer windowId;
    private final java.util.function.BooleanSupplier scopeGuard;
    private final java.util.function.BooleanSupplier finalActivityGuard;

    SelectedCommentsPhone(UiAutomation automation, String pkg) {
        this(automation,pkg,null,()->true);
    }

    SelectedCommentsPhone(UiAutomation automation, String pkg, Integer windowId, java.util.function.BooleanSupplier scopeGuard) {
        this(automation,pkg,windowId,scopeGuard,null);
    }

    SelectedCommentsPhone(UiAutomation automation, String pkg, Integer windowId, java.util.function.BooleanSupplier scopeGuard,
                          java.util.function.BooleanSupplier finalActivityGuard) {
        this.automation=automation;
        this.pkg=pkg;
        this.windowId=windowId;
        this.scopeGuard=scopeGuard;
        this.finalActivityGuard=finalActivityGuard;
    }

    static String run(UiAutomation automation, String pkg, JSONObject request, FeedPost.Host link) throws Exception {
        SelectedComments.Journal journal = new SelectedComments.Journal() {
            @Override public void selected(String post,String comment) throws Exception {
                requireAck(link.query(new JSONObject().put("event","comment_action_target").put("post",post).put("comment",comment)));
            }
            @Override public String permit(String post, String comment, String operation) throws Exception {
                String value=link.query(new JSONObject().put("event","comment_action_permit")
                    .put("post",post).put("comment",comment).put("operation",operation));
                if (value==null || !(value.equals("duplicate") || value.matches("[a-f0-9-]{36}")))
                    throw new IOException("The Mac didn't allow the action");
                return value;
            }
            @Override public void result(String permit, String outcome) throws Exception {
                requireAck(link.query(new JSONObject().put("event","comment_action_result").put("permit",permit).put("outcome",outcome)));
            }
            @Override public void note(String code) throws Exception {
                requireAck(link.query(new JSONObject().put("event","comment_action_note").put("code",code)));
            }
        };
        String platform=request.getString("platform");
        if (!platform.equals("threads") && !platform.equals("instagram")) throw new IOException("Wrong platform");
        return new SelectedComments(platform.equals("threads"), new SelectedCommentsPhone(automation,pkg),journal,
            request.getString("post"),request.isNull("comment") ? null : request.getString("comment"),
            request.isNull("owner") ? "" : request.getString("owner"))
            .run(request.getBoolean("like"),request.isNull("reply") ? null : request.getString("reply"));
    }

    private static void requireAck(String value) throws IOException {
        if (!"ok".equals(value)) throw new IOException("Mac did not save the result of the action");
    }

    private static String text(CharSequence value) { return value==null ? "" : value.toString(); }

    private static final class Frame {
        final StringBuilder proof = new StringBuilder();
        final Map<String, AccessibilityNodeInfo> nodes = new HashMap<>();
        int visited;
    }

    @Override public SelectedComments.Node root() throws IOException {
        return root(id->false);
    }

    SelectedComments.Node root(java.util.function.Predicate<String> skip) throws IOException {
        AccessibilityNodeInfo root=applicationRoot();
        if (root==null) return null;
        SelectedComments.Node snapshot=snapshot(root,0,"",new Frame(),skip);
        return windowActive(root)?snapshot:null;
    }

    private AccessibilityNodeInfo applicationRoot() {
        AccessibilityNodeInfo root=automation.getRootInActiveWindow();
        if (finalActivityGuard==null) return root;
        if (!windowAndActivityMatch(root)) return null;
        AccessibilityNodeInfo live=automation.getRootInActiveWindow();
        if (!root.equals(live)||!live.refresh()||!windowActive(live)||!finalActivityGuard.getAsBoolean()) return null;
        return live;
    }

    private boolean windowActive(AccessibilityNodeInfo root) {
        if (finalActivityGuard==null) return true;
        if (root==null || windowId==null || windowId!=root.getWindowId()) return false;
        AccessibilityWindowInfo window=root.getWindow();
        return window!=null && window.isActive() && window.getType()==AccessibilityWindowInfo.TYPE_APPLICATION;
    }

    private boolean windowAndActivityMatch(AccessibilityNodeInfo root) {
        return windowActive(root) && (finalActivityGuard==null || finalActivityGuard.getAsBoolean() && windowActive(root));
    }

    // Every visible ancestor participates in the proof, including structural wrappers
    // with no text. A recycled control can preserve its own fields and bounds.
    private void mark(Frame frame, String path, String id, String value, String desc, int window, int row, int collectionRows,
                      Rect bounds, boolean enabled, boolean clickable, boolean editable, boolean scrollable,boolean selected,
                      String hint,boolean showingHint) {
        frame.proof.append(path).append(':').append(window).append(':').append(row).append(':').append(collectionRows).append(':')
            .append(bounds.left).append(',').append(bounds.top).append(',').append(bounds.right).append(',').append(bounds.bottom).append(':')
            .append(enabled).append(':').append(clickable).append(':').append(editable).append(':').append(scrollable).append(':').append(selected)
            .append(':').append(showingHint).append(':');
        for (String field : new String[]{id,value,desc,hint}) frame.proof.append(field.length()).append(':').append(field);
        frame.proof.append('\n');
    }

    private SelectedComments.Node snapshot(AccessibilityNodeInfo node, int level, String path, Frame frame) throws IOException {
        return snapshot(node,level,path,frame,id->false);
    }

    private SelectedComments.Node snapshot(AccessibilityNodeInfo node, int level, String path, Frame frame,
                                           java.util.function.Predicate<String> skip) throws IOException {
        if (node==null || !node.isVisibleToUser() || !pkg.equals(text(node.getPackageName())) ||
                (windowId!=null && node.getWindowId()!=windowId)) return null;
        if (level>48 || ++frame.visited>1800) throw new IOException("Commentary snapshot incomplete");
        String id=text(node.getViewIdResourceName());
        if (skip.test(id)) return null;
        String value=text(node.getText()), desc=text(node.getContentDescription());
        if (finalActivityGuard!=null && id.contains(":id/") && !id.startsWith(pkg+":id/")) return null;
        int window=node.getWindowId();
        AccessibilityNodeInfo.CollectionItemInfo item=node.getCollectionItemInfo();
        int row=item==null ? -1 : item.getRowIndex();
        AccessibilityNodeInfo.CollectionInfo collection=node.getCollectionInfo();
        int collectionRows=collection==null?-1:collection.getRowCount();
        Rect bounds=new Rect();
        node.getBoundsInScreen(bounds);
        boolean enabled=node.isEnabled(), clickable=node.isClickable(), editable=node.isEditable(), scrollable=node.isScrollable();
        boolean selected=node.isSelected()||node.isChecked();
        String hint=editable&&Build.VERSION.SDK_INT>=26?text(node.getHintText()):"";
        boolean showingHint=editable&&Build.VERSION.SDK_INT>=26&&node.isShowingHintText();
        frame.nodes.put(path,node);
        mark(frame,path,id,value,desc,window,row,collectionRows,bounds,enabled,clickable,editable,scrollable,selected,hint,showingHint);
        List<SelectedComments.Node> children=new ArrayList<>();
        for (int i=0; i<node.getChildCount(); i++) {
            SelectedComments.Node child=snapshot(node.getChild(i),level+1,path+"/"+i,frame,skip);
            if (child!=null) children.add(child);
        }
        SelectedComments.Tap tap=clickable && enabled && !bounds.isEmpty() ? () -> {
            AccessibilityNodeInfo ready=boundControl(node,id,value,desc,window,bounds,path,frame);
            if (!ready.isClickable()) throw new SelectedComments.StaleScreen();
            return ready.performAction(AccessibilityNodeInfo.ACTION_CLICK);
        } : null;
        SelectedComments.Tap scroll=scrollable && enabled && !bounds.isEmpty() ? () -> {
            if (finalActivityGuard==null) return unchanged(node,id,value,desc,window,bounds) && node.isScrollable()
                && node.performAction(AccessibilityNodeInfo.ACTION_SCROLL_FORWARD);
            AccessibilityNodeInfo ready=boundControl(node,id,value,desc,window,bounds,path,frame);
            if (!ready.isScrollable()) throw new SelectedComments.StaleScreen();
            return ready.performAction(AccessibilityNodeInfo.ACTION_SCROLL_FORWARD);
        } : null;
        SelectedComments.Input input=enabled && editable ? content -> {
            try {
                AccessibilityNodeInfo ready=boundControl(node,id,value,desc,window,bounds,path,frame);
                if (!ready.isEditable()) return false;
                Bundle args=new Bundle();
                args.putCharSequence(AccessibilityNodeInfo.ACTION_ARGUMENT_SET_TEXT_CHARSEQUENCE,content);
                return ready.performAction(AccessibilityNodeInfo.ACTION_SET_TEXT,args);
            } catch (SelectedComments.StaleScreen changed) { return false; }
        } : null;
        return new SelectedComments.Node(id,value,desc,row,tap,scroll,input,children,selected,hint,showingHint,node,collectionRows);
    }

    private AccessibilityNodeInfo boundControl(AccessibilityNodeInfo node,String id,String value,String desc,
                                                int window,Rect bounds,String path,Frame captured) {
        if (!unchanged(node,id,value,desc,window,bounds) || !scopeGuard.getAsBoolean()) throw new SelectedComments.StaleScreen();
        Frame current=new Frame();
        // Acquire the live tree after the Activity check so the proof and control come together.
        AccessibilityNodeInfo root=applicationRoot();
        if (root==null) throw new SelectedComments.StaleScreen();
        try { snapshot(root,0,"",current); }
        catch (IOException incomplete) { throw new SelectedComments.StaleScreen(); }
        AccessibilityNodeInfo live=current.nodes.get(path);
        if (live==null || !node.equals(live) || !captured.proof.toString().contentEquals(current.proof) ||
                !consistentControl(live,id,value,desc,window,bounds) || !windowActive(root)) throw new SelectedComments.StaleScreen();
        return live;
    }

    private boolean unchanged(AccessibilityNodeInfo node,String id,String value,String desc,int window,Rect bounds) {
        return node.refresh() && consistentControl(node,id,value,desc,window,bounds);
    }

    private boolean consistentControl(AccessibilityNodeInfo node,String id,String value,String desc,int window,Rect bounds) {
        if (!node.isVisibleToUser() || !node.isEnabled() || window!=node.getWindowId() ||
            !pkg.equals(text(node.getPackageName())) || !id.equals(text(node.getViewIdResourceName())) ||
            !value.equals(text(node.getText())) || !desc.equals(text(node.getContentDescription()))) return false;
        Rect fresh=new Rect();
        node.getBoundsInScreen(fresh);
        return bounds.equals(fresh);
    }

    @Override public void pause(long millis) { SystemClock.sleep(millis); }
    @Override public boolean scroll(SelectedComments.Node list) { return list.scroll!=null && list.scroll.click(); }
}
