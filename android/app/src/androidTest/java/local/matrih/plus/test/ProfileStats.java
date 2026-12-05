package local.matrih.plus.test;

import java.math.BigDecimal;
import java.util.*;
import java.util.regex.*;

/** Parses only values scoped to a visible profile header field. */
final class ProfileStats {
    static final String[][] IDS = {
        {"action_bar_title"}, {"profile_header_familiar_post_count_value"},
        {"row_profile_header_followers_container", "profile_header_followers_stacked_familiar"},
        {"row_profile_header_following_container", "profile_header_following_stacked_familiar"}
    };
    private static final Pattern HANDLE = Pattern.compile("@?([a-zA-Z0-9._]{1,30})");
    private static final String SPACE = "[\\s\\p{Zs}]*";
    private static final String UNIT = "Thousands ???????????????????????????????????????????????????????????????????????????????????????????????????????????????????????????????????????????????????????????????????????????????????????????????????????????????????????????????????????????????????????????????????????????????????";
    private static final Pattern COUNTER = Pattern.compile("(?iu)^([0-9]+(?:[.,'’ \\u00a0\\u202f][0-9]+)*)"
        + "(?:" + SPACE + "(" + UNIT + "))?$");
    private static final Pattern EXACT = Pattern.compile("[0-9]+|[0-9]{1,3}([.,'’ \\u00a0\\u202f])[0-9]{3}(?:\\1[0-9]{3})*");
    private static final Pattern LABEL = Pattern.compile("(?iu)^(?:публикаци[йяию]|публикации|пост(?:ы|а|ов)?|подписчик(?:и|а|ов)?|подпис(?:ки|ка|ок)|posts?|followers?|following|publicaciones|seguidores|seguidos|подписок|подписку|подписчиков|подписчики|pengikut|mengikuti|postingan|粉丝|关注|帖子)$");

    static String handle(Collection<String> labels) {
        Set<String> names = new TreeSet<>(String.CASE_INSENSITIVE_ORDER);
        for (String label : labels) {
            Matcher match = HANDLE.matcher(label.trim());
            if (match.matches()) names.add(match.group(1));
        }
        return names.size()==1 ? names.iterator().next() : "";
    }

    private static int scale(String unit) {
        switch (unit.toLowerCase(Locale.ROOT).replace(".", "")) {
            case "тыс": case "mil": case "thousand": case "k": return 3;
            case "万": return 4;
            case "млн": case "million": case "m": return 6;
            case "亿": return 8;
            default: return 9;
        }
    }
    private static String digits(String input) {
        StringBuilder result=new StringBuilder();
        for(char c:input.toCharArray()) {
            int value=Character.digit(c,10);
            result.append(value>=0 ? (char)('0'+value) : c=='٬' ? ',' : c=='٫' ? '.' : c);
        }
        return result.toString();
    }
    private static String token(String label, Pattern allowedLabel) {
        // Remove only recognized count labels. An unknown scale (e.g. "12 xyz")
        // must never silently turn into an exact count of twelve.
        String raw=label.trim();
        Matcher words=Pattern.compile("(?iu)^([\\p{L}]+)[:\\s\\p{Zs}]+(.+)$").matcher(raw);
        if(words.matches() && allowedLabel.matcher(words.group(1)).matches()) raw=words.group(2);
        words=Pattern.compile("(?iu)^(.+?)[\\s\\p{Zs}]+([\\p{L}]+)$").matcher(raw);
        if(words.matches() && allowedLabel.matcher(words.group(2)).matches()) raw=words.group(1);
        // Instagram can expose a merged accessibility label such as "0followers"
        // alongside separate numeric and label children.
        words=Pattern.compile("(?iu)^(.*?[\\p{Nd}])([\\p{L}]+)$").matcher(raw);
        if(words.matches() && allowedLabel.matcher(words.group(2)).matches()) raw=words.group(1);
        return raw.trim();
    }

    static Map<String,Object> metric(Collection<String> labels, String field) {
        return metric(labels,field,LABEL);
    }

    static Map<String,Object> threadsFollowers(Collection<String> labels) {
        return metric(labels,"подписчики Threads",Pattern.compile("(?iu)^(?:followers?|подписчик(?:и|а|ов)?|seguidores|pengikut|粉丝)$"));
    }

    private static Map<String,Object> metric(Collection<String> labels, String field, Pattern allowedLabel) {
        String rawExact=null, rawApprox=null;
        Long exact=null;
        BigDecimal rounded=null, resolution=null;
        IllegalArgumentException invalid=new IllegalArgumentException("I couldn't clearly read it:"+field);
        for(String label:labels) {
            if(LABEL.matcher(label.trim()).matches() && !allowedLabel.matcher(label.trim()).matches()) throw invalid;
            String raw=token(label,allowedLabel);
            String normalized=digits(raw);
            if(!Pattern.compile("[0-9]").matcher(normalized).find()) continue;
            Matcher m=COUNTER.matcher(normalized);
            if(!m.matches()) throw invalid;
            String n=m.group(1);
            if(m.group(2)==null) {
                if(!EXACT.matcher(n).matches()) throw invalid;
                long parsed;
                try {parsed=Long.parseLong(n.replaceAll("[^0-9]",""));}
                catch(NumberFormatException bad){throw invalid;}
                if(exact!=null && exact!=parsed) throw invalid;
                exact=parsed;
                if(rawExact==null) rawExact=raw;
            } else {
                if(!n.matches("[0-9]+(?:[.,][0-9]+)?")) throw invalid;
                BigDecimal decimal=new BigDecimal(n.replace(',','.'));
                int power=scale(m.group(2));
                BigDecimal magnitude=decimal.movePointRight(power);
                if(rounded!=null && magnitude.compareTo(rounded)!=0) throw invalid;
                rounded=magnitude;
                resolution=decimal.ulp().movePointRight(power);
                if(rawApprox==null) rawApprox=raw;
            }
        }
        if(rawApprox==null && rawExact==null) throw invalid;
        if(rounded!=null && exact!=null) {
            BigDecimal diff=BigDecimal.valueOf(exact).subtract(rounded);
            if(diff.compareTo(resolution)>=0 || diff.compareTo(resolution.multiply(new BigDecimal("-0.5")))<0) throw invalid;
        }
        Map<String,Object> result=new LinkedHashMap<>();
        result.put("raw",rawApprox!=null ? rawApprox : rawExact);
        result.put("exact",rawApprox!=null ? null : exact);
        return result;
    }
}
