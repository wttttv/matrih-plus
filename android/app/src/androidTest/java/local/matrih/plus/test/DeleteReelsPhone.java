package local.matrih.plus.test;

import android.app.UiAutomation;
import android.graphics.Rect;
import android.os.SystemClock;
import android.view.accessibility.AccessibilityNodeInfo;
import androidx.test.uiautomator.UiDevice;
import java.io.IOException;
import java.util.ArrayList;
import java.util.List;
import org.json.JSONObject;

final class DeleteReelsPhone implements ReelRemoval.Screen {
    private final UiAutomation automation;
    private final UiDevice device;
    private final String pkg;

    private DeleteReelsPhone(UiAutomation automation, UiDevice device, String pkg) {
        this.automation=automation;
        this.device=device;
        this.pkg=pkg;
    }

    static String run(UiAutomation automation, UiDevice device, String pkg, JSONObject request, FeedPost.Host link) throws Exception {
        ReelRemoval.Host host = new ReelRemoval.Host() {
            @Override public String permit(String target, int views) throws Exception {
                String answer = link.query(new JSONObject().put("event","reel_delete_permit").put("target",target).put("views",views));
                if (answer == null || !answer.matches("[0-9a-f-]{36}")) throw new IOException("Mac didn't allow removal");
                return answer;
            }
            @Override public void finalPermit(String permit) throws Exception {
                if (!"ok".equals(link.query(new JSONObject().put("event","reel_delete_final").put("permit",permit))))
                    throw new IOException("Mac has stopped the removal confirmation");
            }
            @Override public void confirmed(String permit) throws Exception {
                if (!"ok".equals(link.query(new JSONObject().put("event","reel_delete_confirmed").put("permit",permit))))
                    throw new IOException("Mac did not save the result of the removal");
            }
            @Override public void log(String message) throws Exception {
                if (!"ok".equals(link.query(new JSONObject().put("event","reel_delete_log").put("message",message))))
                    throw new IOException("Mac has stopped checking Reels");
            }
        };
        return new ReelRemoval(pkg, new DeleteReelsPhone(automation,device,pkg), host, request.getInt("max_views"))
            .run(request.isNull("username") ? null : request.getString("username"));
    }

    private static String text(CharSequence value) { return value == null ? "" : value.toString(); }

    @Override public ReelRemoval.Node root() throws Exception {
        return capture(automation.getRootInActiveWindow(),0,new int[]{0});
    }

    private ReelRemoval.Node capture(AccessibilityNodeInfo node, int depth, int[] captured) throws IOException {
        if (node==null || !node.isVisibleToUser() || !pkg.contentEquals(text(node.getPackageName()))) return null;
        if (depth>48 || ++captured[0]>1800) throw new IOException("Instagram's Hierarchy Doesn't Fit In The Picture");
        String id = text(node.getViewIdResourceName());
        String type = text(node.getClassName());
        String content = text(node.getText());
        String description = text(node.getContentDescription());
        int window = node.getWindowId();
        Rect bounds=new Rect();
        node.getBoundsInScreen(bounds);
        List<ReelRemoval.Node> children = new ArrayList<>();
        for (int i=0;i<node.getChildCount();i++) {
            ReelRemoval.Node child=capture(node.getChild(i),depth+1,captured);
            if (child!=null) children.add(child);
        }
        ReelRemoval.Action click=node.isClickable() && node.isEnabled() && !bounds.isEmpty() ? () -> {
            if (!node.refresh() || !node.isVisibleToUser() || !node.isClickable() || !node.isEnabled() ||
                window!=node.getWindowId() || !pkg.equals(text(node.getPackageName())) ||
                !id.equals(text(node.getViewIdResourceName())) || !type.equals(text(node.getClassName())) ||
                !content.equals(text(node.getText())) || !description.equals(text(node.getContentDescription()))) return false;
            Rect fresh=new Rect();
            node.getBoundsInScreen(fresh);
            return fresh.equals(bounds) && node.performAction(AccessibilityNodeInfo.ACTION_CLICK);
        } : null;
        return new ReelRemoval.Node(id,pkg,type,content,description,click,children);
    }

    @Override public boolean swipeUp() {
        if (!pkg.equals(device.getCurrentPackageName())) return false;
        int x=device.getDisplayWidth()*55/100, height=device.getDisplayHeight();
        return device.swipe(x,height*76/100,x,height*26/100,20);
    }

    @Override public boolean back() {
        return pkg.equals(device.getCurrentPackageName()) && device.pressBack();
    }

    @Override public void pause(long millis) { SystemClock.sleep(millis); }
}
