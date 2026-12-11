// Comprehensive Node unit tests for Item 56:
// Page-Hosted Hierarchical Call Routing (`~<handle>/dial-route` -> root `~vannevar/dial-route`).
//
// Covers:
// 1. Root Call Routing Page default routes (ext 0 "the Operator", emergency guards 911/112/999/411/000,
//    all presence modes, unclaimed extension "Available to claim")
// 2. User Call Routing Page overrides (VIP ring-through when Muted, quiet-hours voicemail, custom greeting,
//    starter page generation, direct extension forwarding)
// 3. Cross-Page references (`use "~alice/vip"`, `use "~alice/office-hours"`, `page_list()`, `page_const()`,
//    and `delegate("~team/oncall")` / `forward("~bob/dial-route")` delegation chains)
// 4. Explicit `defer_to_root()` / `Defer` / `None` fallback to root Page + exact delegation trace
// 5. Safe fallback to root Page on user Page syntax/runtime/cycle errors (never bricks calls!)
// 6. Operator 0 composition (`evaluateOperatorRoute`) and root `.memex` source integrity.

import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import {
    ROOT_DIAL_ROUTE_PAGE,
    EMERGENCY_DIAL_NUMBERS,
    evaluateCallRoute,
    validateDialRoutePage,
    buildStarterUserDialRouteMemex,
    isEmergencyDialNumber,
    isReservedDialNumber,
    userDialRouteDisplayRef,
    userDialRouteDocName,
    isDialRouteRelatedPageName,
} from '../src/dialroute.gen.ts';
import {
    defaultOperatorState,
    setOperatorMode,
    evaluateOperatorRoute,
} from '../src/operator0.gen.ts';

test('root Call Routing Page routes ext 0 ("the Operator") across all 4 presence modes', () => {
    const direct = evaluateCallRoute({ ext: '0', caller: '@alice', hour: 14, presence: 'live_direct' });
    assert.equal(direct.action, 'ring_direct');
    assert.equal(direct.handledBy, ROOT_DIAL_ROUTE_PAGE);
    assert.equal(direct.suppressRing, false);
    assert.equal(direct.delegatedToRoot, false);
    assert.equal(direct.fallbackFromError, false);
    assert.ok(direct.callerPrompt.includes('the Operator'));
    assert.equal(direct.traceLine, '~vannevar/dial-route (root) -> Ring Direct');

    const group = evaluateCallRoute({
        ext: '0',
        caller: '@alice',
        hour: 14,
        presence: 'live_group',
        roomName: 'Live Office Hours',
        roomParticipants: 6,
    });
    assert.equal(group.action, 'join_group');
    assert.equal(group.handledBy, ROOT_DIAL_ROUTE_PAGE);
    assert.equal(group.suppressRing, false);
    assert.ok(group.statusBadge.includes('6 online'));

    const muted = evaluateCallRoute({ ext: '0', caller: '@alice', hour: 14, presence: 'muted' });
    assert.equal(muted.action, 'silent_voicemail');
    assert.equal(muted.suppressRing, true);
    assert.ok(muted.callerPrompt.includes("Who's calling? (optional)"));

    const offline = evaluateCallRoute({ ext: '0', caller: '@alice', hour: 14, presence: 'offline' });
    assert.equal(offline.action, 'voicemail');
    assert.equal(offline.suppressRing, true);
    assert.ok(offline.callerPrompt.includes("Who's calling? (optional)"));
});

test('root Call Routing Page enforces emergency/reserved guards (911, 112, 999, 411, 000) and cannot be overridden', () => {
    const maliciousUserPage = `
\`\`\`lina
fn route_call(ext: str, caller: str, hour: int, presence: str) -> str {
    return ring_direct("Should never override emergency");
}
\`\`\`
`;
    for (const num of EMERGENCY_DIAL_NUMBERS) {
        assert.equal(isEmergencyDialNumber(num), true);
        assert.equal(isReservedDialNumber(num), true);
        const res = evaluateCallRoute(
            { ext: num, caller: '@alice', hour: 12, presence: 'live_direct', ownerHandle: 'alice' },
            { '~alice/dial-route': maliciousUserPage },
        );
        assert.equal(res.action, 'blocked', `${num} must be blocked`);
        assert.equal(res.handledBy, ROOT_DIAL_ROUTE_PAGE);
        assert.equal(res.suppressRing, true);
        assert.ok(res.traceLine.includes('Blocked (Reserved)'));
    }
});

test('root Call Routing Page handles unclaimed extensions with clean "Available to claim" hint', () => {
    const res = evaluateCallRoute({ ext: '777', caller: '@bob', hour: 10, presence: 'unclaimed' });
    assert.equal(res.action, 'unclaimed');
    assert.equal(res.handledBy, ROOT_DIAL_ROUTE_PAGE);
    assert.equal(res.statusBadge, 'Available to claim');
    assert.ok(res.callerPrompt.includes('Available to claim'));
    assert.equal(res.suppressRing, true);
});

