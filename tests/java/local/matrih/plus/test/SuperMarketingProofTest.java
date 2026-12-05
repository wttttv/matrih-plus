package local.matrih.plus.test;

import java.util.Arrays;
import java.util.List;
import local.matrih.plus.test.SelectedComments.Node;

public final class SuperMarketingProofTest {
    private static Node node(String id, String text, String description, Node... children) {
        return new Node(id, text, description, -1, null, null, null, Arrays.asList(children));
    }

    private static Node box(String id, Node... children) { return node(id, "", "", children); }

    private static Node post(String author, Node... additional) {
        return box("PermalinkScreen", box("FeedPostRow", node("post_shortcode", "ABC123", ""),
            node("post_author_username", author, ""), node("feed_post_text", "Measured caption", ""), box("post_metadata", additional)));
    }

    private static void equal(Object expected, Object actual) {
        if (!expected.equals(actual)) throw new AssertionError("Expected " + expected + ", got " + actual);
    }

    public static void main(String[] args) {
        PostActions exact = new PostActions(true, "ABC123", "owner");
        equal("ABC123", PostActions.campaignPostCode(post("alice"), "alice", true));
        equal("", PostActions.campaignPostCode(post("bob"), "alice", true));
        equal("", PostActions.campaignPostCode(post("alice", node("post_shortcode", "OTHER123", "")), "alice", true));
        equal("Measured caption", exact.campaignCaption(post("alice")));
        equal("", exact.campaignCaption(post("alice", node("post_caption", "Different", ""))));
        equal("", PostActions.campaignPostCode(box("suggested_posts", post("alice")), "alice", true));
        Node feedRow = box("FeedPostRow", node("post_shortcode", "AAA123", ""), node("post_author_username", "alice", ""));
        equal("", PostActions.campaignPostCode(box("MainFeedScreen", feedRow), "alice", true));
        equal("", PostActions.campaignPostCode(box("", post("alice"), box("PermalinkScreen")), "alice", true));
        equal("", PostActions.campaignPostCode(box("", post("alice"), box("challenge_webview")), "alice", true));
        for (String id : List.of("profile_screen", "ProfileScreen")) {
            equal(true, PostActions.campaignProfileOnly(box(id)));
            equal(false, PostActions.campaignProfileOnly(box("", box(id), post("alice"))));
            equal(false, PostActions.campaignProfileOnly(box(id, post("alice"))));
        }
        Node first = new Node("preview_clip_thumbnail", "", "", 0, null, null, null, List.of());
        Node second = new Node("preview_clip_thumbnail", "", "", 0, null, null, null, List.of());
        Node nextRow = new Node("preview_clip_thumbnail", "", "", 1, null, null, null, List.of());
        equal(second, ProfileActionPhone.campaignTile(List.of(first, second, nextRow), 1, false));
        equal(nextRow, ProfileActionPhone.campaignTile(List.of(first, second, nextRow), 2, false));
        if (ProfileActionPhone.campaignTile(List.of(nextRow, second), 1, false) != null ||
            ProfileActionPhone.campaignTile(List.of(first, second), 1, true) != null)
            throw new AssertionError("Invalid grid or linear row accepted");
        equal("AAA123", PostActions.campaignRowCode(feedRow, true));
        if (PostActions.campaignRowCode(box("FeedPostRow", node("post_shortcode", "AAA123", "BBB123")), true) != null)
            throw new AssertionError("Conflicting profile row identity accepted");

        Node profile = box("profile_screen", node("profile_header_username", "alice", ""),
            node("profile_header_message_button", "Message", ""));
        ProfileAction.Profile scope = ProfileAction.profile(profile, false);
        if (scope == null || ProfileAction.messageButton(scope) == null) throw new AssertionError("Profile message button not found");
        Node mismatched = box("profile_screen", node("profile_header_username", "alice", ""),
            node("profile_header_message_button", "Message", "Follow"));
        if (ProfileAction.messageButton(ProfileAction.profile(mismatched, false)) != null)
            throw new AssertionError("Conflicting message label accepted");
        System.out.println("Super Marketing JVM: post identity, scoped caption, unrelated ancestor and message control passed");
    }
}
