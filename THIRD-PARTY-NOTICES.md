# Third-party notices

Sidestone itself is under the MIT license. See [LICENSE](LICENSE). This file lists the work of others that it uses, with
their terms.

## KataGo and its networks

By David J Wu and contributors. <https://github.com/lightvector/KataGo>

- **Inside the app** for macOS and for Linux on ARM: KataGo 1.19.0 and the quick network. Sidestone's own release builds that
  KataGo from the unchanged source.
- **Downloaded when you ask for it**: the official builds of KataGo for Windows and for Linux on x86-64, and the networks that
  are not in the app. They come from the projects' own servers.

v0.1.0 has no KataGo inside.

### What is in the KataGo inside the app

The full texts are in [src-tauri/licences/engine.txt](src-tauri/licences/engine.txt). That file comes with these apps as
`katago-licences.txt`, and every app shows it under "About and licences".

| Part | Licence | In the build for |
| --- | --- | --- |
| [KataGo](https://github.com/lightvector/KataGo) 1.19.0 | MIT | all |
| sha2, by Aaron D. Gifford | BSD, 3 clauses | all |
| [TCLAP](https://tclap.sourceforge.net) 1.2.5 | MIT | all |
| [filesystem](https://github.com/gulrak/filesystem) 1.5.8 | MIT | all |
| [JSON for Modern C++](https://github.com/nlohmann/json) 3.8.0 | MIT | all |
| [katagocoreml](https://github.com/lightvector/KataGo/tree/v1.19.0/cpp/external/katagocoreml), by Chin-Chang Yang | BSD, 3 clauses | Apple silicon |
| parts of Apple's [coremltools](https://github.com/apple/coremltools) | BSD, 3 clauses | Apple silicon |
| [FP16](https://github.com/Maratyszcza/FP16) | MIT | Apple silicon |
| [Abseil](https://abseil.io) 20260817.0 | Apache-2.0 | Apple silicon |
| [Protocol Buffers](https://protobuf.dev) 37.1 | BSD, 3 clauses | Apple silicon |
| utf8_range, part of Protocol Buffers | MIT | Apple silicon |
| [Eigen](https://eigen.tuxfamily.org) 5.0.1 | MPL-2.0, some parts Apache-2.0, BSD or Minpack | Intel Macs, Linux on ARM |

Eigen is used unchanged. Its source, as the MPL-2.0 asks us to tell you, is at
<https://gitlab.com/libeigen/eigen/-/archive/5.0.1/eigen-5.0.1.tar.gz>. The addresses and the hashes of all sources, and how
they are put together, are in [scripts/build-katago.sh](scripts/build-katago.sh).

### KataGo's licence

The official builds hold more libraries than these. Their licences are in KataGo's repository, as its licence file says:

```text
The code in this repository currently relies on several other libraries, parts of libraries,
or external files: clblast, composable_kernel_fmha, cudnn-frontend, cutlass, filesystem-1.5.8, half-2.2.0,
httplib, katagocoreml (which itself vendors components from Apple's coremltools and the FP16
library), macos (Swift CMake modules), mozilla-cacerts, nlohmann_json, sgfmill, onnx, and
tclap-1.2.5. For the licenses for those libraries and/or files, see the individual readmes and/or
license files for each one within their respective subdirectories within cpp/external.
Additionally, cpp/core/sha2.cpp derives from another piece of external code and embeds its own
license within that file.

Some parts of python/katago/model_pytorch.py and a few other files, where noted, are modifications
of code from other open source authors.

Aside from the above, the license for all OTHER content in this repo is as follows:

----------------------------------------

Copyright 2025 David J Wu ("lightvector") and/or other authors of the content in this repository.
(See 'CONTRIBUTORS' file for a list of authors as well as other indirect contributors).

Permission is hereby granted, free of charge, to any person obtaining a copy of this software and
associated documentation files (the "Software"), to deal in the Software without restriction,
including without limitation the rights to use, copy, modify, merge, publish, distribute,
sublicense, and/or sell copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all copies or
substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR IMPLIED, INCLUDING BUT
NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND
NONINFRINGEMENT. IN NO EVENT SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM,
DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE SOFTWARE.

----------------------------------------

Additional disclaimer from David J Wu ("lightvector") regarding the above license and KataGo's
repository (https://github.com/lightvector/KataGo):
I am providing code in the repository to you under an open source license. Because this is my
personal repository, the license you receive to my code is from me, and not from any of my employers,
present or past (including Facebook, during part of 2020-2023).
```

### The licence of KataGo's networks

It covers the quick, the strong and the human network. The quick one is inside the apps named above. From <https://katagotraining.org/network_license/>:

```text
KataGo Neural Network License

Copyright 2026 David J Wu ("lightvector").

Permission is hereby granted, free of charge, to any person obtaining a copy of the neural net files or training weight files (the "Software"), to deal in the Software without restriction,
including without limitation the rights to use, copy, modify, merge, publish, distribute,
sublicense, and/or sell copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all copies or
substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR IMPLIED, INCLUDING BUT
NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND
NONINFRINGEMENT. IN NO EVENT SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM,
DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE SOFTWARE.
```

## Fetched when you ask for it

These games are not part of the app. They come from the projects' own servers.

### Collections of professional games

Collected by Andries Brouwer, CWI Amsterdam. <https://homepages.cwi.nl/~aeb/go/games/>. His page says: "I do not claim any
rights on this collection. The games here are in the public domain." That is his statement, not a licence. Two game
records of 1846 from this collection are in `crates/library/fixtures/` for the tests.

### Games from Online Go Server

Fetched one at a time when you ask, from <https://online-go.com>. They belong to their players and the server. The moves of
a few finished public games, without the players' names, are used in the tests.

## Taken from other projects

### KaTrain

By Sander Land and contributors. <https://github.com/sanderland/katrain>. Sidestone uses two of KaTrain's default limits
for lost points, 6 and 12, and its idea of judging a move by the points it loses and offering another try. No code, icons
or other files were copied. Its notice is here as thanks:

```text
Copyright 2020 Sander Land and/or other authors of the content in this repository.
(See 'CONTRIBUTIONS.md' file for a list of authors as well as other indirect contributors).

Permission is hereby granted, free of charge, to any person obtaining a copy of this software and
associated documentation files (the "Software"), to deal in the Software without restriction,
including without limitation the rights to use, copy, modify, merge, publish, distribute,
sublicense, and/or sell copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all copies or
substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR IMPLIED, INCLUDING BUT
NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND
NONINFRINGEMENT. IN NO EVENT SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM,
DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE SOFTWARE.
```

## Part of the app

### Fonts

- **Hanken Grotesk**. Copyright 2021 The Hanken Grotesk Project Authors (<https://github.com/marcologous/hanken-grotesk>)
- **IBM Plex Mono**. Copyright 2017 IBM Corp., with Reserved Font Name "Plex"

They come from the npm packages `@fontsource/hanken-grotesk` and `@fontsource/ibm-plex-mono`. Both are under the SIL Open
Font License:

```text
-----------------------------------------------------------
SIL OPEN FONT LICENSE Version 1.1 - 26 February 2007
-----------------------------------------------------------

PREAMBLE
The goals of the Open Font License (OFL) are to stimulate worldwide
development of collaborative font projects, to support the font creation
efforts of academic and linguistic communities, and to provide a free and
open framework in which fonts may be shared and improved in partnership
with others.

The OFL allows the licensed fonts to be used, studied, modified and
redistributed freely as long as they are not sold by themselves. The
fonts, including any derivative works, can be bundled, embedded,
redistributed and/or sold with any software provided that any reserved
names are not used by derivative works. The fonts and derivatives,
however, cannot be released under any other type of license. The
requirement for fonts to remain under this license does not apply
to any document created using the fonts or their derivatives.

DEFINITIONS
"Font Software" refers to the set of files released by the Copyright
Holder(s) under this license and clearly marked as such. This may
include source files, build scripts and documentation.

"Reserved Font Name" refers to any names specified as such after the
copyright statement(s).

"Original Version" refers to the collection of Font Software components as
distributed by the Copyright Holder(s).

"Modified Version" refers to any derivative made by adding to, deleting,
or substituting -- in part or in whole -- any of the components of the
Original Version, by changing formats or by porting the Font Software to a
new environment.

"Author" refers to any designer, engineer, programmer, technical
writer or other person who contributed to the Font Software.

PERMISSION & CONDITIONS
Permission is hereby granted, free of charge, to any person obtaining
a copy of the Font Software, to use, study, copy, merge, embed, modify,
redistribute, and sell modified and unmodified copies of the Font
Software, subject to the following conditions:

1) Neither the Font Software nor any of its individual components,
in Original or Modified Versions, may be sold by itself.

2) Original or Modified Versions of the Font Software may be bundled,
redistributed and/or sold with any software, provided that each copy
contains the above copyright notice and this license. These can be
included either as stand-alone text files, human-readable headers or
in the appropriate machine-readable metadata fields within text or
binary files as long as those fields can be easily viewed by the user.

3) No Modified Version of the Font Software may use the Reserved Font
Name(s) unless explicit written permission is granted by the corresponding
Copyright Holder. This restriction only applies to the primary font name as
presented to the users.

4) The name(s) of the Copyright Holder(s) or the Author(s) of the Font
Software shall not be used to promote, endorse or advertise any
Modified Version, except to acknowledge the contribution(s) of the
Copyright Holder(s) and the Author(s) or with their explicit written
permission.

5) The Font Software, modified or unmodified, in part or in whole,
must be distributed entirely under this license, and must not be
distributed under any other license. The requirement for fonts to
remain under this license does not apply to any document created
using the Font Software.

TERMINATION
This license becomes null and void if any of the above conditions are
not met.

DISCLAIMER
THE FONT SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND,
EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED TO ANY WARRANTIES OF
MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT
OF COPYRIGHT, PATENT, TRADEMARK, OR OTHER RIGHT. IN NO EVENT SHALL THE
COPYRIGHT HOLDER BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER LIABILITY,
INCLUDING ANY GENERAL, SPECIAL, INDIRECT, INCIDENTAL, OR CONSEQUENTIAL
DAMAGES, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING
FROM, OUT OF THE USE OR INABILITY TO USE THE FONT SOFTWARE OR FROM
OTHER DEALINGS IN THE FONT SOFTWARE.
```

### Icons

The icons in the interface are from Lucide, <https://lucide.dev>. Some of them come from Feather. The app's own icon
(`public/icon.svg`, `design/icon.png` and `src-tauri/icons/`) was drawn for Sidestone.

```text
ISC License

Copyright (c) 2026 Lucide Icons and Contributors

Permission to use, copy, modify, and/or distribute this software for any
purpose with or without fee is hereby granted, provided that the above
copyright notice and this permission notice appear in all copies.

THE SOFTWARE IS PROVIDED "AS IS" AND THE AUTHOR DISCLAIMS ALL WARRANTIES
WITH REGARD TO THIS SOFTWARE INCLUDING ALL IMPLIED WARRANTIES OF
MERCHANTABILITY AND FITNESS. IN NO EVENT SHALL THE AUTHOR BE LIABLE FOR
ANY SPECIAL, DIRECT, INDIRECT, OR CONSEQUENTIAL DAMAGES OR ANY DAMAGES
WHATSOEVER RESULTING FROM LOSS OF USE, DATA OR PROFITS, WHETHER IN AN
ACTION OF CONTRACT, NEGLIGENCE OR OTHER TORTIOUS ACTION, ARISING OUT OF
OR IN CONNECTION WITH THE USE OR PERFORMANCE OF THIS SOFTWARE.

---

The following Lucide icons are derived from the Feather project:

airplay, alert-circle, alert-octagon, alert-triangle, aperture, arrow-down-circle, arrow-down-left, arrow-down-right, arrow-down, arrow-left-circle, arrow-left, arrow-right-circle, arrow-right, arrow-up-circle, arrow-up-left, arrow-up-right, arrow-up, at-sign, calendar, cast, check, chevron-down, chevron-left, chevron-right, chevron-up, chevrons-down, chevrons-left, chevrons-right, chevrons-up, circle, clipboard, clock, code, columns, command, compass, corner-down-left, corner-down-right, corner-left-down, corner-left-up, corner-right-down, corner-right-up, corner-up-left, corner-up-right, crosshair, database, divide-circle, divide-square, dollar-sign, download, external-link, feather, frown, hash, headphones, help-circle, info, italic, key, layout, life-buoy, link-2, link, loader, lock, log-in, log-out, maximize, meh, minimize, minimize-2, minus-circle, minus-square, minus, monitor, moon, more-horizontal, more-vertical, move, music, navigation-2, navigation, octagon, pause-circle, percent, plus-circle, plus-square, plus, power, radio, rss, search, server, share, shopping-bag, sidebar, smartphone, smile, square, table-2, tablet, target, terminal, trash-2, trash, triangle, tv, type, upload, x-circle, x-octagon, x-square, x, zoom-in, zoom-out

The MIT License (MIT) (for the icons listed above)

Copyright (c) 2013-present Cole Bemis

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

### React

`react`, `react-dom` and `scheduler`. <https://react.dev>

```text
MIT License

Copyright (c) Meta Platforms, Inc. and affiliates.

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

### Tauri

The Rust crates and the npm packages `@tauri-apps/api`, `@tauri-apps/plugin-dialog` and `@tauri-apps/plugin-opener`, by the
Tauri Programme within The Commons Conservancy. MIT or Apache-2.0. <https://github.com/tauri-apps/tauri>

### SQLite

Built into the app through the `rusqlite` crate. SQLite is in the public domain. <https://sqlite.org/copyright.html>

### Microsoft WebView2 loader (Windows builds only)

Linked in through the `webview2-com-sys` crate:

```text
Copyright (C) Microsoft Corporation. All rights reserved.

Redistribution and use in source and binary forms, with or without
modification, are permitted provided that the following conditions are
met:

   * Redistributions of source code must retain the above copyright
notice, this list of conditions and the following disclaimer.
   * Redistributions in binary form must reproduce the above
copyright notice, this list of conditions and the following disclaimer
in the documentation and/or other materials provided with the
distribution.
   * The name of Microsoft Corporation, or the names of its contributors 
may not be used to endorse or promote products derived from this
software without specific prior written permission.

THIS SOFTWARE IS PROVIDED BY THE COPYRIGHT HOLDERS AND CONTRIBUTORS
"AS IS" AND ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT
LIMITED TO, THE IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR
A PARTICULAR PURPOSE ARE DISCLAIMED. IN NO EVENT SHALL THE COPYRIGHT
OWNER OR CONTRIBUTORS BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL,
SPECIAL, EXEMPLARY, OR CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT
LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES; LOSS OF USE,
DATA, OR PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON ANY
THEORY OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT
(INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE
OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.
```

### All Rust packages

The app holds several hundred Rust packages. Their exact versions are in `Cargo.lock`, and their source is on
<https://crates.io>. Their licence texts are in
[src-tauri/licences/rust-packages.txt](src-tauri/licences/rust-packages.txt), which comes with the app and can be read in it.
`npm run licences` writes that file again, and so does each release build. This lists the packages in the app for the system
you are on:

```sh
cargo tree --workspace --locked -e normal --prefix none --format "{l}  {p}" | sed 's/ (\*)$//' | sort -u
```

Add `--target x86_64-pc-windows-msvc` or `--target aarch64-apple-darwin` for another system.

Most are under MIT or Apache-2.0. The rest are under BSD, ISC, Zlib, Unicode, Unlicense, CC0 or MPL-2.0 terms. Those under
MPL-2.0 are `cssparser`, `cssparser-macros`, `dtoa-short`, `option-ext` and `selectors`. They are used unchanged. By what the
packages declare in December 2026, all of these can be used in an app under the
MIT license.

### All npm packages

```sh
npm sbom --omit=dev --sbom-format=cyclonedx
```

This lists the packages in the app with their licences. Leave out `--omit=dev` to add the tools that build it. The texts
are in `node_modules`, in the folder of each package.