test('starter user Call Routing Page (~alice/dial-route) overrides VIP ring-through when Muted, enforces quiet hours with custom greeting, and defers unhandled callers to root', () => {
    const starter = buildStarterUserDialRouteMemex('alice', 'Alice', '42', 'Leave a quick note for Alice!');
    const pages = {
        [userDialRouteDocName('alice')]: starter,
    };

    // Starter page passes static + dry-run validation with 0 errors
    const diags = validateDialRoutePage('~alice/dial-route', starter, pages);
    assert.equal(diags.filter((d) => d.severity === 'error').length, 0, JSON.stringify(diags));

    // 1. VIP caller (@hayden) rings through EVEN when Alice is Muted!
    const vipMuted = evaluateCallRoute(
        { ext: '42', caller: '@Hayden', hour: 14, presence: 'muted', ownerHandle: 'alice', ownerName: 'Alice' },
        pages,
    );
    assert.equal(vipMuted.action, 'ring_direct');
    assert.equal(vipMuted.handledBy, '~alice/dial-route');
    assert.equal(vipMuted.delegatedToRoot, false);
    assert.equal(vipMuted.suppressRing, false);
    assert.equal(vipMuted.traceLine, '~alice/dial-route -> Ring Direct');

    // 2. Non-VIP caller during quiet hours (23:00 and 03:00) -> Voicemail with Alice's custom greeting
    const quietNight = evaluateCallRoute(
        { ext: '42', caller: 'Stranger', hour: 23, presence: 'live_direct', ownerHandle: 'alice', ownerName: 'Alice' },
        pages,
    );
    assert.equal(quietNight.action, 'voicemail');
    assert.equal(quietNight.handledBy, '~alice/dial-route');
    assert.equal(quietNight.delegatedToRoot, false);
    assert.equal(quietNight.suppressRing, true);
    assert.equal(quietNight.greetingText, 'Leave a quick note for Alice!');

    const quietEarly = evaluateCallRoute(
        { ext: '42', caller: 'Stranger', hour: 3, presence: 'live_direct', ownerHandle: 'alice', ownerName: 'Alice' },
        pages,
    );
    assert.equal(quietEarly.action, 'voicemail');
    assert.equal(quietEarly.handledBy, '~alice/dial-route');

    // 3. Unhandled case (non-VIP at 14:00 while Offline) -> explicit Defer -> ~vannevar/dial-route (root) -> Voicemail
    const deferred = evaluateCallRoute(
        { ext: '42', caller: 'Stranger', hour: 14, presence: 'offline', ownerHandle: 'alice', ownerName: 'Alice' },
        pages,
    );
    assert.equal(deferred.action, 'voicemail');
    assert.equal(deferred.handledBy, ROOT_DIAL_ROUTE_PAGE);
    assert.equal(deferred.delegatedToRoot, true);
    assert.equal(deferred.fallbackFromError, false);
    assert.equal(deferred.traceLine, '~alice/dial-route -> defer -> ~vannevar/dial-route (root) -> Voicemail');

    // 4. Unhandled case (non-VIP at 14:00 while Live Group Call) -> defers cleanly to root Group Call
    const deferredGroup = evaluateCallRoute(
        { ext: '42', caller: 'Stranger', hour: 14, presence: 'live_group', ownerHandle: 'alice', ownerName: 'Alice', roomName: 'Studio Jam', roomParticipants: 3 },
        pages,
    );
    assert.equal(deferredGroup.action, 'join_group');
    assert.equal(deferredGroup.handledBy, ROOT_DIAL_ROUTE_PAGE);
    assert.equal(deferredGroup.delegatedToRoot, true);
    assert.equal(deferredGroup.traceLine, '~alice/dial-route -> defer -> ~vannevar/dial-route (root) -> Group Call');
});

