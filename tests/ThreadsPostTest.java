package local.matrih.plus.test;

import java.io.IOException;
import java.util.ArrayList;
import java.util.List;

public final class ThreadsPostTest {
    private static class Screen implements ThreadsPost.Screen {
        final List<String> events = new ArrayList<>();
        String missing="", broken="";
        boolean failed, composer=true, done=true;
        int tileLimit=3, polls;
        public boolean resource(String name,int timeout,boolean tap) throws Exception {
            events.add((tap?"click ":"find ")+name);
            if (name.equals(broken)) throw new IOException("transport");
            if (name.equals(ThreadsPost.COMPOSER) && timeout==0) { polls++; return composer; }
            return !name.equals(missing);
        }
        public boolean tile(int i) throws Exception {
            events.add("tile "+i);
            if (broken.equals("tile "+i)) throw new IOException("transport");
            return i<=tileLimit;
        }
        public boolean done(){events.add("done");return done;}
        public void enter(String value){events.add("type "+value);}
        public boolean failed(){events.add("error check");return failed;}
        public void sleep(long ms){events.add("sleep "+ms);}
        public void upload(){events.add("notify");}
        String run(String caption,boolean media,int count,int wait,boolean draft) throws Exception {
            try { return new ThreadsPost(this,"clone").run(caption,media,count,wait,draft); }
            catch(IOException e){return e.getMessage();}
        }
    }
    static void eq(Object actual,Object expected){
        if(!actual.equals(expected)) throw new AssertionError(actual+" != "+expected);
    }
    public static void main(String[] args) throws Exception {
        Screen screen=new Screen();
        eq(screen.run("  ",false,0,30,false),"Threads text-only posts require a non-empty caption");
        eq(screen.events.size(),0);
        screen.composer=false;
        eq(screen.run("A\nB",false,0,30,false),"post submitted");
        eq(screen.events.contains("type A\nB"),true);
        eq(screen.events.contains("done"),false);
        eq(screen.events.contains("notify"),true);
        for (int count:new int[]{0,1,3}) {
            screen=new Screen();screen.composer=false;
            eq(screen.run("",true,count,30,true),"draft saved");
            eq(screen.events.stream().filter(s->s.startsWith("tile ")).count(),(long)Math.max(1,count));
            eq(screen.events.contains("click clone:id/igds_alert_dialog_primary_button"),true);
            eq(screen.events.contains("type "),false);
            eq(screen.events.contains("notify"),false);
        }
        screen=new Screen();screen.tileLimit=0;
        eq(screen.run("",true,2,1,false),"Threads gallery has no selectable media");
        screen=new Screen();screen.tileLimit=1;screen.composer=false;
        eq(screen.run("",true,3,1,false),"post submitted");
        eq(screen.events.contains("tile 3"),false);
        screen=new Screen();screen.broken="tile 2";
        eq(screen.run("",true,3,1,false),"transport");eq(screen.events.contains("done"),false);
        screen=new Screen();screen.failed=true;screen.composer=false;
        eq(screen.run("post",false,0,30,false),"Threads reported that the post failed");eq(screen.polls,0);
        for (int wait:new int[]{0,1,10,30,60}){
            screen=new Screen();
            eq(screen.run("post",false,0,wait,false),"Threads post submission was not confirmed before timeout");
            eq(screen.polls,Math.max(10,wait));
            eq(java.util.Collections.frequency(screen.events,"click new_thread_screen_post_button"),1);
        }
        screen=new Screen();
        eq(screen.run("draft",false,0,30,true),"Threads composer stayed open after saving draft");eq(screen.polls,8);
        for(String missing:new String[]{"barcelona_tab_create","new_thread_screen_gallery_button","navigation_bar_back_button",
                "clone:id/igds_alert_dialog_headline","clone:id/igds_alert_dialog_primary_button","new_thread_screen_post_button"}){
            screen=new Screen();screen.missing=missing;screen.composer=false;
            String result=screen.run("post",true,1,1,!missing.endsWith("post_button"));
            if(result.equals("draft saved")||result.equals("post submitted"))throw new AssertionError(missing);
        }
        System.out.println("Threads publication state machine passed");
    }
}
