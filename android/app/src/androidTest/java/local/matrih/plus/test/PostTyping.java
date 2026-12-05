package local.matrih.plus.test;

import android.os.SystemClock;
import androidx.test.uiautomator.UiDevice;
import java.io.IOException;
import java.util.regex.Pattern;

final class PostTyping {
    interface Capability {boolean fast() throws IOException;}
    interface User { String option() throws IOException; }
    static void enter(UiDevice device,String value) throws IOException {
        if (value.isEmpty()) return;
        String version=device.executeShellCommand("am broadcast -a MATRIH_TYPING_VERSION -p local.matrih.plus");
        enter(device,value,() -> "",() -> version.contains("data=\"fast_input_v2"));
    }
    static void enter(UiDevice device,String value,User user,Capability fastInput) throws IOException {
        if (value.isEmpty()) return;
        if (!fastInput.fast()) {
            legacyCaption(device,value,user);
            return;
        }
        String encoded=android.util.Base64.encodeToString(value.getBytes(java.nio.charset.StandardCharsets.UTF_8),android.util.Base64.NO_WRAP);
        device.executeShellCommand("am broadcast"+user.option()+" -a MATRIH_SIMULATE_TYPING -p local.matrih.plus --es text "+encoded);
        java.util.regex.Matcher words=Pattern.compile("[^\\p{Z}\\s]+").matcher(value);
        long count=0;
        while(words.find()) count++;
        SystemClock.sleep(count>0 ? 150+500*count : 500);
    }

    private static void legacyCaption(UiDevice device,String value,User user) throws IOException {
        sendLegacyText(device,user,"ADB_CLEAR_TEXT","");
        String[] lines=value.split("\\n",-1);
        for(int line=0;line<lines.length;line++){
            if(line>0){sendLegacyText(device,user,"ADB_INPUT_TEXT","\n");SystemClock.sleep(100);}
            java.util.regex.Matcher words=Pattern.compile("[^\\p{Z}\\s]+").matcher(lines[line]);
            boolean first=true;
            while(words.find()){
                if(!first){
                    sendLegacyText(device,user,"ADB_INPUT_TEXT"," ");
                    SystemClock.sleep(java.util.concurrent.ThreadLocalRandom.current().nextInt(200,500));
                }
                sendLegacyText(device,user,"ADB_INPUT_TEXT",words.group());
                SystemClock.sleep(150);
                first=false;
            }
        }
        SystemClock.sleep(800);
    }

    private static void sendLegacyText(UiDevice device,User user,String action,String text) throws IOException {
        String data=android.util.Base64.encodeToString(text.getBytes(java.nio.charset.StandardCharsets.UTF_8),android.util.Base64.NO_WRAP);
        String reply=device.executeShellCommand("am broadcast"+user.option()+" -a "+action+" -p local.matrih.plus"+(data.isEmpty()?"":" --es text "+data));
        if(!reply.contains("result=-1"))throw new IOException("The keyboard did not accept the command to enter the signature");
    }

}
