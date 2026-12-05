package local.matrih.plus.test;

import android.app.UiAutomation;
import android.accessibilityservice.AccessibilityServiceInfo;
import android.os.ParcelFileDescriptor;
import android.graphics.Rect;
import android.view.accessibility.AccessibilityNodeInfo;
import android.view.accessibility.AccessibilityWindowInfo;
import java.io.IOException;
import java.io.ByteArrayOutputStream;
import java.nio.charset.StandardCharsets;
import org.json.JSONObject;

final class DeviceDiagnostic {
    private DeviceDiagnostic() {}

    private static String text(CharSequence value) {
        return value==null?"":value.toString();
    }

    private static final class Snapshot {
        int nodes;
        boolean frame;
        int candidates, navigation;
        AccessibilityNodeInfo control;
    }

    static JSONObject tree(UiAutomation automation) throws Exception {
        Snapshot found=new Snapshot();
        walk(automation.getRootInActiveWindow(),null,null,null,found,0,false);
        return new JSONObject().put("nodes",found.nodes).put("frame_layout",found.frame).put("protocol",2);
    }

    interface Gate {boolean allow() throws Exception;}

    static String tap(UiAutomation automation,String pkg,String platform,int user,Gate gate) throws Exception {
        if (!pkg.matches("[A-Za-z0-9_]+([.][A-Za-z0-9_]+)+")||user<0) throw new IOException("Invalid package or user");
        String resource;
        switch(platform) {
            case "instagram":resource="search_tab";break;
            case "threads":resource="barcelona_tab_main_feed";break;
            default:throw new IOException("Invalid platform");
        }
        AccessibilityServiceInfo service=automation.getServiceInfo();
        if (service==null) return "unavailable";
        int flags=service.flags;
        boolean temporary=(flags&AccessibilityServiceInfo.FLAG_RETRIEVE_INTERACTIVE_WINDOWS)==0;
        if (temporary) {
            service.flags|=AccessibilityServiceInfo.FLAG_RETRIEVE_INTERACTIVE_WINDOWS;
            automation.setServiceInfo(service);
        }
        try {
            return tapInScope(automation,pkg,resource,platform,user,gate);
        } finally {
            if (temporary) {
                service.flags=flags;
                automation.setServiceInfo(service);
            }
        }
    }

    private static String tapInScope(UiAutomation automation,String pkg,String resource,String platform,int user,Gate gate) throws Exception {
        if (!foreground(activityDump(automation),pkg,user)) return "unavailable";
        AccessibilityNodeInfo choice=control(automation,pkg,resource,platform);
        if (choice==null) return "unavailable";
        Rect bounds=new Rect();
        choice.getBoundsInScreen(bounds);
        String description=text(choice.getContentDescription());
        String label=text(choice.getText());

        if (!choice.refresh() || !foreground(activityDump(automation),pkg,user)) return "unavailable";
        if (!gate.allow()) return "unavailable";
        if (!foreground(activityDump(automation),pkg,user)) return "unavailable";
        AccessibilityNodeInfo current=control(automation,pkg,resource,platform);
        if (current==null || !choice.equals(current)) return "unavailable";
        Rect confirmed=new Rect();
        current.getBoundsInScreen(confirmed);
        if (!bounds.equals(confirmed) || !description.equals(text(current.getContentDescription())) ||
            !label.equals(text(current.getText()))) return "unavailable";
        return current.performAction(AccessibilityNodeInfo.ACTION_CLICK)?"clicked":"failed";
    }

    static String activityDump(UiAutomation automation) throws IOException {
        ParcelFileDescriptor fd=automation.executeShellCommand(
            "dumpsys activity activities | grep -E 'topResumedActivity|mResumedActivity|ResumedActivity:'");
        if (fd==null) return "";
        try (ParcelFileDescriptor.AutoCloseInputStream stream=new ParcelFileDescriptor.AutoCloseInputStream(fd)) {
            ByteArrayOutputStream bytes=new ByteArrayOutputStream();
            byte[] buffer=new byte[2048];
            for(int count;(count=stream.read(buffer))!=-1;){
                if(bytes.size()+count>32768) throw new IOException("Front appendix not confirmed");
                bytes.write(buffer,0,count);
            }
            return new String(bytes.toByteArray(),StandardCharsets.UTF_8);
        }
    }

    static boolean foreground(String output,String pkg,int user) {
        for(String marker:new String[]{"topResumedActivity","mResumedActivity","ResumedActivity:"}){
            boolean observed=false;
            for(String raw:output.split("\n")){
                String line=raw.trim();
                if(!line.startsWith(marker))continue;
                observed=true;
                String[] columns=line.split("\\s+");
                boolean matched=false;
                for(int i=0;i+1<columns.length;i++){
                    if(!columns[i].matches("u[0-9]+"))continue;
                    matched=columns[i].equals("u"+user)&&columns[i+1].startsWith(pkg+"/");
                    break;
                }
                if(!matched)return false;
            }
            if(observed)return true;
        }
        return false;
    }

    private static AccessibilityNodeInfo control(UiAutomation automation,String pkg,String resource,String platform) throws IOException {
        AccessibilityNodeInfo root=automation.getRootInActiveWindow();
        if (root==null||!pkg.equals(text(root.getPackageName()))||!root.isVisibleToUser()) return null;
        AccessibilityWindowInfo window=root.getWindow();
        if (window==null||window.getType()!=AccessibilityWindowInfo.TYPE_APPLICATION||!window.isActive()) return null;
        Snapshot result=new Snapshot();
        walk(root,pkg,resource,platform,result,0,false);
        return result.navigation==1 && result.candidates==1 && candidate(result.control,pkg,resource,platform)
            && result.control.getWindowId()==root.getWindowId()?result.control:null;
    }

    private static boolean candidate(AccessibilityNodeInfo node,String pkg,String resource,String platform) {
        if (node==null||!node.isEnabled()||!node.isVisibleToUser()||!node.isClickable()
            ||node.isEditable()||!pkg.equals(text(node.getPackageName()))) return false;
        String id=text(node.getViewIdResourceName());
        if (!id.equals(pkg+":id/"+resource)&&!(platform.equals("threads")&&id.equals(resource)))return false;
        Rect bounds=new Rect();
        node.getBoundsInScreen(bounds);
        return !bounds.isEmpty();
    }

    private static void walk(AccessibilityNodeInfo node,String pkg,String resource,String platform,Snapshot result,int depth,boolean inNav) throws IOException {
        if (node==null || !node.isVisibleToUser()) return;
        if (depth>60 || ++result.nodes>3500) throw new IOException("The Android tree is incomplete");
        result.frame|="android.widget.FrameLayout".equals(text(node.getClassName()));
        if (pkg!=null && !pkg.equals(text(node.getPackageName())))return;
        if (resource!=null) {
            String id=text(node.getViewIdResourceName());
            String navigation=platform.equals("threads")?"tabs_bottom_bar":"tab_bar";
            if (id.equals(pkg+":id/"+navigation)||(platform.equals("threads")&&id.equals(navigation))) {
                result.navigation++;
                inNav=true;
            }
            if (inNav&&(id.equals(pkg+":id/"+resource)||id.equals(resource))) {
                result.candidates++;
                result.control=node;
            }
        }
        for(int i=0;i<node.getChildCount();i++)walk(node.getChild(i),pkg,resource,platform,result,depth+1,inNav);
    }
}
