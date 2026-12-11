package family.nina.app;

import java.net.URI;

/** Links: ticket links in shared text and incoming intent URLs. */
public final class LinksTest {
    private static int passed = 0;

    private static void check(boolean ok, String what) {
        if (!ok) throw new AssertionError(what);
        passed++;
    }

    private static void checkEq(String got, String want, String what) {
        if (!want.equals(got)) throw new AssertionError(what + ": got=" + got + " want=" + want);
        passed++;
    }

    private static String open(String url) {
        URI u = URI.create(url);
        return Links.requestFragment(null, u.getRawPath(), u.getRawFragment());
    }

    public static void main(String[] args) {
        check("#t=AbC-_1.2~x%3D".equals(Links.ticketFragment("https://nina.family/#t=AbC-_1.2~x%3D")), "a pairing link is a ticket");
        check("#t=abc".equals(Links.ticketFragment("  https://nina.family/#t=abc\n")), "surrounding space is trimmed");
        check("#t=abc".equals(Links.ticketFragment("http://192.168.0.2:5199/#t=abc")), "a devnet host works too");
        check(Links.ticketFragment("look at https://nina.family/#t=abc") == null, "a sentence with a link is a note");
        check(Links.ticketFragment("https://nina.family/#/welcome") == null, "a page link is a note");
        check(Links.ticketFragment("#t=abc") == null, "a bare fragment is not a link");
        check(Links.ticketFragment("https://nina.family/#t=a b") == null, "no spaces");
        check(Links.ticketFragment("https://nina.family/#t=<script>") == null, "odd characters refused");
        check(Links.ticketFragment(null) == null, "null is nothing");

        // Tilde-path page and bare-handle links for both Nina and Vannevar brands.
        checkEq(open("https://nina.family/~nina/games/pong"), "#/nina%2Fgames%2Fpong", "Nina /~owner/page link");
        checkEq(open("https://app.vannevar.tech/~nina/games/pong"), "#/nina%2Fgames%2Fpong", "Vannevar /~owner/page link");
        checkEq(open("https://nina.family/~Nina/games/pong"), "#/nina%2Fgames%2Fpong", "mixed-case handle normalized");
        checkEq(open("https://nina.family/%7Enina/games/pong"), "#/nina%2Fgames%2Fpong", "percent-encoded %7E normalized");
        checkEq(open("https://nina.family/%7ealice.smith/garden"), "#/alice.smith%2Fgarden", "dotted handle + %7e");
        checkEq(open("https://nina.family/~alice"), "#/~alice", "bare /~handle landing");
        checkEq(open("https://nina.family/~Alice.Smith/"), "#/~alice.smith", "dotted bare /~handle with trailing slash");
        checkEq(open("https://nina.family/~nina/games/pong#@10.0,-4.5,0.750"), "#/nina%2Fgames%2Fpong@10.0,-4.5,0.750", "/~page with camera fragment");
        checkEq(open("https://app.vannevar.tech/~nina/games/pong#@1.0,2.0,1.000!gf"), "#/nina%2Fgames%2Fpong@1.0,2.0,1.000!gf", "/~page with camera and flags");
        checkEq(open("https://nina.family/~nina/games/pong#~step:abc123"), "#/nina%2Fgames%2Fpong~step:abc123", "/~page with fn fragment");
        checkEq(open("https://nina.family/~alice/talks/intro#?slide=3"), "#/alice%2Ftalks%2Fintro?slide=3", "/~page with slide fragment");
        checkEq(open("https://app.vannevar.tech/~nina/reference/a-modest-proposal#?pin=v1.ABc-def"), "#/nina%2Freference%2Fa-modest-proposal?pin=v1.ABc-def", "/~page with pin fragment");
        checkEq(open("https://nina.family/~alice/my%20page/"), "#/alice%2Fmy%20page", "encoded space and trailing slash");
        checkEq(open("https://nina.family/~o'neil/notes"), "#/o'neil%2Fnotes", "apostrophe stays unescaped like encodeURIComponent");
        checkEq(open("https://nina.family/~Gr%C3%B6%C3%9Fe/%C3%BCbung"), "#/gr%C3%B6%C3%9Fe%2F%C3%BCbung", "UTF-8 handle lowercased + UTF-8 slug");
        checkEq(open("https://nina.family/~alice/a+b"), "#/alice%2Fa%2Bb", "plus in path is literal plus, not space");

        // Fragment precedence, non-tilde paths, and intent hash extra.
        checkEq(open("https://nina.family/~nina/games/pong#t=link.abc"), "#t=link.abc", "ticket fragment wins over path");
        checkEq(open("https://nina.family/~nina/games/pong#/games%2Fchess"), "#/games%2Fchess", "explicit #/ fragment wins over path");
        checkEq(open("https://nina.family/~nina/games/pong#calls"), "#calls", "call-state fragment wins over path");
        checkEq(open("https://nina.family/~nina/games/pong#dial=392"), "#dial=392", "dial fragment wins over path");
        checkEq(open("https://nina.family/~nina/games/pong#claim=Hayden"), "#claim=Hayden", "claim fragment wins over path");
        checkEq(open("https://nina.family/~nina/games/pong#start"), "#/nina%2Fgames%2Fpong", "non-request fragment dropped on page path");
        checkEq(open("https://nina.family/~nina/games/pong#"), "#/nina%2Fgames%2Fpong", "empty fragment on page path");
        checkEq(open("https://nina.family/"), "", "root has no fragment");
        checkEq(open("https://nina.family/#/pong@1.0,2.0,1.000"), "#/pong@1.0,2.0,1.000", "old hash link preserved");
        checkEq(open("https://nina.family/#t=AbC%3D"), "#t=AbC%3D", "encoded ticket fragment preserved");
        checkEq(open("https://nina.family/index.html#start"), "#start", "index.html keeps fragment");
        checkEq(open("https://nina.family/#dial=392"), "#dial=392", "dial fragment preserved");
        checkEq(open("https://nina.family/privacy/"), "", "non-tilde site path is not a page");
        checkEq(open("https://nina.family/games/pong"), "", "legacy flat-root path is not a tilde page");
        checkEq(open("https://nina.family/nina/reference/a-modest-proposal#@1,2,3!gf"), "#/nina%2Freference%2Fa-modest-proposal@1,2,3!gf", "legacy /nina/* path preserved with fragment");
        checkEq(open("https://app.vannevar.tech/vannevar/manifesto"), "#/vannevar%2Fmanifesto", "legacy /vannevar/* path preserved");
        checkEq(open("https://nina.family/nina"), "#/~nina", "legacy bare /nina preserved");
        checkEq(open("https://nina.family/nina/notes.txt"), "", "legacy /nina dotted file rejected");
        checkEq(open("https://nina.family/notes.txt"), "", "file path is not a page");
        checkEq(open("https://nina.family/~alice/notes.txt"), "", "dotted slug segment is not a page");
        checkEq(open("https://nina.family/__push"), "", "underscore root is not a page");
        checkEq(open("https://nina.family/.well-known/assetlinks.json"), "", "dot root is not a page");
        checkEq(Links.requestFragment(null, "/%E0%A4%A", null), "", "broken percent escape names no page");
        checkEq(Links.requestFragment(null, "/%ZZ", null), "", "non-hex percent escape names no page");
        checkEq(Links.requestFragment("t=abc", "/~nina/games/pong", null), "#t=abc", "hash extra wins over path");
        checkEq(Links.requestFragment("#/welcome", null, null), "#/welcome", "hash extra with leading #");
        checkEq(Links.requestFragment(null, null, null), "", "null intent data");

        System.out.println("LinksTest: " + passed + " checks passed");
    }
}
