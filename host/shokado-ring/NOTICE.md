# Notice

`shokado-ring` follows the design of the kernel output ring in Makepad's
`libs/render_kernels` (`ring.rs`, `topology.rs`, `fences.rs` and
`pipeline.rs`). This crate holds no Makepad source. Its code, tests and
names are new. These parts come from that design:

- the slot states
- the reclaim of a slot only after its fence signals
- the high-water arena
- the layout swap that raises a generation number
- the index check before a publish

Makepad B.V. publishes Makepad under the MIT License:

```text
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

The Lina twin of this crate is `host/web/memex/slotring-kit.lina`.
