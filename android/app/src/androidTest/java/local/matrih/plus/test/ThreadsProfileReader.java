package local.matrih.plus.test;

import android.view.accessibility.AccessibilityNodeInfo;
import org.json.JSONObject;
import java.util.*;

// Threads exposes Compose test tags as unqualified view IDs.
final class ThreadsProfileReader {
    static JSONObject read(AccessibilityNodeInfo root, JSONObject req, ProfileReader.Tap tap) throws Exception {
        Map<String,List<AccessibilityNodeInfo>> fields=new HashMap<>();
        try {
            scan(root,fields);
            for(String id:new String[]{"bottom_sheet","BottomSheet","Dialog","bottom_sheet_container"})
                if(fields.containsKey(id)) return waitFor("Профиль Threads перекрыт");
            AccessibilityNodeInfo tab=unique(fields,"barcelona_tab_profile");
            if(tab==null) return waitFor("The Threads profile tab is unavailable");
            if(req.getBoolean("open")) {
                if(tab.performAction(AccessibilityNodeInfo.ACTION_CLICK) || tap.at(tab)) return new JSONObject().put("opened",true);
                return waitFor("The Threads profile tab did not open");
            }
            AccessibilityNodeInfo screen=unique(fields,"ProfileScreen"), user=unique(fields,"Username"),
                followers=unique(fields,"ProfileBioFollowerCount"), edit=unique(fields,"profile_screen_edit_profile_button");
            if(screen==null || user==null || edit==null || !within(user,screen) || !siblings(user,edit))
                return waitFor("Could not verify the active Threads profile header");
            List<String> names=new ArrayList<>();
            readText(user,names,true);
            String name=ProfileStats.handle(names);
            if(name.isEmpty()) return waitFor("Could not read the Threads username");
            if(!name.equalsIgnoreCase(req.getString("username"))) return new JSONObject().put("mismatch",name);
            if(followers==null || !siblings(user,followers)) return waitFor("The follower count is hidden or the profile is still loading");
            List<String> counts=new ArrayList<>();
            readText(followers,counts,false);
            try {
                JSONObject metric=new JSONObject(ProfileStats.threadsFollowers(counts));
                return new JSONObject().put("metrics",new JSONObject().put("followers",metric));
            } catch(IllegalArgumentException e){return waitFor(e.getMessage());}
        } finally {for(List<AccessibilityNodeInfo> list:fields.values()) for(AccessibilityNodeInfo n:list)n.recycle();}
    }
    private static JSONObject waitFor(String why) throws Exception{return new JSONObject().put("wait",why);}
    private static boolean siblings(AccessibilityNodeInfo a,AccessibilityNodeInfo b) {
        AccessibilityNodeInfo p=a.getParent(), q=b.getParent();
        try{return p!=null && p.equals(q);}finally{if(p!=null)p.recycle();if(q!=null)q.recycle();}
    }
    private static boolean within(AccessibilityNodeInfo a,AccessibilityNodeInfo ancestor) {
        AccessibilityNodeInfo p=a.getParent();
        while(p!=null){AccessibilityNodeInfo next;try{if(p.equals(ancestor))return true; next=p.getParent();}finally{p.recycle();}p=next;}
        return false;
    }
    private static AccessibilityNodeInfo unique(Map<String,List<AccessibilityNodeInfo>> fields,String key) {
        List<AccessibilityNodeInfo> list=fields.get(key);
        return list!=null && list.size()==1 ? list.get(0):null;
    }
    private static void scan(AccessibilityNodeInfo node,Map<String,List<AccessibilityNodeInfo>> fields) {
        if(!node.isVisibleToUser())return;
        String id=node.getViewIdResourceName();
        CharSequence description=node.getContentDescription();
        if(description!=null && Arrays.asList("Close sheet","Закрыть панель","Закрити панель","Tutup lembaran","关闭菜单").contains(description.toString().trim())) id="BottomSheet";
        if(id!=null && Arrays.asList("barcelona_tab_profile","ProfileScreen","Username","ProfileBioFollowerCount",
            "profile_screen_edit_profile_button","bottom_sheet","BottomSheet","Dialog","bottom_sheet_container").contains(id)){
            List<AccessibilityNodeInfo> list=fields.get(id);
            if(list==null){list=new ArrayList<>();fields.put(id,list);}
            list.add(AccessibilityNodeInfo.obtain(node));
        }
        for(int i=0;i<node.getChildCount();i++){AccessibilityNodeInfo c=node.getChild(i);if(c!=null)try{scan(c,fields);}finally{c.recycle();}}
    }
    private static void readText(AccessibilityNodeInfo node,List<String> values,boolean username) {
        if(!node.isVisibleToUser())return;
        if(!username || "ig_text".equals(node.getViewIdResourceName())) {
            if(node.getText()!=null)values.add(node.getText().toString());
            if(!username && node.getContentDescription()!=null)values.add(node.getContentDescription().toString());
        }
        for(int i=0;i<node.getChildCount();i++){AccessibilityNodeInfo c=node.getChild(i);if(c!=null)try{readText(c,values,username);}finally{c.recycle();}}
    }
}
