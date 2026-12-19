# Notices for shokado-spirv

This crate is a port. It is not a copy of the upstream files. It follows the
design of two projects, and their licences apply to the parts that come from
them.

## Makepad

The module builder (`src/spirv.rs`), the one-module-per-entry-point lowering
with reachability pruning (`src/lower.rs`), the uniform slot placement
(`src/uniform_packing.rs`) and the 24-bit pick variant (`src/pick.rs`) follow
these files of Makepad:

- `platform/shader/src/spirv.rs`
- `platform/shader/src/shader_ir_spirv.rs`
- `platform/shader/src/shader_ir_pick.rs`
- `platform/shader/src/uniform_packing.rs`

Source: <https://github.com/makepad/makepad>

```
MIT License

Copyright (c) 2023 Makepad B.V.

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

## naga (gfx-rs)

Makepad's SPIR-V backend states that its safe lowering rules come from the
SPIR-V backend of naga, and it names the source of each rule. This crate uses
these rules from that list:

- Integer division and remainder that never divide by zero and never
  overflow (`back/spv/writer.rs`, `write_wrapped_binary_op`).
- Float to integer conversion that clamps to the range of the target
  (`back/spv/block.rs`, `write_as`).
- `Flat` on each integer fragment input, and never on a vertex input
  (`back/spv/writer.rs`, `write_varying`).
- Uniform and storage globals in a `Block` struct, with read-only storage
  `NonWritable` (`back/spv/writer.rs`, `write_global_variable`).

Source: <https://github.com/gfx-rs/wgpu/tree/trunk/naga>

naga is Copyright (c) The gfx-rs developers. It is dual licensed under the
MIT License and the Apache License, Version 2.0 (`MIT OR Apache-2.0`). This
crate uses it under the MIT License, whose text is above with the copyright
line of The gfx-rs developers in place of that of Makepad B.V. The Apache
License, Version 2.0 is at <https://www.apache.org/licenses/LICENSE-2.0>.

## Numbers from the SPIR-V specification

The opcode, enumerant and GLSL.std.450 numbers are those of the Khronos
SPIR-V 1.3 unified specification and the GLSL.std.450 extended instruction
set. They are interface numbers, not code.
