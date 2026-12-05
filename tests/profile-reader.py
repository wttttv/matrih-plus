"""Run the APK's profile reader on synthetic accessibility trees with a host JDK."""
import os
from pathlib import Path
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parents[1]
SOURCES = ROOT / 'android/app/src/androidTest/java/local/matrih/plus/test'
FILES = {
'android/app/UiAutomation.java': '''
package android.app;
import android.view.accessibility.AccessibilityNodeInfo;
public class UiAutomation {
 public AccessibilityNodeInfo root;
 public AccessibilityNodeInfo getRootInActiveWindow(){return root;}
}
''',
'android/view/accessibility/AccessibilityNodeInfo.java': '''
package android.view.accessibility;
import java.util.*;
import org.w3c.dom.*;
public class AccessibilityNodeInfo {
 public static final int ACTION_CLICK=16;
 public static int clicks;
 Element e;
 public AccessibilityNodeInfo(Element e){this.e=e;}
 public AccessibilityNodeInfo getParent(){Node parent=e.getParentNode();return parent instanceof Element ? new AccessibilityNodeInfo((Element)parent):null;}
 public static AccessibilityNodeInfo obtain(AccessibilityNodeInfo node){return new AccessibilityNodeInfo(node.e);}
 public boolean equals(Object other){return other instanceof AccessibilityNodeInfo && ((AccessibilityNodeInfo)other).e==e;}
 public int hashCode(){return e.hashCode();}
 public String getViewIdResourceName(){return e.getAttribute("id");}
 public String getPackageName(){return e.getAttribute("pkg");}
 public boolean isVisibleToUser(){return !e.hasAttribute("hidden");}
 public boolean isSelected(){return e.hasAttribute("selected");}
 public void recycle(){}
 public String getText(){return e.getAttribute("text");}
 public String getContentDescription(){return e.getAttribute("desc");}
 public boolean performAction(int a){clicks++;return a==ACTION_CLICK;}
 public int getChildCount(){return e.getChildNodes().getLength();}
 public AccessibilityNodeInfo getChild(int i){Node n=e.getChildNodes().item(i);return n instanceof Element ? new AccessibilityNodeInfo((Element)n):null;}
 public List<AccessibilityNodeInfo> findAccessibilityNodeInfosByViewId(String id){
  List<AccessibilityNodeInfo> result=new ArrayList<>();
  NodeList nodes=e.getElementsByTagName("n");
  for(int i=0;i<nodes.getLength();i++){Element x=(Element)nodes.item(i);if(id.equals(x.getAttribute("id")))result.add(new AccessibilityNodeInfo(x));}
  return result;
 }
}
''',
'org/json/JSONObject.java': '''
package org.json;
import java.util.*;
public class JSONObject extends HashMap<String,Object>{
 public JSONObject(){}
 public JSONObject(Map<String,Object> source){super(source);}
 public JSONObject put(String key,Object v){super.put(key,v);return this;}
 public String optString(String k){return containsKey(k)?getString(k):"";}
 public String getString(String k){return (String)get(k);}
 public boolean getBoolean(String k){return (Boolean)get(k);}
}
''',
'local/matrih/plus/test/ProfileTest.java': '''
package local.matrih.plus.test;
import android.app.UiAutomation;
import android.view.accessibility.AccessibilityNodeInfo;
import javax.xml.parsers.*;
import java.io.*;
import org.json.JSONObject;
public class ProfileTest {
 static String ig="com.instagram.android";
 static JSONObject read(String xml,boolean open) throws Exception {
  UiAutomation ui=new UiAutomation();
  ui.root=new AccessibilityNodeInfo(DocumentBuilderFactory.newInstance().newDocumentBuilder()
   .parse(new ByteArrayInputStream(("<root pkg='"+ig+"'>"+xml+"</root>").getBytes("UTF-8"))).getDocumentElement());
  return (JSONObject)ProfileReader.run(ui,new JSONObject().put("package",ig).put("username","a.b").put("open",open).put("platform",ig.endsWith("barcelona")?"threads":"instagram"),node->false);
 }
 static void check(boolean ok){if(!ok)throw new AssertionError();}
 public static void main(String[] args)throws Exception{
  String tab="<n id='com.instagram.android:id/profile_tab' selected='1'/>";
  String title="<n id='com.instagram.android:id/action_bar_title' text='@A.b'/>";
  String posts="<n id='com.instagram.android:id/profile_header_familiar_post_count_value' text='0'/>";
  check(read(tab,true).containsKey("opened"));
  for(int variant=0;variant<2;variant++){
   String f="<n id='com.instagram.android:id/"+ProfileStats.IDS[2][variant]+"'><n hidden='1' text='88'/><n desc='1,2 тыс. подписчиков'/></n>";
   String g="<n id='com.instagram.android:id/"+ProfileStats.IDS[3][variant]+"' desc='1 234 following'/>";
   String screen=tab+title+posts+f+g;
   JSONObject metrics=(JSONObject)read(screen,false).get("metrics");
   check(((JSONObject)metrics.get("posts")).get("exact").equals(0L));
   check(((JSONObject)metrics.get("following")).get("exact").equals(1234L));
   check(((JSONObject)metrics.get("followers")).get("exact")==null);
   check(((JSONObject)metrics.get("followers")).get("raw").equals("1,2 тыс."));
   check(read(screen.replace("@A.b","axb")+"<n text='a.b'/>",false).containsKey("mismatch"));
   check(read(screen.replace("@A.b","@a.bb"),false).containsKey("mismatch"));
   check(read(screen.replace("1,2 тыс.",""),false).containsKey("wait"));
   check(read(screen.replace("1,2 тыс.","17 or 18"),false).containsKey("wait"));
   check(read(screen+"<n id='com.instagram.android:id/bottom_sheet_container'/>",false).containsKey("wait"));
   check(read(tab+title+"<n><n>"+posts+"</n><n>"+f+g+"</n></n>",false).containsKey("wait"));
   check(read(tab+title+"<n id='com.instagram.android:id/profile_header'><n>"+posts+"</n><n>"+f+g+"</n></n>",false).containsKey("metrics"));
   check(read(tab+"<n>"+title+posts+"</n><n>"+f+g+"</n>",false).containsKey("wait"));
   check(read(screen+"<n id='android:id/alertTitle'/>",false).containsKey("wait"));
   check(read(screen.replace("1,2 тыс.","12 тыс."),false).get("metrics") instanceof JSONObject);
   check(((JSONObject)((JSONObject)read(screen.replace("1,2 тыс.","12 тыс."),false).get("metrics")).get("followers")).get("exact")==null);
   check(read(screen.replace("selected='1'",""),false).containsKey("wait"));
  }
  check(read("<n text='Login'/>",true).containsKey("wait"));
  check(ProfileStats.metric(java.util.Arrays.asList("12K","12k followers"),"f").get("exact")==null);
  check(ProfileStats.metric(java.util.Arrays.asList("1.2K","1,200 followers"),"f").get("exact")==null);
  check(ProfileStats.metric(java.util.Arrays.asList("12 thousand followers"),"f").get("exact")==null);
  check(ProfileStats.metric(java.util.Arrays.asList("12 mil seguidores"),"f").get("exact")==null);
  check(ProfileStats.metric(java.util.Arrays.asList("1’234"),"f").get("exact").equals(1234L));
  check(ProfileStats.metric(java.util.Arrays.asList("١٢٣"),"f").get("exact").equals(123L));
  try {ProfileStats.metric(java.util.Arrays.asList("12 bln followers"),"f");throw new AssertionError();}
  catch(IllegalArgumentException expected){}
  String actualCounts="<n id='com.instagram.android:id/profile_header_metrics_full_width'><n>"+posts+"</n>"
    +"<n id='com.instagram.android:id/profile_header_followers_stacked_familiar' desc='0followers'><n text='0'/><n text='followers'/></n>"
    +"<n id='com.instagram.android:id/profile_header_following_stacked_familiar' desc='0following'><n text='0'/><n text='following'/></n></n>";
  JSONObject actual=(JSONObject)read(tab+title+actualCounts,false).get("metrics");
  for(String key:new String[]{"posts","followers","following"})check(((JSONObject)actual.get(key)).get("exact").equals(0L));
  ig="com.instagram.barcelona";
  String threadsTab="<n id='barcelona_tab_profile'/>";
  String header="<n id='ProfileScreen'><n><n id='Username'><n id='ig_text' text='a.b'/></n><n id='ProfileBioFollowerCount'><n id='ig_text' text='0 followers'/></n><n id='profile_screen_edit_profile_button'/></n></n>";
  JSONObject tm=(JSONObject)read(threadsTab+header,false).get("metrics");
  check(tm.size()==1 && ((JSONObject)tm.get("followers")).get("exact").equals(0L));
  check(read(threadsTab+header.replace("a.b","other"),false).containsKey("mismatch"));
  check(read(threadsTab+header.replace("0 followers",""),false).containsKey("wait"));
  check(read(threadsTab+header.replace("profile_screen_edit_profile_button",""),false).containsKey("wait"));
  check(read(threadsTab+header+"<n id='BottomSheet'/>",false).containsKey("wait"));
  check(read(threadsTab+header+"<n desc='Close sheet'/>",true).containsKey("wait"));
  check(read(threadsTab+header.replace("0 followers","45 following"),false).containsKey("wait"));
  check(AccessibilityNodeInfo.clicks==1);
 }
}
'''}
with tempfile.TemporaryDirectory() as temp:
    out = Path(temp)
    for name, source in FILES.items():
        path = out / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(source)
    jdk = Path(os.environ['JAVA_HOME']) / 'bin'
    subprocess.run([jdk / 'javac', '-d', out, *(out / p for p in FILES),
                    SOURCES / 'ThreadsProfileReader.java', SOURCES / 'ProfileReader.java', SOURCES / 'ProfileStats.java'], check=True)
    subprocess.run([jdk / 'java', '-cp', out, 'local.matrih.plus.test.ProfileTest'], check=True)
print('PASS profile tab, both header layouts, username, exact and rounded values, hidden and ambiguous nodes')