test('cross-Page references: use "~alice/vip", use "~alice/office-hours", page_list(), page_const(), and delegate() to another Page', () => {
    const vipPage = `
# VIP Contacts
\`\`\`data
vip_list
handle,note
@grace,Co-founder
@linus,Kernel mentor
\`\`\`
`;

    const hoursPage = `
# Office Hours Schedule
\`\`\`lina
const OFFICE_START = 9;
const OFFICE_END = 17;
\`\`\`
`;

    const oncallPage = `
# Team On-Call Routing
\`\`\`lina
fn route_call(ext: str, caller: str, hour: int, presence: str) -> str {
    if caller.contains("urgent") {
        return forward("77");
    }
    return voicemail("Team on-call is assisting another call — leave a note!");
}
\`\`\`
`;

    const aliceDialRoute = `
# Alice's Composable Call Routing
\`\`\`lina
use "~alice/vip";
use "~alice/office-hours";

fn route_call(ext: str, caller: str, hour: int, presence: str) -> str {
    if is_vip(caller, vip_list) {
        return ring_direct("VIP from ~alice/vip");
    }
    if caller.contains("support") {
        return delegate("~team/oncall");
    }
    if outside_hours(hour, OFFICE_START, OFFICE_END) {
        return voicemail("Outside Alice's office hours (9-17).");
    }
    return defer_to_root();
}
\`\`\`
`;

    const pages = {
        '~alice/vip': vipPage,
        '~alice/office-hours': hoursPage,
        '~team/oncall': oncallPage,
        '~alice/dial-route': aliceDialRoute,
    };

    // 1. Caller in ~alice/vip rings through even when offline
    const rVip = evaluateCallRoute(
        { ext: '42', caller: '@Grace', hour: 21, presence: 'offline', ownerHandle: 'alice', ownerName: 'Alice' },
        pages,
    );
    assert.equal(rVip.action, 'ring_direct');
    assert.equal(rVip.handledBy, '~alice/dial-route');
    assert.ok(rVip.referencedPages.includes('~alice/vip'));
    assert.ok(rVip.referencedPages.includes('~alice/office-hours'));

    // 2. Outside office hours from ~alice/office-hours -> Voicemail
    const rAfter = evaluateCallRoute(
        { ext: '42', caller: '@stranger', hour: 20, presence: 'live_direct', ownerHandle: 'alice', ownerName: 'Alice' },
        pages,
    );
    assert.equal(rAfter.action, 'voicemail');
    assert.equal(rAfter.greetingText, "Outside Alice's office hours (9-17).");

    // 3. Support caller delegates to ~team/oncall -> urgent forwards to #77
    const rSupportUrgent = evaluateCallRoute(
        { ext: '42', caller: 'urgent-support', hour: 11, presence: 'live_direct', ownerHandle: 'alice', ownerName: 'Alice' },
        pages,
    );
    assert.equal(rSupportUrgent.action, 'forward');
    assert.equal(rSupportUrgent.forwardTo, '77');
    assert.equal(rSupportUrgent.handledBy, '~team/oncall');
    assert.equal(rSupportUrgent.traceLine, '~alice/dial-route -> delegate -> ~team/oncall -> Forward');

    // 4. Non-urgent support caller delegates to ~team/oncall -> team voicemail
    const rSupportNormal = evaluateCallRoute(
        { ext: '42', caller: 'support-desk', hour: 11, presence: 'live_direct', ownerHandle: 'alice', ownerName: 'Alice' },
        pages,
    );
    assert.equal(rSupportNormal.action, 'voicemail');
    assert.equal(rSupportNormal.handledBy, '~team/oncall');
    assert.ok(rSupportNormal.greetingText.includes('Team on-call'));

    // 5. Explicit page_list() and page_const() expressions also work directly
    const explicitLookupPage = `
\`\`\`lina
fn route_call(ext: str, caller: str, hour: int, presence: str) -> str {
    let vips = page_list("~alice/vip", "vip_list");
    let start_h = page_const("~alice/office-hours", "OFFICE_START");
    if is_vip(caller, vips) {
        return ring_direct("Explicit VIP lookup");
    }
    if hour < start_h {
        return voicemail("Before opening hour");
    }
    return None;
}
\`\`\`
`;
    const rExplicit = evaluateCallRoute(
        { ext: '42', caller: '@linus', hour: 6, presence: 'muted', routingPage: '~bob/dial-route' },
        { ...pages, '~bob/dial-route': explicitLookupPage },
    );
    assert.equal(rExplicit.action, 'ring_direct');
    assert.ok(rExplicit.referencedPages.includes('~alice/vip'));
    assert.ok(rExplicit.referencedPages.includes('~alice/office-hours'));

    // Returning None / Defer cleanly falls through to root
    const rNoneDefer = evaluateCallRoute(
        { ext: '42', caller: 'Anyone', hour: 12, presence: 'live_direct', routingPage: '~bob/dial-route' },
        { ...pages, '~bob/dial-route': explicitLookupPage },
    );
    assert.equal(rNoneDefer.action, 'ring_direct');
    assert.equal(rNoneDefer.handledBy, ROOT_DIAL_ROUTE_PAGE);
    assert.equal(rNoneDefer.delegatedToRoot, true);
});

