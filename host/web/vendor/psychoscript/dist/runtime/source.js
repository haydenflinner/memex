/**
 * One parsed program text with every node numbered in pre-order, so a node can be named and found again. A built-in
 * source whose bytecode was compiled ahead of time is parsed only once something asks for its nodes.
 */
export class Source {
    id;
    code;
    tree;
    numbered;
    constructor(id, code, program) {
        this.id = id;
        this.code = code;
        this.tree = program;
        if (typeof program !== "function")
            this.numbered = numberNodes(program, this);
    }
    get program() {
        if (typeof this.tree === "function")
            this.tree = this.tree();
        return this.tree;
    }
    /** Nodes by pre-order index. */
    get nodes() {
        return (this.numbered ??= numberNodes(this.program, this));
    }
    /** The node `id` names, when it belongs to this source. */
    node(id) {
        return id.source === this.id ? this.nodes[id.index] : undefined;
    }
}
const numbering = new WeakMap();
/** The id of a node from a numbered source; nodes built outside one (none today) have none. */
export const nodeId = (node) => {
    const entry = numbering.get(node);
    return entry === undefined ? undefined : { source: entry.source.id, index: entry.index };
};
/** The source a numbered node belongs to. */
export const sourceOf = (node) => numbering.get(node)?.source;
const isNode = (value) => typeof value === "object" && value !== null && typeof value.type === "string";
// Acorn creates node fields in a fixed order, so walking own keys in order gives the same numbering on every parse.
const numberNodes = (root, source) => {
    const nodes = [];
    const pending = [root];
    for (let node = pending.pop(); node !== undefined; node = pending.pop()) {
        numbering.set(node, { source, index: nodes.length });
        nodes.push(node);
        const children = [];
        for (const key in node) {
            if (key === "loc")
                continue;
            const child = node[key];
            if (Array.isArray(child))
                children.push(...child.filter(isNode));
            else if (isNode(child))
                children.push(child);
        }
        for (let index = children.length - 1; index >= 0; index--)
            pending.push(children[index]);
    }
    return nodes;
};
/** Whether `node` is the prelude's: it is parsed without locations, so a failure there is located at the program's call. */
export const inPrelude = (node) => node.loc === undefined || node.loc === null;
