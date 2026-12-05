package local.matrih.plus.test;

import java.util.ArrayList;
import java.util.Arrays;
import java.util.List;
import java.util.regex.Pattern;

public final class StartupConsentTest {
    private static final class Page implements StartupConsent.Screen {
        final String title;
        final List<String> buttons;
        int clicks;
        int missingMask;
        final List<Integer> delays=new ArrayList<>();
        int steps;
        int disappearsAfter = Integer.MAX_VALUE;
        final List<Integer> timeouts = new ArrayList<>();

        Page(String title, String... buttons) {
            this.title = title;
            this.buttons = Arrays.asList(buttons);
        }

        public boolean contains(String... labels) {
            return steps < disappearsAfter && Arrays.asList(labels).contains(title);
        }

        public boolean find(Pattern labels, int timeout, boolean click) {
            if (!click) return labels.matcher(title).matches();
            if (clicks == buttons.size() || !labels.matcher(buttons.get(clicks)).matches()) {
                throw new AssertionError("Unexpected button " + labels);
            }
            timeouts.add(timeout);
            return (missingMask & (1 << clicks++)) == 0;
        }

        public boolean mandatoryStep() { steps++; return true; }
        public void waitMs(int ms) {delays.add(ms);}
    }

    public static void main(String[] args) {
        Page data = new Page("Выберите, обрабатывать ли ваши данные", "Начать",
            "Использовать бесплатно с рекламой", "Продолжить", "Принять", "Неинтересно");
        if (!StartupConsent.handle(data) || !data.timeouts.equals(Arrays.asList(5000,5000,5000,5000,5000)))
            throw new AssertionError("Data choices");
        Page ads = new Page("Make a choice about your ads", "Get started", "Use for free with ads", "Continue", "Agree");
        if (!StartupConsent.handle(ads) || !ads.timeouts.equals(Arrays.asList(5000,10000,5000,10000)))
            throw new AssertionError("Ad choices");
        if(!data.delays.equals(Arrays.asList(2000,2000,2000,2000,2000)) || !ads.delays.equals(Arrays.asList(3000,3000)))
            throw new AssertionError("Wait sequence");
        for(int mask=0;mask<32;mask++) {
            Page partial=new Page("Choose if we process your data","Get started","Use free of charge with ads","Continue","Agree","Not interested");
            partial.missingMask=mask;
            boolean started=(mask & 1)==0;
            if(StartupConsent.handle(partial)!=started || partial.clicks!=(started?5:1))throw new AssertionError("Data mask " + mask);
        }
        for(int mask=0;mask<16;mask++) {
            Page partial=new Page("Make a choice about your ads","Get started","Use for free with ads","Continue","Agree");
            partial.missingMask=mask;
            if(StartupConsent.handle(partial)!=((mask&8)==0) || partial.clicks!=4)throw new AssertionError("Ad mask " + mask);
        }
        Page continued=new Page("By tapping I agree, you confirm your agreement");
        if(StartupConsent.mandatory(continued,6) || continued.steps!=2)throw new AssertionError("Resumed page");
        Page mandatory = new Page("To use Instagram, we need you to agree");
        if (StartupConsent.handle(mandatory) || mandatory.steps != 8) throw new AssertionError("Step limit");
        for (int lastStep : new int[]{7, 8}) {
            Page disappearing = new Page("To use Instagram, we need you to agree");
            disappearing.disappearsAfter = lastStep;
            if (StartupConsent.handle(disappearing) != (lastStep == 7) || disappearing.steps != lastStep)
                throw new AssertionError("Page disappeared after step " + lastStep);
        }
        if (StartupConsent.mandatoryCandidate(80,39,new int[0],new boolean[0])) throw new AssertionError("Height");
        if (!StartupConsent.mandatoryCandidate(80,40,new int[]{80},new boolean[]{true})) throw new AssertionError("Equal top");
        if (StartupConsent.mandatoryCandidate(80,40,new int[]{10,10},new boolean[]{false,true})) throw new AssertionError("Last label");
        if (StartupConsent.isChoiceScreen(new Page("Reels"))) throw new AssertionError("Ordinary screen");
    }
}
