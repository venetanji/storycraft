# Native playback dependencies

Storycraft uses the unmodified `libmpv2` 7.0.1 and `libmpv2-sys` 4.0.1 crates
from [libmpv-rs](https://github.com/kohsine/libmpv-rs). Both are licensed
under GNU LGPL version 2.1. Their original license is retained verbatim in
`licenses/LGPL-2.1-libmpv-rs.txt`. Cargo.lock identifies the exact published
sources and checksums; the source is available through crates.io and upstream.

The playback adapter in `src/preview.rs` uses the public software render API
through those bindings. It dynamically links the host's `libmpv.so.2`; the
system mpv and FFmpeg packages retain their own licenses and notices. No system
mpv or FFmpeg binary is bundled into this source directory. Redistributions
must retain the applicable dependency source, notices and LGPL relinking
rights. Keep playback dependencies and the system library replaceable.

## Shared Assembly

`vendor/creative-skills/storyboard/lib/assemble.py` is retained unmodified from
creative-skills commit `df60d48892dff22e98efb8ab6d757cb5c1515d57`. Its MIT
license, including the original copyright, is in
`vendor/creative-skills/LICENSE`; the precise path/hash is in its PIN.json.
