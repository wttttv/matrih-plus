package local.matrih.plus.test;

import android.app.UiAutomation;
import androidx.test.uiautomator.UiDevice;
import java.io.IOException;
import org.json.JSONObject;

final class ThreadsMessagePhone {
    static String run(UiAutomation automation,UiDevice device,String pkg,JSONObject request,FeedPost.Host host) throws Exception {
        SelectedCommentsPhone snapshot=new SelectedCommentsPhone(automation,pkg);
        ThreadsDirectMessage.Screen screen=new ThreadsDirectMessage.Screen() {
            @Override public SelectedComments.Node root() throws IOException {return snapshot.root();}
            @Override public void pause(long millis) {snapshot.pause(millis);}
            @Override public boolean back() {return pkg.equals(device.getCurrentPackageName()) && device.pressBack();}
        };
        ThreadsDirectMessage.Journal journal=new ThreadsDirectMessage.Journal() {
            @Override public String permit(String owner,String recipient) throws Exception {
                String answer=host.query(new JSONObject().put("event","threads_message_permit").put("owner",owner).put("recipient",recipient));
                if (answer==null) throw new IOException("Mac didn't allow shipping");
                return answer;
            }
            @Override public void result(String permit,String outcome) throws Exception {
                String response=host.query(new JSONObject().put("event","threads_message_result").put("permit",permit).put("outcome",outcome));
                if (!"ok".equals(response)) throw new IOException("Mac did not save the result of sending");
            }
        };
        return new ThreadsDirectMessage(screen,journal,request.getString("owner"),request.getString("recipient"),
            request.getString("message")).run();
    }
}
