package local.matrih.plus.test;

import java.io.IOException;
import java.util.regex.Pattern;

final class ThreadsPost {
    static final String GRID = "com.instagram.barcelona:id/gallery_picker_grid_item_container";
    static final String COMPOSER = "new_thread_screen_composer";
    static final Pattern FAILURE = Pattern.compile("(?i)couldn't post|could not post|failed to post|try again");

    interface Screen {
        boolean resource(String name, int timeout, boolean tap) throws Exception;
        boolean tile(int index) throws Exception;
        boolean done() throws Exception;
        void enter(String value) throws Exception;
        boolean failed() throws Exception;
        void sleep(long millis);
        void upload();
    }

    private final Screen screen;
    private final String pkg;
    ThreadsPost(Screen screen, String pkg) { this.screen=screen; this.pkg=pkg; }

    private void click(String id, int millis, String error) throws Exception {
        if (!screen.resource(id,millis,true)) throw new IOException(error);
    }

    private void attach(int count, long wait) throws Exception {
        click("new_thread_screen_gallery_button",8000,"Threads gallery button not found");
        screen.resource(GRID,8000,false);
        for (int index=1; index<=Math.max(1,count); index++) {
            if (!screen.tile(index)) {
                if (index==1) throw new IOException("Threads gallery has no selectable media");
                break;
            }
        }
        if (!screen.done()) throw new IOException("Threads gallery Done button not found");
        screen.sleep(2000);
        screen.sleep(1000L * wait);
    }

    private String saveDraft() throws Exception {
        click("navigation_bar_back_button",5000,"Threads Cancel button not found");
        if (!screen.resource(pkg+":id/igds_alert_dialog_headline",5000,false))
            throw new IOException("Threads draft dialog not found");
        click(pkg+":id/igds_alert_dialog_primary_button",5000,"Threads save draft button not found");
        for (int i=0;i<8;i++) {
            if (!screen.resource(COMPOSER,0,false)) return "draft saved";
            screen.sleep(1000);
        }
        throw new IOException("Threads composer stayed open after saving draft");
    }

    String run(String caption, boolean media, int count, int uploadWait, boolean draft) throws Exception {
        int wait=Math.max(1,uploadWait);
        if (!media && caption.trim().isEmpty()) throw new IOException("Threads text-only posts require a non-empty caption");
        click("barcelona_tab_main_feed",10000,"click feed tab failed");
        click("barcelona_tab_create",8000,"Threads Create tab not found");
        screen.resource(COMPOSER,8000,false);
        if (!caption.isEmpty()) {
            click(COMPOSER,5000,"Threads composer not found");
            screen.enter(caption);
        }
        if (media) attach(count,wait);
        if (draft) return saveDraft();
        click("new_thread_screen_post_button",8000,"Threads Post button not found");
        for (int i=0;i<Math.max(10,wait);i++) {
            if (screen.failed()) throw new IOException("Threads reported that the post failed");
            if (!screen.resource(COMPOSER,0,false)) {
                screen.upload();
                return "post submitted";
            }
            screen.sleep(1000);
        }
        throw new IOException("Threads post submission was not confirmed before timeout");
    }
}
