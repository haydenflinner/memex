// A page someone sends does not file itself: it waits in the receiver's
// "sent to you" tray until they accept it (spec `send.arrive.wait`).
// Suites that share a page as a setup step accept it here. The tray's
// own presses are the send-sheet scene's matter (`scenes/send-sheet.lina`).

/** Wait for the arrival that matches `{ name }` or `{ roster }` on
 *  driver `d`, and accept it the way the tray's Accept does. */
export async function acceptSent(d, { name = null, roster = null, timeout = 90000 } = {}) {
    const test = roster ? `a.page === ${JSON.stringify(roster)}` : `a.name === ${JSON.stringify(name)}`;
    const hit = `__lit.network().arrivals().find((a) => ${test})`;
    await d.waitFor(`!!${hit}`, { timeout, label: `"${name ?? roster.slice(0, 8)}" reaches the tray` });
    await d.eval(`__lit.network().accept(${hit}.page)`, true);
}
