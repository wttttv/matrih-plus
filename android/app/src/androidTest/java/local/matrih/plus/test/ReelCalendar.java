package local.matrih.plus.test;

import android.graphics.Rect;
import android.os.SystemClock;
import androidx.test.uiautomator.*;
import java.io.IOException;
import java.text.ParsePosition;
import java.text.SimpleDateFormat;
import java.util.*;
import java.util.regex.Pattern;

/** The two date/time pickers used by the Instagram Reel scheduler. */
final class ReelCalendar {
    private final UiDevice device;
    private final String pkg;
    private final FeedSelectors selectors;
    private final FeedPost.Host host;
    private final GregorianCalendar target=new GregorianCalendar(TimeZone.getTimeZone("UTC"),Locale.US);
    private final int targetYear;
    private static final long WAIT=5000;

    ReelCalendar(UiDevice device,String pkg,FeedSelectors selectors,String input,FeedPost.Host host) throws IOException {
        this.device=device;
        this.pkg=pkg;
        this.host=host;
        this.selectors=selectors;
        String invalidTime="Invalid schedule_reels_time format '"+trimSpaces(input)+"': expected YYYY-MM-DD HH:MM";
        String space="[\\p{Z}\\t-\\r\\u0085]*";
        String shortNumber=space+"([0-9]{1,2}+)";
        java.util.regex.Matcher parts=Pattern.compile(space+"([+-][0-9]++|[0-9]{1,4}+)-"+shortNumber+"-"+shortNumber+
            "T?"+shortNumber+":"+shortNumber+"(?::"+shortNumber+")?"+space).matcher(input);
        if(!parts.matches())throw new IOException(invalidTime);
        try {
            targetYear=Integer.parseInt(parts.group(1));
            if(targetYear < -262143 || targetYear > 262142)throw new IllegalArgumentException();
            GregorianCalendar gregorian=(GregorianCalendar)target;
            gregorian.setGregorianChange(new Date(Long.MIN_VALUE));
            target.setLenient(false);
            target.clear();
            target.set(Calendar.ERA,targetYear<=0?GregorianCalendar.BC:GregorianCalendar.AD);
            target.set(targetYear<=0?1-targetYear:targetYear,Integer.parseInt(parts.group(2))-1,
                Integer.parseInt(parts.group(3)),Integer.parseInt(parts.group(4)),Integer.parseInt(parts.group(5)),0);
            if(parts.group(6)!=null && Integer.parseInt(parts.group(6))>60)throw new IllegalArgumentException();
            target.getTimeInMillis();
        } catch(IllegalArgumentException invalid){throw new IOException(invalidTime,invalid);}
    }
    private Calendar hostDate() throws IOException {
        org.json.JSONObject event=new org.json.JSONObject();
        try { event.put("event","reel_host_date"); } catch(org.json.JSONException e){throw new IOException(e);}
        Date local=parse(host.query(event),"yyyy-MM-dd",Locale.US);
        if(local==null)throw new IOException("Invalid Mac date");
        Calendar date=Calendar.getInstance();
        date.setTime(local);
        return date;
    }
    private static Date parse(String text,String format,Locale locale){
        SimpleDateFormat f=new SimpleDateFormat(format,locale);
        f.setLenient(false);
        ParsePosition pos=new ParsePosition(0);
        Date d=f.parse(text,pos);
        return pos.getIndex()==text.length()?d:null;
    }
    private UiObject2 find(BySelector query,long ms){return device.wait(Until.findObject(query),ms);}
    private static boolean click(UiObject2 node){if(node==null)return false;node.click();return true;}
    private static void require(boolean ok,String field) throws IOException {if(!ok)throw new IOException("Failed to set "+field);}
    private boolean clickRule(String key) throws Exception {
        org.w3c.dom.NodeList nodes;
        try {nodes=selectors.matches(selectors.snapshot(),key);}
        catch(org.xml.sax.SAXException | IOException | RuntimeException malformed){return false;}
        for(int i=0;i<nodes.getLength();i++){
            org.w3c.dom.Element node=(org.w3c.dom.Element)nodes.item(i);
            Rect rect=WarmupHierarchy.parseBounds(node.getAttribute("bounds"));
            if(rect!=null){
                try{return selectors.clickXPath(rect);}catch(RuntimeException unavailable){return false;}
            }
        }
        return false;
    }
    private boolean legacySwitch() throws Exception {
        try{
            UiObject2 node=find(By.res(pkg,"toggle").clazz("android.widget.ToggleButton"),WAIT);
            if(click(node))return true;
        }catch(RuntimeException unavailable){android.util.Log.d("MatrihReel","Trying legacy switch in XML",unavailable);}
        return clickRule("schedule_legacy");
    }
    void configure() throws Exception {
        if(!clickRule("schedule_switch") && !legacySwitch() && !clickRule("schedule_first"))
            throw new IOException("Failed to enable Schedule this reel toggle");
        for(int poll=0;poll<10;poll++){
            if(xmlNode(pkg+":id/date_picker_sheet",null,null,false,0)!=null){SystemClock.sleep(1000);setWheels();return;}
            if(xmlNode(pkg+":id/igds_textcell_subtitle",null,null,false,2)!=null){SystemClock.sleep(1000);setDialogs();return;}
            SystemClock.sleep(1000);
        }
        throw new IOException("Date picker sheet did not appear");
    }
    private List<UiObject2> columns(){
        return device.findObjects(By.res("android","numberpicker_input").clazz("android.widget.EditText"));
    }
    private int dateDelta(String text) throws IOException {
        int thisYear=hostDate().get(Calendar.YEAR);
        java.util.regex.Matcher day=Pattern.compile("(?i)^([A-Z]{3}),\\s*([A-Z]{3})\\s*([0-9]{1,2})$").matcher(text);
        if(!day.matches())return Integer.MIN_VALUE;
        for(int year=thisYear;year<=thisYear+1;year++){
            Date date=parse(day.group(2)+" "+day.group(3)+" "+year,"MMM d yyyy",Locale.US);
            if(date==null || !new SimpleDateFormat("EEE",Locale.US).format(date).equalsIgnoreCase(day.group(1)))continue;
            Calendar observed=Calendar.getInstance();
            observed.setTime(date);
            return Integer.compare(targetYear*400+target.get(Calendar.DAY_OF_YEAR),year*400+observed.get(Calendar.DAY_OF_YEAR));
        }
        return Integer.MIN_VALUE;
    }
    private String wheelText(int index){
        try{
            List<UiObject2> cols=columns();
            String value=index<cols.size()?cols.get(index).getText():null;
            return value!=null?value:"";
        }catch(RuntimeException unavailable){return "";}
    }
    private int direction(int index,String raw) throws IOException {
        if(index==0)return dateDelta(raw);
        if(index==3)return (target.get(Calendar.AM_PM)==Calendar.AM?"AM":"PM").equalsIgnoreCase(raw)?0:1;
        int current;
        if(!raw.matches("[+-]?[0-9]+"))return Integer.MIN_VALUE;
        try{current=Integer.parseInt(raw);}catch(NumberFormatException invalid){return Integer.MIN_VALUE;}
        int goal;
        if(index==1){
            goal=target.get(Calendar.HOUR);
            if(goal==0)goal=12;
            if(current<1 || current>12)return Integer.MIN_VALUE;
            if(current==goal)return 0;
        }else{
            if(current<0 || current>55)return Integer.MIN_VALUE;
            goal=target.get(Calendar.MINUTE)/5;
            if(current==goal*5)return 0;
            current/=5;
        }
        int forward=(goal-current+12)%12;
        return forward<=6?1:-1;
    }
    private void wheel(int index,int limit) throws IOException {
        int x=new int[]{238,493,694,895}[index];
        for(int attempt=0;attempt<limit;attempt++){
            int delta=direction(index,wheelText(index).replaceAll("^[\\p{Z}\\t-\\r\\u0085]+|[\\p{Z}\\t-\\r\\u0085]+$",""));
            if(delta==0)return;
            if(delta!=Integer.MIN_VALUE)device.swipe(x,delta>0?1835:1705,x,delta>0?1705:1835,20);
            SystemClock.sleep(600);
        }
        android.util.Log.w("MatrihReel","Picker attempts exhausted for column "+index);
    }
    private void setWheels() throws IOException{
        for(int column=0;column<3;column++)wheel(column,30);
        if(!wheelText(3).isEmpty())wheel(3,6);
    }
    private org.w3c.dom.Element xmlNode(String id,String attr,String value,boolean child,int index) throws Exception {
        org.w3c.dom.NodeList nodes;
        try {nodes=selectors.snapshot().getElementsByTagName("node");}
        catch(org.xml.sax.SAXException invalid){return null;}
        int matches=0;
        for(int i=0;i<nodes.getLength();i++){
            org.w3c.dom.Element node=(org.w3c.dom.Element)nodes.item(i);
            org.w3c.dom.Node source=child?node.getParentNode():node;
            if(!(source instanceof org.w3c.dom.Element) || !id.equals(((org.w3c.dom.Element)source).getAttribute("resource-id")))continue;
            if(attr!=null && !value.equals(node.getAttribute(attr)))continue;
            if(index>0 && ++matches!=index)continue;
            if(WarmupHierarchy.parseBounds(node.getAttribute("bounds"))!=null)return node;
        }
        return null;
    }
    private interface XmlLookup {org.w3c.dom.Element find() throws Exception;}
    private boolean xmlTap(XmlLookup lookup) throws Exception {
        try{
            org.w3c.dom.Element node=lookup.find();
            return node!=null && selectors.clickXPath(WarmupHierarchy.parseBounds(node.getAttribute("bounds")));
        }catch(IOException | RuntimeException unavailable){return false;}
    }
    private org.w3c.dom.Element androidNode(String id) throws Exception {
        return xmlNode("android:id/"+id,null,null,false,0);
    }
    private org.w3c.dom.Element calendarDay(String attr,String value) throws Exception {
        return xmlNode("android:id/month_view",attr,value,true,0);
    }
    private String dateLabel(){
        return (targetYear<0?"-":targetYear>9999?"+":"")+String.format(Locale.US,"%04d-%02d-%02d",Math.abs(targetYear),target.get(Calendar.MONTH)+1,target.get(Calendar.DAY_OF_MONTH));
    }
    private void setDialogs() throws Exception{
        openDialog("Date","date");
        org.w3c.dom.Element selected=calendarDay("selected","true");
        int selectedDay=selected==null?-1:dayNumber(selected.getAttribute("text"));
        Calendar from;
        try {
            String today=trimSpaces(device.executeShellCommand("date +%Y-%m-%d"));
            from=new ReelCalendar(device,pkg,selectors,today+"T0:0",host).target;
        }catch(IOException invalid){from=hostDate();}
        Calendar candidate=(Calendar)from.clone();
        for(int i=0;i<3;i++){
            if(candidate.get(Calendar.DAY_OF_MONTH)==selectedDay){from=candidate;break;}
            candidate.add(Calendar.DAY_OF_MONTH,1);
        }
        int fromYear=from.get(Calendar.ERA)==GregorianCalendar.BC?1-from.get(Calendar.YEAR):from.get(Calendar.YEAR);
        int delta=(targetYear-fromYear)*12+target.get(Calendar.MONTH)-from.get(Calendar.MONTH);
        for(int i=0;i<Math.abs(delta);i++){
            if(!xmlTap(()->androidNode(delta>0?"next":"prev")))throw new IOException("Could not page the calendar to "+dateLabel());
            SystemClock.sleep(800);
        }
        if(!xmlTap(()->calendarDay("text",Integer.toString(target.get(Calendar.DAY_OF_MONTH)))))throw new IOException("Could not pick "+dateLabel()+" in the calendar; Instagram may not allow that date");
        SystemClock.sleep(600);
        selected=calendarDay("selected","true");
        String observed=selected==null?"":trimSpaces(selected.getAttribute("text"));
        int requestedDay=target.get(Calendar.DAY_OF_MONTH);
        if(!observed.equals(Integer.toString(requestedDay)))
            android.util.Log.w("MatrihReel","[post] ⚠️ Calendar selection is '"+observed+"' after picking day "+requestedDay);
        if(!xmlTap(()->androidNode("button1")))throw new IOException("Failed to confirm the schedule date dialog");
        SystemClock.sleep(3000);
        openDialog("Time","time");
        if(androidNode("input_hour")!=null){
            xmlTap(()->androidNode("toggle_mode"));
            SystemClock.sleep(1000);
        }
        int hour=target.get(Calendar.HOUR_OF_DAY);
        if(androidNode("am_label")!=null){
            String period=hour<12?"am_label":"pm_label";
            if(!xmlTap(()->androidNode(period)))throw new IOException("Failed to choose AM/PM in the time dialog");
            SystemClock.sleep(500);
            hour=hour%12==0?12:hour%12;
        }
        if(androidNode("input_hour")==null){
            if(!xmlTap(()->androidNode("toggle_mode")))throw new IOException("Failed to switch the time dialog to text input");
            SystemClock.sleep(1000);
        }
        field("input_hour",hour);
        field("input_minute",target.get(Calendar.MINUTE));
        if(!xmlTap(()->androidNode("button1")))throw new IOException("Failed to confirm the schedule time dialog");
        SystemClock.sleep(3000);
        java.util.List<String> shown=new ArrayList<>();
        try{
            org.w3c.dom.NodeList nodes=selectors.snapshot().getElementsByTagName("node");
            for(int i=0;i<nodes.getLength();i++){
                org.w3c.dom.Element n=(org.w3c.dom.Element)nodes.item(i);
                if((pkg+":id/igds_textcell_subtitle").equals(n.getAttribute("resource-id")) &&
                        WarmupHierarchy.parseBounds(n.getAttribute("bounds"))!=null)shown.add(n.getAttribute("text"));
            }
        }catch(org.xml.sax.SAXException malformed){/* An unreadable XML document yields no matches. */}
        String requested=dateLabel()+String.format(Locale.US," %02d:%02d",target.get(Calendar.HOUR_OF_DAY),target.get(Calendar.MINUTE));
        host.query(new org.json.JSONObject().put("event","reel_schedule_log").put("shown",new org.json.JSONArray(shown)).put("requested",requested));
    }
    private void openDialog(String field,String name) throws Exception {
        if(!xmlTap(()->xmlNode(pkg+":id/igds_textcell_subtitle",null,null,false,"Date".equals(field)?1:2)))throw new IOException("Failed to open the schedule "+name+" dialog");
        for(int i=0;i<10;i++){
            if(androidNode(name+"Picker")!=null)return;
            SystemClock.sleep(1000);
        }
        throw new IOException("Schedule "+name+" dialog did not appear");
    }
    private static String trimSpaces(String value){
        return value.replaceAll("^[\\p{Z}\\t-\\r\\u0085]+|[\\p{Z}\\t-\\r\\u0085]+$","");
    }
    private int dayNumber(String text){
        String value=trimSpaces(text);
        try {return value.matches("[+-]?[0-9]+")?Integer.parseInt(value):-1;}
        catch(NumberFormatException invalid){return -1;}
    }
    private void field(String id,int value) throws Exception {
        if(!xmlTap(()->androidNode(id)))throw new IOException("Failed to focus the "+id.substring(6)+" field in the time dialog");
        SystemClock.sleep(500);
        String text=Integer.toString(value);
        String reply=host.query(new org.json.JSONObject().put("event","reel_set_clock_text").put("digits",text));
        org.json.JSONObject status=new org.json.JSONObject(reply);
        if(!status.getBoolean("ok"))throw new IOException(status.optString("error","adb exec failed"));
        SystemClock.sleep(500);
    }
}
