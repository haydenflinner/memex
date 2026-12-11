/** The key of a deleted entry. */
export const deleted = Symbol("psychoscript.deleted");
/**
 * The storage behind Map and Set: entries in insertion order with tombstones, as V8's OrderedHashTable. An entry keeps
 * its index until the table compacts, and the table moves every live cursor when it does, so an iterator's position is
 * a plain integer. Iteration is live: entries added before a cursor reaches the end are visited, deleted ones skipped,
 * and after `clear()` a cursor continues with whatever is added next. Keys compare by SameValueZero.
 */
export class OrderedTable {
    keys = [];
    values = [];
    // Derived from `keys`: where each live key is.
    index = new Map();
    cursors = [];
    tombstones = 0;
    pruneAt = 16;
    get size() {
        return this.index.size;
    }
    has(key) {
        return this.index.has(key);
    }
    get(key) {
        const at = this.index.get(key);
        return at === undefined ? undefined : this.values[at];
    }
    set(key, value) {
        const at = this.index.get(key);
        if (at !== undefined) {
            this.values[at] = value;
            return;
        }
        // -0 is stored as +0, as Map and Set do.
        const stored = key === 0 ? 0 : key;
        this.index.set(stored, this.keys.length);
        this.keys.push(stored);
        this.values.push(value);
    }
    add(key) {
        if (!this.index.has(key))
            this.set(key, undefined);
    }
    delete(key) {
        const at = this.index.get(key);
        if (at === undefined)
            return false;
        this.index.delete(key);
        this.keys[at] = deleted;
        this.values[at] = undefined;
        this.tombstones++;
        if (this.tombstones >= 16 && this.tombstones * 2 >= this.keys.length)
            this.compact();
        return true;
    }
    clear() {
        this.keys.fill(deleted);
        this.values.fill(undefined);
        this.index.clear();
        this.tombstones = this.keys.length;
        this.compact();
    }
    /** A cursor at the first entry, moved along by `advance`. */
    cursor() {
        return this.track({ index: 0, done: false });
    }
    /** Starts keeping `cursor` in place across compaction. */
    track(cursor) {
        if (this.cursors.length >= this.pruneAt) {
            this.cursors = this.cursors.filter((item) => !item.done);
            this.pruneAt = Math.max(16, this.cursors.length * 2);
        }
        this.cursors.push(cursor);
        return cursor;
    }
    /** The index of the cursor's next live entry, moving past it; -1 once the cursor is done, which is for good. */
    advance(cursor) {
        if (cursor.done)
            return -1;
        for (let at = cursor.index; at < this.keys.length; at++) {
            if (this.keys[at] === deleted)
                continue;
            cursor.index = at + 1;
            return at;
        }
        cursor.done = true;
        return -1;
    }
    /**
     * Live entries in order, through a tracked cursor, so host code may change the table (or run program code that does)
     * between steps. Stopping early releases the cursor.
     */
    *entries() {
        const cursor = this.cursor();
        try {
            for (let at = this.advance(cursor); at >= 0; at = this.advance(cursor)) {
                yield [this.keys[at], this.values[at]];
            }
        }
        finally {
            cursor.done = true;
        }
    }
    [Symbol.iterator]() {
        return this.entries();
    }
    *liveKeys() {
        for (const [key] of this.entries())
            yield key;
    }
    // Drops the tombstones; a cursor moves to the count of live entries before it, which is where it now points.
    compact() {
        const before = [];
        let live = 0;
        for (let at = 0; at < this.keys.length; at++) {
            before.push(live);
            const key = this.keys[at];
            if (key === deleted)
                continue;
            this.keys[live] = key;
            this.values[live] = this.values[at];
            this.index.set(key, live);
            live++;
        }
        before.push(live);
        this.keys.length = live;
        this.values.length = live;
        this.tombstones = 0;
        this.cursors = this.cursors.filter((cursor) => !cursor.done);
        for (const cursor of this.cursors)
            cursor.index = before[Math.min(cursor.index, before.length - 1)];
    }
}
