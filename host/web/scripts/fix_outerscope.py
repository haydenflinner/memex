"""Patch ONNX files whose subgraphs declare outputs that are not produced
inside the subgraph (optimum merge bug: branch outputs keep pre-merge names
like 'logits' while the branch actually produces 'graph_output_cast_N').

Repair rule: if a subgraph output isn't produced inside the subgraph, rename
it to the parent node's output at the same position when that name IS
produced inside — and adopt the inner producer's declared type. Otherwise
insert an Identity node as ORT suggests.
"""
import sys
import onnx
from onnx import helper, TensorProto


def produced_names(g):
    names = set()
    for n in g.node:
        names.update(n.output)
    names.update(i.name for i in g.initializer)
    names.update(i.name for i in g.input)
    return names


def declared_types(g):
    d = {}
    for vi in list(g.input) + list(g.output) + list(g.value_info):
        if vi.name:
            d[vi.name] = vi.type
    return d


def fix_graph(g, path="graph"):
    fixed = 0
    gtypes = declared_types(g)
    for n in g.node:
        subs = [a.g for a in n.attribute if a.HasField("g")]
        subs += [sg for a in n.attribute for sg in a.graphs]
        for sg in subs:
            fixed += fix_graph(sg, f"{path}/{n.name or n.op_type}")
            produced = produced_names(sg)
            sgtypes = declared_types(sg)
            for i, out in enumerate(sg.output):
                if out.name in produced:
                    continue
                cand = n.output[i] if i < len(n.output) else None
                if cand and cand in produced:
                    print(f"  {path}/{n.name}: out[{i}] '{out.name}' -> '{cand}'")
                    out.name = cand
                    produced.add(cand)
                    # the parent node's declared type for this output must
                    # match what the branch actually produces (fp32 vs fp16)
                    for vi in list(g.value_info) + list(g.output):
                        if vi.name == cand:
                            vi.type.CopyFrom(out.type)
                else:
                    new = f"{out.name}__identity_fix"
                    sg.node.append(
                        helper.make_node(
                            "Identity", [out.name], [new], name=f"fix_{out.name}"
                        )
                    )
                    out.name = new
                    produced.add(new)
                    print(f"  {path}/{n.name}: out[{i}] '{out.name}' -> Identity")
                fixed += 1
    return fixed


for path in sys.argv[1:]:
    m = onnx.load(path)
    n = fix_graph(m.graph)
    if n:
        onnx.save_model(m, path)
        print(f"{path}: patched {n} output(s)")
    else:
        print(f"{path}: clean")