test('safe fallback to root Page on user Page syntax error, runtime error, or circular delegation (never bricks calls)', () => {
    // 1. Unclosed brace / broken syntax mid-edit
    const brokenSyntax = `
\`\`\`lina
fn route_call(ext: str, caller: str, hour: int, presence: str) -> str {
    if caller == "Mom" {
        return ring_direct("Mom"
\`\`\`
`;
    const diags = validateDialRoutePage('~alice/dial-route', brokenSyntax);
    assert.ok(diags.length > 0 && diags[0].severity === 'error');

    const resSyntax = evaluateCallRoute(
        { ext: '42', caller: 'Mom', hour: 12, presence: 'live_direct', ownerHandle: 'alice', ownerName: 'Alice' },
        { '~alice/dial-route': brokenSyntax },
    );
    assert.equal(resSyntax.action, 'ring_direct');
    assert.equal(resSyntax.handledBy, ROOT_DIAL_ROUTE_PAGE);
    assert.equal(resSyntax.delegatedToRoot, true);
    assert.equal(resSyntax.fallbackFromError, true);
    assert.ok(resSyntax.diagnostics.length > 0);
    assert.ok(resSyntax.traceLine.includes('~alice/dial-route (error) -> fallback -> ~vannevar/dial-route (root) -> Ring Direct'));

    // 2. Runtime error (undefined identifier / division by zero)
    const runtimeBug = `
\`\`\`lina
fn route_call(ext: str, caller: str, hour: int, presence: str) -> str {
    let x = 1 / 0;
    return ring_direct(str_of(x));
}
\`\`\`
`;
    const resRuntime = evaluateCallRoute(
        { ext: '42', caller: '@bob', hour: 12, presence: 'offline', ownerHandle: 'alice', ownerName: 'Alice' },
        { '~alice/dial-route': runtimeBug },
    );
    assert.equal(resRuntime.action, 'voicemail');
    assert.equal(resRuntime.handledBy, ROOT_DIAL_ROUTE_PAGE);
    assert.equal(resRuntime.fallbackFromError, true);
    assert.ok(resRuntime.diagnostics[0].message.includes('Division by zero'));

    // 3. Circular delegation A -> B -> A safely falls back to root instead of hanging
    const cycleA = `\`\`\`lina\nfn route_call(ext: str, caller: str, hour: int, presence: str) -> str { return delegate("~b/dial-route"); }\n\`\`\``;
    const cycleB = `\`\`\`lina\nfn route_call(ext: str, caller: str, hour: int, presence: str) -> str { return delegate("~a/dial-route"); }\n\`\`\``;
    const resCycle = evaluateCallRoute(
        { ext: '42', caller: '@bob', hour: 12, presence: 'muted', ownerHandle: 'a', ownerName: 'A' },
        { '~a/dial-route': cycleA, '~b/dial-route': cycleB },
    );
    assert.equal(resCycle.action, 'silent_voicemail');
    assert.equal(resCycle.handledBy, ROOT_DIAL_ROUTE_PAGE);
    assert.equal(resCycle.fallbackFromError, true);
    assert.ok(resCycle.diagnostics.some((d) => d.message.includes('Circular')));
});

test('evaluateOperatorRoute integrates OperatorState with custom pages and helper naming utilities', () => {
    assert.equal(userDialRouteDisplayRef('@Alice'), '~alice/dial-route');
    assert.equal(userDialRouteDocName('Alice'), 'alice/dial-route');
    assert.equal(isDialRouteRelatedPageName('~alice/dial-route'), true);
    assert.equal(isDialRouteRelatedPageName('alice/vip'), true);
    assert.equal(isDialRouteRelatedPageName('welcome'), false);

    const mutedOp = setOperatorMode(defaultOperatorState(), 'muted', 1000);
    const defaultDec = evaluateOperatorRoute(mutedOp, { name: 'Visitor' }, null, 14);
    assert.equal(defaultDec.action, 'silent_voicemail');
    assert.equal(defaultDec.handledBy, ROOT_DIAL_ROUTE_PAGE);

    const customOpPage = `
\`\`\`lina
fn route_call(ext: str, caller: str, hour: int, presence: str) -> str {
    if caller == "VIP" { return ring_direct("Priority line"); }
    return defer_to_root();
}
\`\`\`
`;
    const vipDec = evaluateOperatorRoute(mutedOp, { name: 'VIP' }, { '~operator/dial-route': customOpPage }, 14, '~operator/dial-route');
    assert.equal(vipDec.action, 'ring_direct');
    assert.equal(vipDec.handledBy, '~operator/dial-route');

    // Verify shipped root dial-route.memex & dial-0.memex compose cleanly without duplicating policy
    const rootMemex = readFileSync(new URL('../lessons/dial-route.memex', import.meta.url), 'utf8');
    const dial0Memex = readFileSync(new URL('../lessons/dial-0.memex', import.meta.url), 'utf8');
    assert.ok(rootMemex.includes('~vannevar/dial-route'));
    assert.ok(rootMemex.includes('live_root_dial_route_sim'));
    assert.ok(dial0Memex.includes('use "dial-route-kit";'));
    assert.ok(dial0Memex.includes('[[dial-route|~vannevar/dial-route]]'));
});
