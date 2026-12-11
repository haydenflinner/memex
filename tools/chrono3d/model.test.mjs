import test from 'node:test';
import assert from 'node:assert/strict';
import {
    newGame, act, apply, SOLUTION, positionsAt, plateHeldAt, gateOpenAt,
    START, PLATE, GATE, orientationOutcome,
} from './chrono3d-model.mjs';

test('the first copy starts at the start and the gate is shut', () => {
    const g = newGame();
    assert.deepEqual(g.pos, START);
    assert.equal(g.t, 0);
    assert.equal(gateOpenAt(g, 0), false);
    assert.deepEqual(positionsAt(g, 0), [{ seg: 0, ...START }]);
});

test('a plate hold is a reservation in objective time', () => {
    const g = newGame();
    apply(g, ['right', 'wait', 'wait']);
    assert.equal(g.t, 3);
    assert.equal(plateHeldAt(g, 1), true);
    assert.equal(plateHeldAt(g, 3), true);
    assert.equal(gateOpenAt(g, 3), true);
    assert.equal(plateHeldAt(g, 4), false);
});

test('vertical time movement is physical: your own copy blocks the shaft', () => {
    const g = newGame();
    apply(g, ['right', 'wait']);
    const before = g.hazards;
    const ok = act(g, 'timeDown');
    assert.equal(ok, false);
    assert.equal(g.hazards, before + 1);
    assert.match(g.last, /structural hazard/);
    assert.equal(g.t, 2, 'a refused time step does not move the copy');
});

test('the gate refuses entry while no copy holds the plate', () => {
    const g = newGame();
    // Walk straight at the gate without making a reservation.
    apply(g, ['forward', 'right', 'right', 'right', 'back']);
    assert.equal(g.pos.x, 4);
    assert.equal(g.pos.y, 2);
    const hazards = g.hazards;
    assert.equal(act(g, 'right'), false);
    assert.equal(g.hazards, hazards + 1);
    assert.match(g.last, /data hazard/);
    assert.notDeepEqual(g.pos, GATE);
});

test('the teaching line closes: setup, descend, upper lane, gate, goal', () => {
    const g = newGame();
    apply(g, SOLUTION);
    assert.equal(g.hazards, 0, g.log.map((e) => e.text).join('\n'));
    assert.equal(g.won, true);
    assert.equal(g.t, 9);
    assert.equal(g.links.length, 9, 'nine one-tick vertical steps');
    assert.equal(gateOpenAt(g, 8), true, 'the earlier copy still holds the plate when the gate is crossed');
    const at9 = positionsAt(g, 9);
    assert.ok(at9.some((p) => p.seg === 0 && p.x === PLATE.x && p.y === PLATE.y), 'the setup copy is on the plate at t9');
    assert.ok(at9.some((p) => p.seg === g.active && p.x === 6 && p.y === 2), 'the travelling copy is in the goal at t9');
});

test('going down does not erase the earlier future', () => {
    const g = newGame();
    apply(g, ['right', 'wait', 'wait', 'left']);
    assert.equal(g.t, 4);
    apply(g, ['timeDown', 'timeDown']);
    assert.equal(g.t, 2);
    assert.ok(positionsAt(g, 4).some((p) => p.seg === 0), 'the first segment remains written at its later tick');
});

test('orientation gives the TF2 2x2 collision outcome', () => {
    const A = { x: 0, y: 0, face: [1, 0] };
    assert.equal(orientationOutcome(A, { x: 1, y: 0, face: [-1, 0] }), 'loss');
    assert.equal(orientationOutcome(A, { x: 1, y: 0, face: [1, 0] }), 'win');
    assert.equal(orientationOutcome({ ...A, face: [-1, 0] }, { x: 1, y: 0, face: [-1, 0] }), 'loss');
    assert.equal(orientationOutcome({ ...A, face: [-1, 0] }, { x: 1, y: 0, face: [1, 0] }), 'neutral');
});
