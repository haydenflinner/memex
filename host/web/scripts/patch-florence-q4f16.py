"""Patch Florence-2's decoder_model_merged_q4f16.onnx for onnxruntime-web.

Upstream (onnx-community/Florence-2-base[-ft], onnx/decoder_model_merged_q4f16.onnx)
ships an If node (`optimum::if`) whose then/else subgraphs declare their outputs
by the OUTER graph's names (`logits`, `present.N.{decoder,encoder}.{key,value}`)
instead of the tensors computed inside each branch. onnxruntime-web rejects that
("subgraph returns outer-scope values"). The fp16 conversion left a Cast per
output inside each branch named `graph_output_cast_<i>`; pointing branch output i
at it fixes the model. Nothing else changes.

    pip install onnx
    python3 patch-florence-q4f16.py upstream.onnx patched.onnx

Verified 2026-10-22: reproduces the locally patched files byte for byte
(sha256 in docs/local-models.md).
"""
import sys

import onnx

src, dst = sys.argv[1], sys.argv[2]
m = onnx.load(src, load_external_data=False)
then_types = []
for node in m.graph.node:
    if node.op_type != "If":
        continue
    for attr in node.attribute:
        if attr.type != onnx.AttributeProto.GRAPH:
            continue
        if attr.name == "then_branch":
            then_types = [onnx.TypeProto.FromString(o.type.SerializeToString()) for o in attr.g.output]
        for i, out in enumerate(attr.g.output):
            out.name = f"graph_output_cast_{i}"
# The graph-level value_info for each `graph_output_cast_<i>` carried the
# fp16 type and a synthetic dim name (`If_0_o1__d2`); give it the type the
# then-branch declared for output i (float32, real dim names).
for vi in m.graph.value_info:
    if vi.name.startswith("graph_output_cast_"):
        vi.type.CopyFrom(then_types[int(vi.name.rsplit("_", 1)[1])])
onnx.save(m, dst)
