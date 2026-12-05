package local.matrih.plus.test;

import android.app.UiAutomation;
import android.view.accessibility.AccessibilityNodeInfo;
import java.util.*;
import org.json.JSONObject;

final class ProfileReader {
    interface Tap {boolean at(AccessibilityNodeInfo node);}
    static Object run(UiAutomation ui, JSONObject request, Tap tap) throws Exception {
        String pkg=request.getString("package");
        AccessibilityNodeInfo root=ui.getRootInActiveWindow();
        if(root==null) return new JSONObject().put("wait","No active window");
        try {
            if (!pkg.contentEquals(String.valueOf(root.getPackageName())))
                return new JSONObject().put("wait","The profile app is not in the foreground");
            for (String id : new String[]{"bottom_sheet_container","recycler_view_container_id","alertTitle","login_username","challenge_webview"}) {
                if (visible(root,pkg,id)) return new JSONObject().put("wait","Profile closed or required entry");
            }
            for (String id : new String[]{"alertTitle","parentPanel","buttonPanel"}) {
                if (visible(root,"android",id)) return new JSONObject().put("wait","Profile is blocked by system dialogue");
            }
            if ("threads".equals(request.optString("platform"))) return ThreadsProfileReader.read(root,request,tap);
            if (request.getBoolean("open")) {
                List<AccessibilityNodeInfo> tabs=root.findAccessibilityNodeInfosByViewId(pkg+":id/profile_tab");
                try {
                    for (AccessibilityNodeInfo tab : tabs) if(tab.isVisibleToUser()) {
                        if(tab.performAction(AccessibilityNodeInfo.ACTION_CLICK) || tap.at(tab)) return new JSONObject().put("opened",true);
                        break;
                    }
                } finally { recycle(tabs); }
                return new JSONObject().put("wait","Your profile tab is not available");
            }
            List<AccessibilityNodeInfo> tabs=root.findAccessibilityNodeInfosByViewId(pkg+":id/profile_tab");
            boolean selected=false;
            try { for(AccessibilityNodeInfo tab:tabs) if(tab.isVisibleToUser() && tab.isSelected()) selected=true; }
            finally { recycle(tabs); }
            if (!selected) return new JSONObject().put("wait","Your profile tab is not selected");
            List<List<String>> fields=new ArrayList<>();
            List<AccessibilityNodeInfo> anchors=new ArrayList<>();
            try {
            for(String[] ids:ProfileStats.IDS) {
                int visibleCount=0;
                List<String> values=new ArrayList<>();
                for(String id:ids) {
                    List<AccessibilityNodeInfo> nodes=root.findAccessibilityNodeInfosByViewId(pkg+":id/"+id);
                    try {
                        for(AccessibilityNodeInfo node:nodes) if(node.isVisibleToUser()) {
                            visibleCount++;
                            if(fields.size()>0) anchors.add(AccessibilityNodeInfo.obtain(node));
                            collect(node,values);
                        }
                    }
                    finally { recycle(nodes); }
                }
                if(visibleCount>1) return new JSONObject().put("wait","On the screen a few profile caps");
                fields.add(values);
            }
            String name=ProfileStats.handle(fields.get(0));
            if(name.isEmpty()) return new JSONObject().put("wait","I couldn’t read the username profile");
            if(!name.equalsIgnoreCase(request.getString("username"))) return new JSONObject().put("mismatch",name);
            JSONObject result=new JSONObject();
            String[] keys={"posts","followers","following"}, labels={"публикации","подписчики","подписки"};
            try {
                for(int i=0;i<keys.length;i++) result.put(keys[i],new JSONObject(ProfileStats.metric(fields.get(i+1),labels[i])));
            } catch(IllegalArgumentException e) {return new JSONObject().put("wait",e.getMessage());}
            if(anchors.size()!=3 || !sameHeader(anchors,root,pkg)) return new JSONObject().put("wait","The counters are in different areas of the screen");
            return new JSONObject().put("metrics",result);
            } finally { recycle(anchors); }
        } finally { root.recycle(); }
    }
    // A profile title and bottom tab can be outside the metrics row. Do not
    // combine values from unrelated panels merely because they share a window.
    private static boolean sameHeader(List<AccessibilityNodeInfo> fields, AccessibilityNodeInfo root, String pkg) {
        AccessibilityNodeInfo row=fields.get(0).getParent();
        boolean direct=true;
        while(row!=null) {
            AccessibilityNodeInfo next=null;
            try {
                if(contains(row,fields.get(1)) && contains(row,fields.get(2))) {
                    if(direct && directChild(row,fields.get(1)) && directChild(row,fields.get(2))) return true;
                    String id=row.getViewIdResourceName();
                    boolean header=id!=null && (id.startsWith(pkg+":id/profile_header") || id.startsWith(pkg+":id/row_profile_header"));
                    return header && !row.equals(root) && !visible(row,pkg,"action_bar_title") && !visible(row,pkg,"profile_tab");
                }
                next=row.getParent();
            } finally {row.recycle();}
            direct=false;
            row=next;
        }
        return false;
    }
    private static boolean directChild(AccessibilityNodeInfo row,AccessibilityNodeInfo child) {
        AccessibilityNodeInfo parent=child.getParent();
        if(parent==null) return false;
        try {return row.equals(parent);} finally {parent.recycle();}
    }
    private static boolean contains(AccessibilityNodeInfo row,AccessibilityNodeInfo node) {
        List<AccessibilityNodeInfo> matches=row.findAccessibilityNodeInfosByViewId(node.getViewIdResourceName());
        try {return matches.contains(node);} finally {recycle(matches);}
    }
    private static boolean visible(AccessibilityNodeInfo root,String pkg,String id) {
        List<AccessibilityNodeInfo> nodes=root.findAccessibilityNodeInfosByViewId(pkg+":id/"+id);
        try { for(AccessibilityNodeInfo node:nodes) if(node.isVisibleToUser()) return true; return false; }
        finally {recycle(nodes);}
    }
    private static void collect(AccessibilityNodeInfo node,List<String> values) {
        if (!node.isVisibleToUser()) return;
        for(CharSequence text:new CharSequence[]{node.getText(),node.getContentDescription()})
            if(text!=null) values.add(text.toString());
        for(int i=0;i<node.getChildCount();i++) {
            AccessibilityNodeInfo child=node.getChild(i);
            if(child!=null) try {collect(child,values);} finally {child.recycle();}
        }
    }
    private static void recycle(List<AccessibilityNodeInfo> nodes) {for(AccessibilityNodeInfo node:nodes) node.recycle();}
}
