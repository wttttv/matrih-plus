package local.matrih.plus.test;

import android.os.SystemClock;
import androidx.test.uiautomator.UiDevice;
import androidx.test.uiautomator.UiObject;
import androidx.test.uiautomator.UiObjectNotFoundException;
import androidx.test.uiautomator.UiSelector;
import java.io.IOException;

final class ThreadsProfileEditor {
    private static final String DONE = "profile_editor_card_done_button";
    private static final String TILE = "com.instagram.barcelona:id/gallery_picker_grid_item_container";

    interface Screen {
        boolean click(UiSelector selector, int millis) throws Exception;
        boolean exists(UiSelector selector, int millis) throws Exception;
        void pause(long millis);
    }

    private final Screen screen;
    ThreadsProfileEditor(Screen screen) { this.screen = screen; }

    static ThreadsProfileEditor from(UiDevice device) {
        return new ThreadsProfileEditor(new Screen() {
            @Override public boolean click(UiSelector selector, int millis) throws Exception {
                UiObject item = device.findObject(selector);
                if (!item.waitForExists(millis)) return false;
                try {
                    return item.click();
                } catch (UiObjectNotFoundException stale) {
                    return false;
                }
            }

            @Override public boolean exists(UiSelector selector, int millis) {
                return device.findObject(selector).waitForExists(millis);
            }

            @Override public void pause(long millis) { SystemClock.sleep(millis); }
        });
    }

    private boolean id(String name, int timeout) throws Exception {
        return screen.click(new UiSelector().resourceId(name), timeout);
    }

    private boolean label(String text, int timeout) throws Exception {
        return screen.click(new UiSelector().text(text), timeout);
    }

    private void require(boolean clicked, String message) throws IOException {
        if (!clicked) throw new IOException(message);
    }

    private void open() throws Exception {
        require(id("barcelona_tab_profile", 10000), "click profile tab failed");
        screen.pause(2000);
        require(id("profile_screen_edit_profile_button", 8000), "Threads Edit profile button not found");
        screen.exists(new UiSelector().resourceId(DONE), 8000);
    }

    private void avatar() throws Exception {
        require(screen.click(new UiSelector().descriptionMatches("Profile picture|Profile Picture"), 5000), "Threads profile picture button not found");
        if (!label("New profile picture", 5000)) label("Choose from library", 5000);
        screen.pause(3000);
        require(screen.click(new UiSelector().resourceId(TILE).instance(1), 5000), "Threads avatar gallery item not found");
        label("Done", 5000);
        screen.pause(3000);
    }

    private void openText(String name, String title) throws Exception {
        require(label(name, 5000), "Threads profile '" + name + "' row not found");
        screen.exists(new UiSelector().resourceId("navigation_bar_title").text(title), 5000);
        focusInput("Threads profile editor input not found");
    }

    private void focusInput(String error) throws Exception {
        require(screen.click(new UiSelector().className("android.widget.EditText").instance(0), 5000), error);
    }

    private void saveText(String title) throws Exception {
        if (!screen.click(new UiSelector().descriptionMatches("Next|Done"), 5000)) {
            require(label("Done", 5000), "Threads '" + title + "' save button not found");
        }
        screen.pause(2000);
    }

    private void openLink() throws Exception {
        require(label("Links", 5000), "Threads Links row not found");
        screen.pause(1000);
        if (!label("Add link", 5000)) {
            screen.click(new UiSelector().description("Add link"), 3000);
        }
        focusInput("Threads link URL input not found");
    }

    boolean run(String step) throws Exception {
        switch (step) {
            case "open": open(); break;
            case "avatar": avatar(); break;
            case "open_name": openText("Name", "Edit name"); break;
            case "save_name": saveText("Edit name"); break;
            case "open_bio": openText("Bio", "Edit bio"); break;
            case "save_bio": saveText("Edit bio"); break;
            case "open_link": openLink(); break;
            case "save_link":
                require(label("Done", 5000), "Threads link save button not found");
                screen.pause(2000);
                break;
            case "done":
                require(id(DONE, 5000), "Threads profile save button not found");
                break;
            default: throw new IOException("Unknown Threads profile step");
        }
        return true;
    }
}
