# Notice

`host/texcomp` comes from the `libs/texcomp` crate of Makepad
(https://github.com/makepad/makepad), version 0.1.0, `work` branch commit
e1a7771064d8.

Copyright (c) 2023 Makepad B.V.

Makepad has two licenses: the MIT License and the Apache License, Version
2.0. We use this crate under the same terms, `MIT OR Apache-2.0`, at your
option.

Changes in this copy:

- The crate is `literate-texcomp`, and the KTX2 writer tag is `literate-texcomp`.
- The crate root sets `#![forbid(unsafe_code)]`.
- Each image entry point checks a side limit (`MAX_DIMENSION`, 16384).
  It computes sizes with checked or saturating arithmetic.
- `rgtc::encode_bc5_image`, `rgtc::decode_image` and `etc::decode_rgba_image`
  return `Result` and check the data length.
- The ASTC decoder rejects blocks with fewer than six endpoint levels.
- The KTX2 reader and writer reject a `levelCount` past the full mip chain.
- `ktx2::mip_extent` replaces `base >> level`, which overflowed at level 32.
- We added an `Executor` trait with `Inline`, `ScopedThreads` and `run_on`.
- We added `transcode::uastc_to_bc1_image` and `tests/texcomp_roundtrip.rs`.

The MIT License text:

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

The Apache License, Version 2.0 is at
https://www.apache.org/licenses/LICENSE-2.0.
