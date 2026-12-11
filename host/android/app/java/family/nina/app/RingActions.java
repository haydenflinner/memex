package family.nina.app;

import java.util.UUID;

final class RingActions {
    static final String ACTION_EXTRA = "nina.phone";
    static final String TOKEN_EXTRA = "nina.phone.token";

    enum Command { ANSWER, DECLINE }

    final String token = UUID.randomUUID().toString();

    Command authenticate(String action, String candidate) {
        if (!token.equals(candidate)) return null;
        if ("answer".equals(action)) return Command.ANSWER;
        if ("decline".equals(action)) return Command.DECLINE;
        return null;
    }
}
