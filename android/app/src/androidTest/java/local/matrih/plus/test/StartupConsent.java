package local.matrih.plus.test;

import java.util.regex.Pattern;
import java.util.Arrays;
import java.util.stream.Collectors;

/** Recognizes supported startup choices in the visible UI. */
final class StartupConsent {
    interface Screen {
        boolean contains(String... labels);
        boolean find(Pattern labels, int timeoutMs, boolean click);
        boolean mandatoryStep();
        void waitMs(int delay);
    }
    static final String[] DATA = {"Choose if we process your data", "Выберите, обрабатывать ли ваши данные", "选择我们是否处理你的数据", "Pilih apakah kami memproses data kamu", "Виберіть, чи обробляти ваші дані"};
    static final String[] ADS = {"Make a choice about your ads", "Сделайте выбор в отношении рекламы", "对你的广告做出选择", "Buat pilihan tentang iklan kamu", "Зробіть вибір щодо реклами"};
    static final String[] MANDATORY = {"To use Instagram, we need you to agree"};
    static final String[] START = {"Get started", "Начать", "开始", "Mulai", "Почати"};
    static final String[] FREE_DATA = {"Use free of charge with ads", "Использовать бесплатно с рекламой", "免费使用（含广告）", "Gunakan gratis dengan iklan", "Використовувати безкоштовно з рекламою"};
    static final String[] FREE_ADS = {"Use for free with ads", "Использовать бесплатно с рекламой", "免费使用（含广告）", "Gunakan gratis dengan iklan", "Використовувати безкоштовно з рекламою"};
    static final String[] NEXT = {"Continue", "Продолжить", "继续", "Lanjutkan", "Продовжити"};
    static final String[] AGREE = {"Agree", "Принять", "同意", "Setuju", "Погодитися"};
    static final String[] DECLINE_MORE = {"Not interested", "Неинтересно", "不感兴趣", "Tidak tertarik", "Нецікаво"};
    static Pattern exact(String... values) {
        return Pattern.compile(Arrays.stream(values).map(Pattern::quote).collect(Collectors.joining("|")));
    }
    static boolean isChoiceScreen(Screen screen) {
        return screen.contains(DATA) || screen.contains(ADS) || screen.contains(MANDATORY);
    }
    static final class ScrollOnHost extends RuntimeException {
        int next;
    }
    private static boolean onMandatoryPage(Screen screen) {
        return screen.contains(MANDATORY) || screen.contains("By tapping I agree, you confirm your agreement");
    }
    static boolean mandatory(Screen screen,int first) {
        for(int i=first;i<8;i++) {
            if(!onMandatoryPage(screen))return true;
            try { if(!screen.mandatoryStep())break; }
            catch(ScrollOnHost scroll){scroll.next=i+1;throw scroll;}
        }
        return false;
    }
    static boolean handle(Screen screen) {
        if (screen.contains(MANDATORY)) return mandatory(screen,0);
        if (screen.contains(DATA)) {
            if (!screen.find(exact(DATA),3000,false))return false;
            for (String[] labels:new String[][]{START,FREE_DATA,NEXT,AGREE,DECLINE_MORE}) {
                screen.waitMs(2000);
                if(!screen.find(exact(labels),5000,true) && labels==START)return false;
            }
            return true;
        }
        if (screen.contains(ADS)) {
            String[][] buttons={START,FREE_ADS,NEXT,AGREE};
            int[] waits={5000,10000,5000,10000};
            for(int i=0;i<3;i++){
                screen.find(exact(buttons[i]),waits[i],true);
                if(i==0 || i==2)screen.waitMs(3000);
            }
            return screen.find(exact(AGREE),waits[3],true);
        }
        return false;
    }
    static boolean mandatoryCandidate(int top, int height, int[] labelTops, boolean[] optional) {
        if(height<40)return false;
        int nearest=-1;
        for(int i=0;i<labelTops.length;i++)
            if(labelTops[i]<top && (nearest<0 || labelTops[i]>=labelTops[nearest]))nearest=i;
        return nearest<0 || !optional[nearest];
    }
    private StartupConsent(){}
}
