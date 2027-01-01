# Third-party notices of wireroost-mcp

`wireroost-mcp` is built with the Rust crates listed below. Each of them keeps its own
license. This file lists every direct and transitive dependency of the bridge (normal and
build dependencies, all targets) as recorded by `cargo metadata`, with its version and
license expression, followed by the copyright notices found in the license files of the
crates and the texts of the licenses involved. The crates of the server are in the
[THIRD-PARTY-NOTICES.md](https://github.com/wiresock/wireroost/blob/main/THIRD-PARTY-NOTICES.md)
of the repository.

Where a crate offers a choice, a permissive license is the one used. All of these are
compatible with Apache-2.0, the license of the bridge.

The list was generated from `Cargo.lock` of this version; regenerate and review it after a
dependency change.

## Crates

| Crate | Version | License | Used |
|---|---|---|---|
| [atomic-waker](https://crates.io/crates/atomic-waker) | 1.1.2 | `Apache-2.0 OR MIT` | transitive |
| [aws-lc-rs](https://crates.io/crates/aws-lc-rs) | 1.20.0 | `ISC AND (Apache-2.0 OR ISC)` | transitive |
| [aws-lc-sys](https://crates.io/crates/aws-lc-sys) | 0.48.0 | `ISC AND (Apache-2.0 OR ISC) AND Apache-2.0 AND MIT AND BSD-3-Clause AND (Apache-2.0 OR ISC OR MIT) AND (Apache-2.0 OR ISC OR MIT-0)` | transitive |
| [bitflags](https://crates.io/crates/bitflags) | 2.13.2 | `MIT OR Apache-2.0` | transitive |
| [block-buffer](https://crates.io/crates/block-buffer) | 0.12.2 | `MIT OR Apache-2.0` | transitive |
| [bytes](https://crates.io/crates/bytes) | 1.12.2 | `MIT` | transitive |
| [cc](https://crates.io/crates/cc) | 1.14.0 | `MIT OR Apache-2.0` | transitive |
| [cfg-if](https://crates.io/crates/cfg-if) | 1.0.5 | `MIT OR Apache-2.0` | transitive |
| [cmake](https://crates.io/crates/cmake) | 0.1.58 | `MIT OR Apache-2.0` | transitive |
| [const-oid](https://crates.io/crates/const-oid) | 0.10.3 | `Apache-2.0 OR MIT` | transitive |
| [core-foundation](https://crates.io/crates/core-foundation) | 0.10.1 | `MIT OR Apache-2.0` | transitive |
| [core-foundation-sys](https://crates.io/crates/core-foundation-sys) | 0.8.7 | `MIT OR Apache-2.0` | transitive |
| [cpufeatures](https://crates.io/crates/cpufeatures) | 0.3.2 | `MIT OR Apache-2.0` | transitive |
| [crypto-common](https://crates.io/crates/crypto-common) | 0.2.2 | `MIT OR Apache-2.0` | transitive |
| [digest](https://crates.io/crates/digest) | 0.11.3 | `MIT OR Apache-2.0` | transitive |
| [dunce](https://crates.io/crates/dunce) | 1.0.5 | `CC0-1.0 OR MIT-0 OR Apache-2.0` | transitive |
| [dyn-clone](https://crates.io/crates/dyn-clone) | 1.0.20 | `MIT OR Apache-2.0` | transitive |
| [equivalent](https://crates.io/crates/equivalent) | 1.0.3 | `Apache-2.0 OR MIT` | transitive |
| [errno](https://crates.io/crates/errno) | 0.3.15 | `MIT OR Apache-2.0` | transitive |
| [find-msvc-tools](https://crates.io/crates/find-msvc-tools) | 0.1.18 | `MIT OR Apache-2.0` | transitive |
| [futures](https://crates.io/crates/futures) | 0.3.34 | `MIT OR Apache-2.0` | transitive |
| [futures-channel](https://crates.io/crates/futures-channel) | 0.3.34 | `MIT OR Apache-2.0` | transitive |
| [futures-core](https://crates.io/crates/futures-core) | 0.3.34 | `MIT OR Apache-2.0` | transitive |
| [futures-executor](https://crates.io/crates/futures-executor) | 0.3.34 | `MIT OR Apache-2.0` | transitive |
| [futures-io](https://crates.io/crates/futures-io) | 0.3.34 | `MIT OR Apache-2.0` | transitive |
| [futures-macro](https://crates.io/crates/futures-macro) | 0.3.34 | `MIT OR Apache-2.0` | transitive |
| [futures-sink](https://crates.io/crates/futures-sink) | 0.3.34 | `MIT OR Apache-2.0` | transitive |
| [futures-task](https://crates.io/crates/futures-task) | 0.3.34 | `MIT OR Apache-2.0` | transitive |
| [futures-util](https://crates.io/crates/futures-util) | 0.3.34 | `MIT OR Apache-2.0` | transitive |
| [getrandom](https://crates.io/crates/getrandom) | 0.4.4 | `MIT OR Apache-2.0` | transitive |
| [hashbrown](https://crates.io/crates/hashbrown) | 0.17.2 | `MIT OR Apache-2.0` | transitive |
| [http](https://crates.io/crates/http) | 1.6.0 | `MIT OR Apache-2.0` | transitive |
| [http-body](https://crates.io/crates/http-body) | 1.1.0 | `MIT` | transitive |
| [http-body-util](https://crates.io/crates/http-body-util) | 0.1.5 | `MIT` | direct |
| [httparse](https://crates.io/crates/httparse) | 1.10.1 | `MIT OR Apache-2.0` | transitive |
| [hybrid-array](https://crates.io/crates/hybrid-array) | 0.4.16 | `MIT OR Apache-2.0` | transitive |
| [hyper](https://crates.io/crates/hyper) | 1.13.1 | `MIT` | direct |
| [hyper-util](https://crates.io/crates/hyper-util) | 0.1.22 | `MIT` | direct |
| [indexmap](https://crates.io/crates/indexmap) | 2.15.0 | `Apache-2.0 OR MIT` | transitive |
| [itoa](https://crates.io/crates/itoa) | 1.0.19 | `MIT OR Apache-2.0` | transitive |
| [jiff](https://crates.io/crates/jiff) | 1.2.0 | `Unlicense OR MIT` | transitive |
| [jiff-core](https://crates.io/crates/jiff-core) | 1.1.2 | `Unlicense OR MIT` | transitive |
| [jiff-static](https://crates.io/crates/jiff-static) | 1.2.0 | `Unlicense OR MIT` | transitive |
| [jobserver](https://crates.io/crates/jobserver) | 0.1.36 | `MIT OR Apache-2.0` | transitive |
| [libc](https://crates.io/crates/libc) | 0.2.191 | `MIT OR Apache-2.0` | transitive |
| [memchr](https://crates.io/crates/memchr) | 2.8.4 | `Unlicense OR MIT` | transitive |
| [mio](https://crates.io/crates/mio) | 1.2.6 | `MIT` | transitive |
| [once_cell](https://crates.io/crates/once_cell) | 1.21.4 | `MIT OR Apache-2.0` | transitive |
| [openssl-probe](https://crates.io/crates/openssl-probe) | 0.2.2 | `MIT OR Apache-2.0` | transitive |
| [pastey](https://crates.io/crates/pastey) | 0.2.4 | `MIT OR Apache-2.0` | transitive |
| [percent-encoding](https://crates.io/crates/percent-encoding) | 2.3.2 | `MIT OR Apache-2.0` | direct |
| [pin-project-lite](https://crates.io/crates/pin-project-lite) | 0.2.19 | `Apache-2.0 OR MIT` | transitive |
| [pkg-config](https://crates.io/crates/pkg-config) | 0.3.34 | `MIT OR Apache-2.0` | transitive |
| [portable-atomic](https://crates.io/crates/portable-atomic) | 1.15.0 | `Apache-2.0 OR MIT` | transitive |
| [portable-atomic-util](https://crates.io/crates/portable-atomic-util) | 0.2.8 | `Apache-2.0 OR MIT` | transitive |
| [proc-macro2](https://crates.io/crates/proc-macro2) | 1.0.107 | `MIT OR Apache-2.0` | transitive |
| [quote](https://crates.io/crates/quote) | 1.0.47 | `MIT OR Apache-2.0` | transitive |
| [r-efi](https://crates.io/crates/r-efi) | 7.2.0 | `MIT OR Apache-2.0 OR LGPL-2.1-or-later` | transitive |
| [ref-cast](https://crates.io/crates/ref-cast) | 1.0.27 | `MIT OR Apache-2.0` | transitive |
| [ref-cast-impl](https://crates.io/crates/ref-cast-impl) | 1.0.27 | `MIT OR Apache-2.0` | transitive |
| [rmcp](https://crates.io/crates/rmcp) | 3.17.1 | `Apache-2.0` | direct |
| [rustls](https://crates.io/crates/rustls) | 0.23.49 | `Apache-2.0 OR ISC OR MIT` | transitive |
| [rustls-native-certs](https://crates.io/crates/rustls-native-certs) | 0.8.5 | `Apache-2.0 OR ISC OR MIT` | direct |
| [rustls-pki-types](https://crates.io/crates/rustls-pki-types) | 1.16.0 | `MIT OR Apache-2.0` | transitive |
| [rustls-webpki](https://crates.io/crates/rustls-webpki) | 0.103.17 | `ISC` | transitive |
| [schannel](https://crates.io/crates/schannel) | 0.1.31 | `MIT` | transitive |
| [schemars](https://crates.io/crates/schemars) | 1.2.3 | `MIT` | transitive |
| [schemars_derive](https://crates.io/crates/schemars_derive) | 1.2.3 | `MIT` | transitive |
| [security-framework](https://crates.io/crates/security-framework) | 3.7.0 | `MIT OR Apache-2.0` | transitive |
| [security-framework-sys](https://crates.io/crates/security-framework-sys) | 2.17.0 | `MIT OR Apache-2.0` | transitive |
| [serde](https://crates.io/crates/serde) | 1.0.230 | `MIT OR Apache-2.0` | transitive |
| [serde_core](https://crates.io/crates/serde_core) | 1.0.230 | `MIT OR Apache-2.0` | transitive |
| [serde_derive](https://crates.io/crates/serde_derive) | 1.0.230 | `MIT OR Apache-2.0` | transitive |
| [serde_derive_internals](https://crates.io/crates/serde_derive_internals) | 0.30.0 | `MIT OR Apache-2.0` | transitive |
| [serde_json](https://crates.io/crates/serde_json) | 1.0.157 | `MIT OR Apache-2.0` | direct |
| [sha2](https://crates.io/crates/sha2) | 0.11.3 | `MIT OR Apache-2.0` | direct |
| [shlex](https://crates.io/crates/shlex) | 2.0.1 | `MIT OR Apache-2.0` | transitive |
| [signal-hook-registry](https://crates.io/crates/signal-hook-registry) | 1.4.9 | `MIT OR Apache-2.0` | transitive |
| [slab](https://crates.io/crates/slab) | 0.4.12 | `MIT` | transitive |
| [smallvec](https://crates.io/crates/smallvec) | 1.16.6 | `MIT OR Apache-2.0` | transitive |
| [socket2](https://crates.io/crates/socket2) | 0.6.7 | `MIT OR Apache-2.0` | transitive |
| [subtle](https://crates.io/crates/subtle) | 2.6.1 | `BSD-3-Clause` | transitive |
| [syn](https://crates.io/crates/syn) | 3.0.10 | `MIT OR Apache-2.0` | transitive |
| [thiserror](https://crates.io/crates/thiserror) | 2.0.21 | `MIT OR Apache-2.0` | transitive |
| [thiserror-impl](https://crates.io/crates/thiserror-impl) | 2.0.21 | `MIT OR Apache-2.0` | transitive |
| [tinyvec](https://crates.io/crates/tinyvec) | 1.13.3 | `Zlib OR Apache-2.0 OR MIT` | transitive |
| [tokio](https://crates.io/crates/tokio) | 1.54.2 | `MIT` | direct |
| [tokio-macros](https://crates.io/crates/tokio-macros) | 2.7.2 | `MIT` | transitive |
| [tokio-rustls](https://crates.io/crates/tokio-rustls) | 0.26.6 | `MIT OR Apache-2.0` | direct |
| [tokio-util](https://crates.io/crates/tokio-util) | 0.7.20 | `MIT` | direct |
| [tracing](https://crates.io/crates/tracing) | 0.1.45 | `MIT` | transitive |
| [tracing-attributes](https://crates.io/crates/tracing-attributes) | 0.1.32 | `MIT` | transitive |
| [tracing-core](https://crates.io/crates/tracing-core) | 0.1.37 | `MIT` | transitive |
| [try-lock](https://crates.io/crates/try-lock) | 0.2.5 | `MIT` | transitive |
| [typenum](https://crates.io/crates/typenum) | 1.20.1 | `MIT OR Apache-2.0` | transitive |
| [unicode-general-category](https://crates.io/crates/unicode-general-category) | 1.1.0 | `Apache-2.0` | transitive |
| [unicode-ident](https://crates.io/crates/unicode-ident) | 1.0.27 | `(MIT OR Apache-2.0) AND Unicode-3.0` | transitive |
| [unicode-normalization](https://crates.io/crates/unicode-normalization) | 0.1.26 | `(MIT OR Apache-2.0) AND Unicode-3.0` | transitive |
| [untrusted](https://crates.io/crates/untrusted) | 0.9.0 | `ISC` | transitive |
| [uuid](https://crates.io/crates/uuid) | 1.30.1 | `Apache-2.0 OR MIT` | direct |
| [want](https://crates.io/crates/want) | 0.3.2 | `MIT` | transitive |
| [wasi](https://crates.io/crates/wasi) | 0.11.1+wasi-snapshot-preview1 | `Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT` | transitive |
| [windows-link](https://crates.io/crates/windows-link) | 0.2.1 | `MIT OR Apache-2.0` | transitive |
| [windows-sys](https://crates.io/crates/windows-sys) | 0.61.2 | `MIT OR Apache-2.0` | transitive |
| [zeroize](https://crates.io/crates/zeroize) | 1.9.2 | `Apache-2.0 OR MIT` | transitive |
| [zmij](https://crates.io/crates/zmij) | 1.0.23 | `MIT` | transitive |

106 crates: 12 direct, 94 transitive.

## Copyright notices

The copyright lines below are copied from the license files that each crate ships.
Where a crate ships no copyright line, its authors are named as its manifest names them.

- **atomic-waker 1.1.2** (Apache-2.0 OR MIT): Copyright (c) 2016 Alex Crichton; Copyright (c) 2017 The Tokio Authors
- **aws-lc-rs 1.20.0** (ISC AND (Apache-2.0 OR ISC)): Copyright Amazon.com, Inc. or its affiliates.
- **aws-lc-sys 0.48.0** (ISC AND (Apache-2.0 OR ISC) AND Apache-2.0 AND MIT AND BSD-3-Clause AND (Apache-2.0 OR ISC OR MIT) AND (Apache-2.0 OR ISC OR MIT-0)): see its license below
- **bitflags 2.13.2** (MIT OR Apache-2.0): Copyright (c) 2014 The Rust Project Developers
- **block-buffer 0.12.2** (MIT OR Apache-2.0): Copyright (c) 2018-2025 The RustCrypto Project Developers
- **bytes 1.12.2** (MIT): Copyright (c) 2018 Carl Lerche
- **cc 1.14.0** (MIT OR Apache-2.0): Copyright (c) 2014 Alex Crichton
- **cfg-if 1.0.5** (MIT OR Apache-2.0): Copyright (c) 2014 Alex Crichton
- **cmake 0.1.58** (MIT OR Apache-2.0): Copyright (c) 2014 Alex Crichton
- **const-oid 0.10.3** (Apache-2.0 OR MIT): Copyright (c) 2020-2026 The RustCrypto Project Developers
- **core-foundation 0.10.1** (MIT OR Apache-2.0): Copyright (c) 2012-2013 Mozilla Foundation
- **core-foundation-sys 0.8.7** (MIT OR Apache-2.0): Copyright (c) 2012-2013 Mozilla Foundation
- **cpufeatures 0.3.2** (MIT OR Apache-2.0): Copyright (c) 2020-2026 The RustCrypto Project Developers
- **crypto-common 0.2.2** (MIT OR Apache-2.0): Copyright (c) 2021-2026 RustCrypto Developers
- **digest 0.11.3** (MIT OR Apache-2.0): Copyright (c) 2017-2025 RustCrypto Developers; Copyright (c) 2017 Artyom Pavlov
- **dunce 1.0.5** (CC0-1.0 OR MIT-0 OR Apache-2.0): Authors: Kornel
- **dyn-clone 1.0.20** (MIT OR Apache-2.0): Authors: David Tolnay
- **equivalent 1.0.3** (Apache-2.0 OR MIT): Copyright (c) 2016--2023
- **errno 0.3.15** (MIT OR Apache-2.0): Copyright (c) 2014 Chris Wong
- **find-msvc-tools 0.1.18** (MIT OR Apache-2.0): Copyright (c) 2014 Alex Crichton
- **futures 0.3.34** (MIT OR Apache-2.0): Copyright (c) 2016 Alex Crichton; Copyright (c) 2017 The Tokio Authors
- **futures-channel 0.3.34** (MIT OR Apache-2.0): Copyright (c) 2016 Alex Crichton; Copyright (c) 2017 The Tokio Authors
- **futures-core 0.3.34** (MIT OR Apache-2.0): Copyright (c) 2016 Alex Crichton; Copyright (c) 2017 The Tokio Authors
- **futures-executor 0.3.34** (MIT OR Apache-2.0): Copyright (c) 2016 Alex Crichton; Copyright (c) 2017 The Tokio Authors
- **futures-io 0.3.34** (MIT OR Apache-2.0): Copyright (c) 2016 Alex Crichton; Copyright (c) 2017 The Tokio Authors
- **futures-macro 0.3.34** (MIT OR Apache-2.0): Copyright (c) 2016 Alex Crichton; Copyright (c) 2017 The Tokio Authors
- **futures-sink 0.3.34** (MIT OR Apache-2.0): Copyright (c) 2016 Alex Crichton; Copyright (c) 2017 The Tokio Authors
- **futures-task 0.3.34** (MIT OR Apache-2.0): Copyright (c) 2016 Alex Crichton; Copyright (c) 2017 The Tokio Authors
- **futures-util 0.3.34** (MIT OR Apache-2.0): Copyright (c) 2016 Alex Crichton; Copyright (c) 2017 The Tokio Authors
- **getrandom 0.4.4** (MIT OR Apache-2.0): Copyright (c) 2018-2026 The rust-random Project Developers; Copyright (c) 2014 The Rust Project Developers
- **hashbrown 0.17.2** (MIT OR Apache-2.0): Copyright (c) 2016 Amanieu d'Antras
- **http 1.6.0** (MIT OR Apache-2.0): Copyright 2017 http-rs authors; Copyright (c) 2017 http-rs authors
- **http-body 1.1.0** (MIT): Copyright (c) 2019-2026 Sean McArthur & Hyper Contributors
- **http-body-util 0.1.5** (MIT): Copyright (c) 2019-2026 Sean McArthur & Hyper Contributors
- **httparse 1.10.1** (MIT OR Apache-2.0): Copyright (c) 2015-2025 Sean McArthur
- **hybrid-array 0.4.16** (MIT OR Apache-2.0): Copyright (c) 2022-2026 The RustCrypto Project Developers
- **hyper 1.13.1** (MIT): Copyright (c) 2014-2026 Sean McArthur
- **hyper-util 0.1.22** (MIT): Copyright (c) 2023-2025 Sean McArthur
- **indexmap 2.15.0** (Apache-2.0 OR MIT): Copyright (c) 2016--2017
- **itoa 1.0.19** (MIT OR Apache-2.0): Authors: David Tolnay
- **jiff 1.2.0** (Unlicense OR MIT): Copyright (c) 2015 Andrew Gallant
- **jiff-core 1.1.2** (Unlicense OR MIT): Copyright (c) 2015 Andrew Gallant
- **jiff-static 1.2.0** (Unlicense OR MIT): Copyright (c) 2015 Andrew Gallant
- **jobserver 0.1.36** (MIT OR Apache-2.0): Copyright (c) 2014 Alex Crichton
- **libc 0.2.191** (MIT OR Apache-2.0): Copyright (c) The Rust Project Developers
- **memchr 2.8.4** (Unlicense OR MIT): Copyright (c) 2015 Andrew Gallant
- **mio 1.2.6** (MIT): Copyright (c) 2014 Carl Lerche and other MIO contributors
- **once_cell 1.21.4** (MIT OR Apache-2.0): Authors: Aleksey Kladov
- **openssl-probe 0.2.2** (MIT OR Apache-2.0): Copyright (c) 2014 Alex Crichton
- **pastey 0.2.4** (MIT OR Apache-2.0): Authors: Aditya Kumar, David Tolnay
- **percent-encoding 2.3.2** (MIT OR Apache-2.0): Copyright (c) 2013-2025 The rust-url developers
- **pin-project-lite 0.2.19** (Apache-2.0 OR MIT): No copyright line in the crate's license files
- **pkg-config 0.3.34** (MIT OR Apache-2.0): Copyright (c) 2014 Alex Crichton
- **portable-atomic 1.15.0** (Apache-2.0 OR MIT): No copyright line in the crate's license files
- **portable-atomic-util 0.2.8** (Apache-2.0 OR MIT): No copyright line in the crate's license files
- **proc-macro2 1.0.107** (MIT OR Apache-2.0): Authors: David Tolnay, Alex Crichton
- **quote 1.0.47** (MIT OR Apache-2.0): Authors: David Tolnay
- **r-efi 7.2.0** (MIT OR Apache-2.0 OR LGPL-2.1-or-later): No copyright line in the crate's license files
- **ref-cast 1.0.27** (MIT OR Apache-2.0): Authors: David Tolnay
- **ref-cast-impl 1.0.27** (MIT OR Apache-2.0): Authors: David Tolnay
- **rmcp 3.17.1** (Apache-2.0): Copyright (c) 2024-2025 Model Context Protocol a Series of LF Projects, LLC.
- **rustls 0.23.49** (Apache-2.0 OR ISC OR MIT): Copyright (c) 2016, Joseph Birr-Pixton <jpixton@gmail.com>; Copyright (c) 2016 Joseph Birr-Pixton <jpixton@gmail.com>
- **rustls-native-certs 0.8.5** (Apache-2.0 OR ISC OR MIT): Copyright (c) 2016, Joseph Birr-Pixton <jpixton@gmail.com>; Copyright (c) 2016 Joseph Birr-Pixton <jpixton@gmail.com>
- **rustls-pki-types 1.16.0** (MIT OR Apache-2.0): Copyright 2023 Dirkjan Ochtman; Copyright (c) 2023 Dirkjan Ochtman <dirkjan@ochtman.nl>
- **rustls-webpki 0.103.17** (ISC): Copyright 2015 Brian Smith.
- **schannel 0.1.31** (MIT): Copyright (c) 2015 steffengy
- **schemars 1.2.3** (MIT): Copyright (c) 2019 Graham Esau
- **schemars_derive 1.2.3** (MIT): Copyright (c) 2019 Graham Esau
- **security-framework 3.7.0** (MIT OR Apache-2.0): Copyright (c) 2015 Steven Fackler
- **security-framework-sys 2.17.0** (MIT OR Apache-2.0): Copyright (c) 2015 Steven Fackler
- **serde 1.0.230** (MIT OR Apache-2.0): Authors: Erick Tryzelaar, David Tolnay
- **serde_core 1.0.230** (MIT OR Apache-2.0): Authors: Erick Tryzelaar, David Tolnay
- **serde_derive 1.0.230** (MIT OR Apache-2.0): Authors: Erick Tryzelaar, David Tolnay
- **serde_derive_internals 0.30.0** (MIT OR Apache-2.0): Authors: Erick Tryzelaar, David Tolnay
- **serde_json 1.0.157** (MIT OR Apache-2.0): No copyright line in the crate's license files
- **sha2 0.11.3** (MIT OR Apache-2.0): Copyright (c) 2016-2026 The RustCrypto Project Developers; Copyright (c) 2016 Artyom Pavlov; Copyright (c) 2009-2013 Mozilla Foundation; Copyright (c) 2006-2009 Graydon Hoare
- **shlex 2.0.1** (MIT OR Apache-2.0): Copyright 2015 Nicholas Allegra (comex).; Copyright (c) 2015 Nicholas Allegra (comex).
- **signal-hook-registry 1.4.9** (MIT OR Apache-2.0): Copyright (c) 2017 tokio-jsonrpc developers
- **slab 0.4.12** (MIT): Copyright (c) 2019 Carl Lerche
- **smallvec 1.16.6** (MIT OR Apache-2.0): Copyright (c) 2018 The Servo Project Developers
- **socket2 0.6.7** (MIT OR Apache-2.0): Copyright (c) 2014 Alex Crichton
- **subtle 2.6.1** (BSD-3-Clause): Copyright (c) 2016-2017 Isis Agora Lovecruft, Henry de Valence. All rights reserved.; Copyright (c) 2016-2024 Isis Agora Lovecruft. All rights reserved.
- **syn 3.0.10** (MIT OR Apache-2.0): Authors: David Tolnay
- **thiserror 2.0.21** (MIT OR Apache-2.0): Authors: David Tolnay
- **thiserror-impl 2.0.21** (MIT OR Apache-2.0): Authors: David Tolnay
- **tinyvec 1.13.3** (Zlib OR Apache-2.0 OR MIT): Copyright (c) 2019 Daniel "Lokathor" Gee.
- **tokio 1.54.2** (MIT): Copyright (c) Tokio Contributors
- **tokio-macros 2.7.2** (MIT): Copyright (c) 2019 Yoshua Wuyts; Copyright (c) Tokio Contributors
- **tokio-rustls 0.26.6** (MIT OR Apache-2.0): Copyright 2017 quininer kel; Copyright (c) 2017 quininer kel
- **tokio-util 0.7.20** (MIT): Copyright (c) Tokio Contributors
- **tracing 0.1.45** (MIT): Copyright (c) 2019 Tokio Contributors
- **tracing-attributes 0.1.32** (MIT): Copyright (c) 2019 Tokio Contributors
- **tracing-core 0.1.37** (MIT): Copyright (c) 2019 Tokio Contributors
- **try-lock 0.2.5** (MIT): Copyright (c) 2018-2023 Sean McArthur; Copyright (c) 2016 Alex Crichton
- **typenum 1.20.1** (MIT OR Apache-2.0): Copyright 2014 Paho Lurie-Gregg; Copyright (c) 2014 Paho Lurie-Gregg
- **unicode-general-category 1.1.0** (Apache-2.0): Authors: YesLogic Pty. Ltd.
- **unicode-ident 1.0.27** ((MIT OR Apache-2.0) AND Unicode-3.0): Copyright © 1991-2023 Unicode, Inc.
- **unicode-normalization 0.1.26** ((MIT OR Apache-2.0) AND Unicode-3.0): Copyright (c) 2015 The Rust Project Developers; Copyright © 1991-2023 Unicode, Inc.
- **untrusted 0.9.0** (ISC): Copyright 2015-2016 Brian Smith.
- **uuid 1.30.1** (Apache-2.0 OR MIT): Copyright (c) 2014 The Rust Project Developers; Copyright (c) 2018 Ashley Mannix, Christopher Armstrong, Dylan DPC, Hunar Roop Kahlon
- **want 0.3.2** (MIT): Copyright (c) 2018-2019 Sean McArthur
- **wasi 0.11.1+wasi-snapshot-preview1** (Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT): Authors: The Cranelift Project Developers
- **windows-link 0.2.1** (MIT OR Apache-2.0): Copyright (c) Microsoft Corporation.
- **windows-sys 0.61.2** (MIT OR Apache-2.0): Copyright (c) Microsoft Corporation.
- **zeroize 1.9.2** (Apache-2.0 OR MIT): Copyright (c) 2018-2026 The RustCrypto Project Developers
- **zmij 1.0.23** (MIT): Authors: David Tolnay

## Rust standard library and C runtimes

Every build links the Rust standard library, which is licensed under MIT OR Apache-2.0
(https://www.rust-lang.org/policies/licenses). The static builds for Linux also link musl
libc, which is licensed under the MIT license (https://musl.libc.org/copyright.html), and
compiler runtime code from the Rust toolchain (MIT OR Apache-2.0, with LLVM exceptions for
some parts). The builds for Windows link the C runtime of Visual C++.

## License texts

Crates under `MIT OR Apache-2.0` may be used under either license; the MIT text is
reproduced for them, and the Apache License 2.0 is in `LICENSE-APACHE`.

### MIT License

```text
MIT License

Copyright (c) Tokio Contributors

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

### Apache License 2.0

See `LICENSE-APACHE`.

### ISC License (rustls-webpki)

```text
Except as otherwise noted, this project is licensed under the following
(ISC-style) terms:

Copyright 2015 Brian Smith.

Permission to use, copy, modify, and/or distribute this software for any
purpose with or without fee is hereby granted, provided that the above
copyright notice and this permission notice appear in all copies.

THE SOFTWARE IS PROVIDED "AS IS" AND THE AUTHORS DISCLAIM ALL WARRANTIES
WITH REGARD TO THIS SOFTWARE INCLUDING ALL IMPLIED WARRANTIES OF
MERCHANTABILITY AND FITNESS. IN NO EVENT SHALL THE AUTHORS BE LIABLE FOR
ANY SPECIAL, DIRECT, INDIRECT, OR CONSEQUENTIAL DAMAGES OR ANY DAMAGES
WHATSOEVER RESULTING FROM LOSS OF USE, DATA OR PROFITS, WHETHER IN AN
ACTION OF CONTRACT, NEGLIGENCE OR OTHER TORTIOUS ACTION, ARISING OUT OF
OR IN CONNECTION WITH THE USE OR PERFORMANCE OF THIS SOFTWARE.

The files under third-party/chromium are licensed as described in
third-party/chromium/LICENSE.
```

### ISC License (untrusted)

```text
// Copyright 2015-2016 Brian Smith.
//
// Permission to use, copy, modify, and/or distribute this software for any
// purpose with or without fee is hereby granted, provided that the above
// copyright notice and this permission notice appear in all copies.
//
// THE SOFTWARE IS PROVIDED "AS IS" AND THE AUTHORS DISCLAIM ALL WARRANTIES
// WITH REGARD TO THIS SOFTWARE INCLUDING ALL IMPLIED WARRANTIES OF
// MERCHANTABILITY AND FITNESS. IN NO EVENT SHALL THE AUTHORS BE LIABLE FOR
// ANY SPECIAL, DIRECT, INDIRECT, OR CONSEQUENTIAL DAMAGES OR ANY DAMAGES
// WHATSOEVER RESULTING FROM LOSS OF USE, DATA OR PROFITS, WHETHER IN AN
// ACTION OF CONTRACT, NEGLIGENCE OR OTHER TORTIOUS ACTION, ARISING OUT OF
// OR IN CONNECTION WITH THE USE OR PERFORMANCE OF THIS SOFTWARE.
```

### BSD 3-Clause License (subtle)

```text
Copyright (c) 2016-2017 Isis Agora Lovecruft, Henry de Valence. All rights reserved.
Copyright (c) 2016-2024 Isis Agora Lovecruft. All rights reserved.

Redistribution and use in source and binary forms, with or without
modification, are permitted provided that the following conditions are
met:

1. Redistributions of source code must retain the above copyright
notice, this list of conditions and the following disclaimer.

2. Redistributions in binary form must reproduce the above copyright
notice, this list of conditions and the following disclaimer in the
documentation and/or other materials provided with the distribution.

3. Neither the name of the copyright holder nor the names of its
contributors may be used to endorse or promote products derived from
this software without specific prior written permission.

THIS SOFTWARE IS PROVIDED BY THE COPYRIGHT HOLDERS AND CONTRIBUTORS "AS
IS" AND ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED
TO, THE IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A
PARTICULAR PURPOSE ARE DISCLAIMED. IN NO EVENT SHALL THE COPYRIGHT
HOLDER OR CONTRIBUTORS BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL,
SPECIAL, EXEMPLARY, OR CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT LIMITED
TO, PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES; LOSS OF USE, DATA, OR
PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON ANY THEORY OF
LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT (INCLUDING
NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE OF THIS
SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.
```

### AWS-LC (aws-lc-rs and aws-lc-sys)

The license file of the C library that `aws-lc-sys` builds, whole:

```text
AWS Libcrypto (AWS-LC)

AWS-LC is a fork of BoringSSL, which is itself a fork of OpenSSL.
Content from these and other sources retains their original licensing,
as described below. New files from AWS-LC are made available under the Apache-2.0 license OR the ISC
license. These licenses are reproduced at the bottom of this file.

```
Copyright Amazon.com, Inc. or its affiliates. All Rights Reserved.
SPDX-License-Identifier: Apache-2.0 OR ISC
```


================================================================================
BoringSSL
================================================================================

BoringSSL is a Google-maintained fork of OpenSSL. Historically, code
authored by Google for BoringSSL was licensed under the ISC License.
BoringSSL has since relicensed upstream to Apache License 2.0. Existing
AWS-LC code originating from BoringSSL retains its ISC license, while
newer code taken from BoringSSL is licensed under Apache License 2.0.

```
Copyright (c) 2014-2024 Google Inc.
SPDX-License-Identifier: ISC
```

Additional individual contributions to BoringSSL-derived code are
covered under the ISC license:

  - Brian Smith (Copyright 2016)
  - Robert Nagy (Copyright 2022)
  - Arm Ltd (Copyright 2020)

```
Copyright (c) 2025-2026 Google Inc.
SPDX-License-Identifier: Apache-2.0
```

================================================================================
OpenSSL
================================================================================

Code derived from the OpenSSL project is licensed under the
Apache License, Version 2.0.

```
Copyright (c) 1998-2011 The OpenSSL Project. All rights reserved.
SPDX-License-Identifier: Apache-2.0
```

Some OpenSSL-derived files also carry the original SSLeay copyright:

```
Copyright (c) 1995-1998 Eric Young (eay@cryptsoft.com). All rights reserved.
SPDX-License-Identifier: Apache-2.0
```

Portions of OpenSSL-derived code include contributions from:

  - Sun Microsystems, Inc. (Copyright 2002)
  - Nokia (Copyright 2005)
  - Intel Corporation (Copyright 2012-2021)

These contributions are covered under the Apache-2.0 license.

================================================================================
mlkem-native
================================================================================

Code from the mlkem-native project is licensed under Apache License 2.0 or MIT or ISC.

```
Copyright (c) The mlkem-native project authors.
SPDX-License-Identifier: Apache-2.0 OR ISC OR MIT
```

================================================================================
mldsa-native
================================================================================

Code from the mldsa-native project is licensed under Apache License 2.0 or MIT or ISC

```
Copyright (c) The mldsa-native project authors.
SPDX-License-Identifier: Apache-2.0 OR ISC OR MIT
```

================================================================================
Third-Party Libraries (compiled into libcrypto/libssl)
================================================================================

Fiat Cryptography
-----------------
Synthesizing Correct-by-Construction Code for Cryptographic Primitives.
See third_party/fiat/LICENSE.

```
Copyright (c) 2015-2020 the fiat-crypto authors.
SPDX-License-Identifier: MIT
```

s2n-bignum
----------
Integer arithmetic routines for cryptography.
See third_party/s2n-bignum/s2n-bignum-imported/LICENSE.

```
Copyright Amazon.com, Inc. or its affiliates. All Rights Reserved.
SPDX-License-Identifier: Apache-2.0 OR ISC OR MIT-0
```

Note: ML-KEM/SHA3 code within s2n-bignum is licensed as
Apache-2.0 OR ISC OR MIT (with attribution), sourced from the
mlkem-native project.

Jitter Entropy RNG
-------------------
CPU Jitter Random Number Generator Library.
See third_party/jitterentropy/jitterentropy-library/LICENSE.

The Jitter Entropy library is dual-licensed under a BSD-style license
and the GNU General Public License Version 2. Amazon expressly elects
to distribute the package under the 3-Clause BSD License and NOT under
GNU General Public License Version 2.

```
Copyright (C) 2017 - 2025, Stephan Mueller <smueller@chronox.de>.
SPDX-License-Identifier: BSD-3-Clause
```

Keccak / AES Reference Implementations
---------------------------------------
Public domain (CC0) contributions.
https://creativecommons.org/public-domain/cc0

Code from sources and by authors listed in comments on top of the respective files.


================================================================================
Third-Party Libraries (NOT compiled into libcrypto/libssl)
================================================================================

The following are used for testing and build tooling only. Distributing
code linked against AWS-LC (libcrypto/libssl) does NOT trigger these
license obligations.

Google Test
-----------
See third_party/googletest/LICENSE.

```
Copyright 2008 Google Inc.
SPDX-License-Identifier: BSD-3-Clause
```

Go Standard Library
-------------------
Code in ssl/test/runner/ is derived from the Go standard library.

```
Copyright (c) The Go Authors. All rights reserved.
SPDX-License-Identifier: BSD-3-Clause
```

Wycheproof Test Vectors
------------------------
Project Wycheproof is a community managed repository of test vectors that can be used by cryptography library
developers to test against known attacks, specification inconsistencies, and other various implementation bugs.

See third_party/wycheproof_testvectors/LICENSE.

```
SPDX-License-Identifier: Apache-2.0
```


================================================================================
Full License Texts
================================================================================

Apache License 2.0
------------------
Apache License
Version 2.0, January 2004
http://www.apache.org/licenses/

TERMS AND CONDITIONS FOR USE, REPRODUCTION, AND DISTRIBUTION

    1. Definitions.

        "License" shall mean the terms and conditions for use, reproduction, and distribution as defined by Sections 1 through 9 of this document.

        "Licensor" shall mean the copyright owner or entity authorized by the copyright owner that is granting the License.

        "Legal Entity" shall mean the union of the acting entity and all other entities that control, are controlled by, or are under common control with that entity. For the purposes of this definition, "control" means (i) the power, direct or indirect, to cause the direction or management of such entity, whether by contract or otherwise, or (ii) ownership of fifty percent (50%) or more of the outstanding shares, or (iii) beneficial ownership of such entity.

        "You" (or "Your") shall mean an individual or Legal Entity exercising permissions granted by this License.

        "Source" form shall mean the preferred form for making modifications, including but not limited to software source code, documentation source, and configuration files.

        "Object" form shall mean any form resulting from mechanical transformation or translation of a Source form, including but not limited to compiled object code, generated documentation, and conversions to other media types.

        "Work" shall mean the work of authorship, whether in Source or Object form, made available under the License, as indicated by a copyright notice that is included in or attached to the work (an example is provided in the Appendix below).

        "Derivative Works" shall mean any work, whether in Source or Object form, that is based on (or derived from) the Work and for which the editorial revisions, annotations, elaborations, or other modifications represent, as a whole, an original work of authorship. For the purposes of this License, Derivative Works shall not include works that remain separable from, or merely link (or bind by name) to the interfaces of, the Work and Derivative Works thereof.

        "Contribution" shall mean any work of authorship, including the original version of the Work and any modifications or additions to that Work or Derivative Works thereof, that is intentionally submitted to Licensor for inclusion in the Work by the copyright owner or by an individual or Legal Entity authorized to submit on behalf of the copyright owner. For the purposes of this definition, "submitted" means any form of electronic, verbal, or written communication sent to the Licensor or its representatives, including but not limited to communication on electronic mailing lists, source code control systems, and issue tracking systems that are managed by, or on behalf of, the Licensor for the purpose of discussing and improving the Work, but excluding communication that is conspicuously marked or otherwise designated in writing by the copyright owner as "Not a Contribution."

        "Contributor" shall mean Licensor and any individual or Legal Entity on behalf of whom a Contribution has been received by Licensor and subsequently incorporated within the Work.
    2. Grant of Copyright License. Subject to the terms and conditions of this License, each Contributor hereby grants to You a perpetual, worldwide, non-exclusive, no-charge, royalty-free, irrevocable copyright license to reproduce, prepare Derivative Works of, publicly display, publicly perform, sublicense, and distribute the Work and such Derivative Works in Source or Object form.
    3. Grant of Patent License. Subject to the terms and conditions of this License, each Contributor hereby grants to You a perpetual, worldwide, non-exclusive, no-charge, royalty-free, irrevocable (except as stated in this section) patent license to make, have made, use, offer to sell, sell, import, and otherwise transfer the Work, where such license applies only to those patent claims licensable by such Contributor that are necessarily infringed by their Contribution(s) alone or by combination of their Contribution(s) with the Work to which such Contribution(s) was submitted. If You institute patent litigation against any entity (including a cross-claim or counterclaim in a lawsuit) alleging that the Work or a Contribution incorporated within the Work constitutes direct or contributory patent infringement, then any patent licenses granted to You under this License for that Work shall terminate as of the date such litigation is filed.
    4. Redistribution. You may reproduce and distribute copies of the Work or Derivative Works thereof in any medium, with or without modifications, and in Source or Object form, provided that You meet the following conditions:
        (a) You must give any other recipients of the Work or Derivative Works a copy of this License; and
        (b) You must cause any modified files to carry prominent notices stating that You changed the files; and
        (c) You must retain, in the Source form of any Derivative Works that You distribute, all copyright, patent, trademark, and attribution notices from the Source form of the Work, excluding those notices that do not pertain to any part of the Derivative Works; and
        (d) If the Work includes a "NOTICE" text file as part of its distribution, then any Derivative Works that You distribute must include a readable copy of the attribution notices contained within such NOTICE file, excluding those notices that do not pertain to any part of the Derivative Works, in at least one of the following places: within a NOTICE text file distributed as part of the Derivative Works; within the Source form or documentation, if provided along with the Derivative Works; or, within a display generated by the Derivative Works, if and wherever such third-party notices normally appear. The contents of the NOTICE file are for informational purposes only and do not modify the License. You may add Your own attribution notices within Derivative Works that You distribute, alongside or as an addendum to the NOTICE text from the Work, provided that such additional attribution notices cannot be construed as modifying the License.

    You may add Your own copyright statement to Your modifications and may provide additional or different license terms and conditions for use, reproduction, or distribution of Your modifications, or for any such Derivative Works as a whole, provided Your use, reproduction, and distribution of the Work otherwise complies with the conditions stated in this License.
    5. Submission of Contributions. Unless You explicitly state otherwise, any Contribution intentionally submitted for inclusion in the Work by You to the Licensor shall be under the terms and conditions of this License, without any additional terms or conditions. Notwithstanding the above, nothing herein shall supersede or modify the terms of any separate license agreement you may have executed with Licensor regarding such Contributions.
    6. Trademarks. This License does not grant permission to use the trade names, trademarks, service marks, or product names of the Licensor, except as required for reasonable and customary use in describing the origin of the Work and reproducing the content of the NOTICE file.
    7. Disclaimer of Warranty. Unless required by applicable law or agreed to in writing, Licensor provides the Work (and each Contributor provides its Contributions) on an "AS IS" BASIS, WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied, including, without limitation, any warranties or conditions of TITLE, NON-INFRINGEMENT, MERCHANTABILITY, or FITNESS FOR A PARTICULAR PURPOSE. You are solely responsible for determining the appropriateness of using or redistributing the Work and assume any risks associated with Your exercise of permissions under this License.
    8. Limitation of Liability. In no event and under no legal theory, whether in tort (including negligence), contract, or otherwise, unless required by applicable law (such as deliberate and grossly negligent acts) or agreed to in writing, shall any Contributor be liable to You for damages, including any direct, indirect, special, incidental, or consequential damages of any character arising as a result of this License or out of the use or inability to use the Work (including but not limited to damages for loss of goodwill, work stoppage, computer failure or malfunction, or any and all other commercial damages or losses), even if such Contributor has been advised of the possibility of such damages.
    9. Accepting Warranty or Additional Liability. While redistributing the Work or Derivative Works thereof, You may choose to offer, and charge a fee for, acceptance of support, warranty, indemnity, or other liability obligations and/or rights consistent with this License. However, in accepting such obligations, You may act only on Your own behalf and on Your sole responsibility, not on behalf of any other Contributor, and only if You agree to indemnify, defend, and hold each Contributor harmless for any liability incurred by, or claims asserted against, such Contributor by reason of your accepting any such warranty or additional liability.

END OF TERMS AND CONDITIONS

APPENDIX: How to apply the Apache License to your work.

To apply the Apache License to your work, attach the following boilerplate notice, with the fields enclosed by brackets "[]" replaced with your own identifying information. (Don't include the brackets!) The text should be enclosed in the appropriate comment syntax for the file format. We also recommend that a file or class name and description of purpose be included on the same "printed page" as the copyright notice for easier identification within third-party archives.

Copyright [yyyy] [name of copyright owner]

Licensed under the Apache License, Version 2.0 (the "License");
you may not use this file except in compliance with the License.
You may obtain a copy of the License at

http://www.apache.org/licenses/LICENSE-2.0

Unless required by applicable law or agreed to in writing, software
distributed under the License is distributed on an "AS IS" BASIS,
WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
See the License for the specific language governing permissions and
limitations under the License.

ISC License
-----------
Permission to use, copy, modify, and/or distribute this software for
any purpose with or without fee is hereby granted, provided that the
above copyright notice and this permission notice appear in all copies.

THE SOFTWARE IS PROVIDED "AS IS" AND THE AUTHOR DISCLAIMS ALL
WARRANTIES WITH REGARD TO THIS SOFTWARE INCLUDING ALL IMPLIED
WARRANTIES OF MERCHANTABILITY AND FITNESS. IN NO EVENT SHALL THE
AUTHOR BE LIABLE FOR ANY SPECIAL, DIRECT, INDIRECT, OR CONSEQUENTIAL
DAMAGES OR ANY DAMAGES WHATSOEVER RESULTING FROM LOSS OF USE, DATA OR
PROFITS, WHETHER IN AN ACTION OF CONTRACT, NEGLIGENCE OR OTHER
TORTIOUS ACTION, ARISING OUT OF OR IN CONNECTION WITH THE USE OR
PERFORMANCE OF THIS SOFTWARE.

MIT License
-----------
Permission is hereby granted, free of charge, to any person obtaining
a copy of this software and associated documentation files (the
"Software"), to deal in the Software without restriction, including
without limitation the rights to use, copy, modify, merge, publish,
distribute, sublicense, and/or sell copies of the Software, and to
permit persons to whom the Software is furnished to do so, subject to
the following conditions:

The above copyright notice and this permission notice shall be
included in all copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND,
EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF
MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT.
IN NO EVENT SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY
CLAIM, DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION OF CONTRACT,
TORT OR OTHERWISE, ARISING FROM, OUT OF OR IN CONNECTION WITH THE
SOFTWARE OR THE USE OR OTHER DEALINGS IN THE SOFTWARE.

BSD 3-Clause License
--------------------
Redistribution and use in source and binary forms, with or without
modification, are permitted provided that the following conditions
are met:

1. Redistributions of source code must retain the above copyright
   notice, this list of conditions and the following disclaimer.

2. Redistributions in binary form must reproduce the above copyright
   notice, this list of conditions and the following disclaimer in the
   documentation and/or other materials provided with the distribution.

3. Neither the name of the copyright holder nor the names of its
   contributors may be used to endorse or promote products derived
   from this software without specific prior written permission.

THIS SOFTWARE IS PROVIDED BY THE COPYRIGHT HOLDERS AND CONTRIBUTORS
"AS IS" AND ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT
LIMITED TO, THE IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR
A PARTICULAR PURPOSE ARE DISCLAIMED. IN NO EVENT SHALL THE COPYRIGHT
HOLDER OR CONTRIBUTORS BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL,
SPECIAL, EXEMPLARY, OR CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT
LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES; LOSS OF USE,
DATA, OR PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON ANY
THEORY OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT
(INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE
OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.

MIT No Attribution (MIT-0)
--------------------------
Permission is hereby granted, free of charge, to any person obtaining a copy of this software and associated documentation files (the "Software"), to deal in the Software without restriction, including without limitation the rights to use, copy, modify, merge, publish, distribute, sublicense, and/or sell copies of the Software, and to permit persons to whom the Software is furnished to do so.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM, OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE SOFTWARE.
```

### Unicode License V3 (unicode-ident)

```text
UNICODE LICENSE V3

COPYRIGHT AND PERMISSION NOTICE

Copyright © 1991-2023 Unicode, Inc.

NOTICE TO USER: Carefully read the following legal agreement. BY
DOWNLOADING, INSTALLING, COPYING OR OTHERWISE USING DATA FILES, AND/OR
SOFTWARE, YOU UNEQUIVOCALLY ACCEPT, AND AGREE TO BE BOUND BY, ALL OF THE
TERMS AND CONDITIONS OF THIS AGREEMENT. IF YOU DO NOT AGREE, DO NOT
DOWNLOAD, INSTALL, COPY, DISTRIBUTE OR USE THE DATA FILES OR SOFTWARE.

Permission is hereby granted, free of charge, to any person obtaining a
copy of data files and any associated documentation (the "Data Files") or
software and any associated documentation (the "Software") to deal in the
Data Files or Software without restriction, including without limitation
the rights to use, copy, modify, merge, publish, distribute, and/or sell
copies of the Data Files or Software, and to permit persons to whom the
Data Files or Software are furnished to do so, provided that either (a)
this copyright and permission notice appear with all copies of the Data
Files or Software, or (b) this copyright and permission notice appear in
associated Documentation.

THE DATA FILES AND SOFTWARE ARE PROVIDED "AS IS", WITHOUT WARRANTY OF ANY
KIND, EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF
MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT OF
THIRD PARTY RIGHTS.

IN NO EVENT SHALL THE COPYRIGHT HOLDER OR HOLDERS INCLUDED IN THIS NOTICE
BE LIABLE FOR ANY CLAIM, OR ANY SPECIAL INDIRECT OR CONSEQUENTIAL DAMAGES,
OR ANY DAMAGES WHATSOEVER RESULTING FROM LOSS OF USE, DATA OR PROFITS,
WHETHER IN AN ACTION OF CONTRACT, NEGLIGENCE OR OTHER TORTIOUS ACTION,
ARISING OUT OF OR IN CONNECTION WITH THE USE OR PERFORMANCE OF THE DATA
FILES OR SOFTWARE.

Except as contained in this notice, the name of a copyright holder shall
not be used in advertising or otherwise to promote the sale, use or other
dealings in these Data Files or Software without prior written
authorization of the copyright holder.
```

### The Unlicense (memchr)

```text
This is free and unencumbered software released into the public domain.

Anyone is free to copy, modify, publish, use, compile, sell, or
distribute this software, either in source code form or as a compiled
binary, for any purpose, commercial or non-commercial, and by any
means.

In jurisdictions that recognize copyright laws, the author or authors
of this software dedicate any and all copyright interest in the
software to the public domain. We make this dedication for the benefit
of the public at large and to the detriment of our heirs and
successors. We intend this dedication to be an overt act of
relinquishment in perpetuity of all present and future rights to this
software under copyright law.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND,
EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF
MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT.
IN NO EVENT SHALL THE AUTHORS BE LIABLE FOR ANY CLAIM, DAMAGES OR
OTHER LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE,
ARISING FROM, OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR
OTHER DEALINGS IN THE SOFTWARE.

For more information, please refer to <http://unlicense.org/>
```

### Apache License 2.0 with LLVM Exceptions (wasi)

```text

                                 Apache License
                           Version 2.0, January 2004
                        http://www.apache.org/licenses/

   TERMS AND CONDITIONS FOR USE, REPRODUCTION, AND DISTRIBUTION

   1. Definitions.

      "License" shall mean the terms and conditions for use, reproduction,
      and distribution as defined by Sections 1 through 9 of this document.

      "Licensor" shall mean the copyright owner or entity authorized by
      the copyright owner that is granting the License.

      "Legal Entity" shall mean the union of the acting entity and all
      other entities that control, are controlled by, or are under common
      control with that entity. For the purposes of this definition,
      "control" means (i) the power, direct or indirect, to cause the
      direction or management of such entity, whether by contract or
      otherwise, or (ii) ownership of fifty percent (50%) or more of the
      outstanding shares, or (iii) beneficial ownership of such entity.

      "You" (or "Your") shall mean an individual or Legal Entity
      exercising permissions granted by this License.

      "Source" form shall mean the preferred form for making modifications,
      including but not limited to software source code, documentation
      source, and configuration files.

      "Object" form shall mean any form resulting from mechanical
      transformation or translation of a Source form, including but
      not limited to compiled object code, generated documentation,
      and conversions to other media types.

      "Work" shall mean the work of authorship, whether in Source or
      Object form, made available under the License, as indicated by a
      copyright notice that is included in or attached to the work
      (an example is provided in the Appendix below).

      "Derivative Works" shall mean any work, whether in Source or Object
      form, that is based on (or derived from) the Work and for which the
      editorial revisions, annotations, elaborations, or other modifications
      represent, as a whole, an original work of authorship. For the purposes
      of this License, Derivative Works shall not include works that remain
      separable from, or merely link (or bind by name) to the interfaces of,
      the Work and Derivative Works thereof.

      "Contribution" shall mean any work of authorship, including
      the original version of the Work and any modifications or additions
      to that Work or Derivative Works thereof, that is intentionally
      submitted to Licensor for inclusion in the Work by the copyright owner
      or by an individual or Legal Entity authorized to submit on behalf of
      the copyright owner. For the purposes of this definition, "submitted"
      means any form of electronic, verbal, or written communication sent
      to the Licensor or its representatives, including but not limited to
      communication on electronic mailing lists, source code control systems,
      and issue tracking systems that are managed by, or on behalf of, the
      Licensor for the purpose of discussing and improving the Work, but
      excluding communication that is conspicuously marked or otherwise
      designated in writing by the copyright owner as "Not a Contribution."

      "Contributor" shall mean Licensor and any individual or Legal Entity
      on behalf of whom a Contribution has been received by Licensor and
      subsequently incorporated within the Work.

   2. Grant of Copyright License. Subject to the terms and conditions of
      this License, each Contributor hereby grants to You a perpetual,
      worldwide, non-exclusive, no-charge, royalty-free, irrevocable
      copyright license to reproduce, prepare Derivative Works of,
      publicly display, publicly perform, sublicense, and distribute the
      Work and such Derivative Works in Source or Object form.

   3. Grant of Patent License. Subject to the terms and conditions of
      this License, each Contributor hereby grants to You a perpetual,
      worldwide, non-exclusive, no-charge, royalty-free, irrevocable
      (except as stated in this section) patent license to make, have made,
      use, offer to sell, sell, import, and otherwise transfer the Work,
      where such license applies only to those patent claims licensable
      by such Contributor that are necessarily infringed by their
      Contribution(s) alone or by combination of their Contribution(s)
      with the Work to which such Contribution(s) was submitted. If You
      institute patent litigation against any entity (including a
      cross-claim or counterclaim in a lawsuit) alleging that the Work
      or a Contribution incorporated within the Work constitutes direct
      or contributory patent infringement, then any patent licenses
      granted to You under this License for that Work shall terminate
      as of the date such litigation is filed.

   4. Redistribution. You may reproduce and distribute copies of the
      Work or Derivative Works thereof in any medium, with or without
      modifications, and in Source or Object form, provided that You
      meet the following conditions:

      (a) You must give any other recipients of the Work or
          Derivative Works a copy of this License; and

      (b) You must cause any modified files to carry prominent notices
          stating that You changed the files; and

      (c) You must retain, in the Source form of any Derivative Works
          that You distribute, all copyright, patent, trademark, and
          attribution notices from the Source form of the Work,
          excluding those notices that do not pertain to any part of
          the Derivative Works; and

      (d) If the Work includes a "NOTICE" text file as part of its
          distribution, then any Derivative Works that You distribute must
          include a readable copy of the attribution notices contained
          within such NOTICE file, excluding those notices that do not
          pertain to any part of the Derivative Works, in at least one
          of the following places: within a NOTICE text file distributed
          as part of the Derivative Works; within the Source form or
          documentation, if provided along with the Derivative Works; or,
          within a display generated by the Derivative Works, if and
          wherever such third-party notices normally appear. The contents
          of the NOTICE file are for informational purposes only and
          do not modify the License. You may add Your own attribution
          notices within Derivative Works that You distribute, alongside
          or as an addendum to the NOTICE text from the Work, provided
          that such additional attribution notices cannot be construed
          as modifying the License.

      You may add Your own copyright statement to Your modifications and
      may provide additional or different license terms and conditions
      for use, reproduction, or distribution of Your modifications, or
      for any such Derivative Works as a whole, provided Your use,
      reproduction, and distribution of the Work otherwise complies with
      the conditions stated in this License.

   5. Submission of Contributions. Unless You explicitly state otherwise,
      any Contribution intentionally submitted for inclusion in the Work
      by You to the Licensor shall be under the terms and conditions of
      this License, without any additional terms or conditions.
      Notwithstanding the above, nothing herein shall supersede or modify
      the terms of any separate license agreement you may have executed
      with Licensor regarding such Contributions.

   6. Trademarks. This License does not grant permission to use the trade
      names, trademarks, service marks, or product names of the Licensor,
      except as required for reasonable and customary use in describing the
      origin of the Work and reproducing the content of the NOTICE file.

   7. Disclaimer of Warranty. Unless required by applicable law or
      agreed to in writing, Licensor provides the Work (and each
      Contributor provides its Contributions) on an "AS IS" BASIS,
      WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or
      implied, including, without limitation, any warranties or conditions
      of TITLE, NON-INFRINGEMENT, MERCHANTABILITY, or FITNESS FOR A
      PARTICULAR PURPOSE. You are solely responsible for determining the
      appropriateness of using or redistributing the Work and assume any
      risks associated with Your exercise of permissions under this License.

   8. Limitation of Liability. In no event and under no legal theory,
      whether in tort (including negligence), contract, or otherwise,
      unless required by applicable law (such as deliberate and grossly
      negligent acts) or agreed to in writing, shall any Contributor be
      liable to You for damages, including any direct, indirect, special,
      incidental, or consequential damages of any character arising as a
      result of this License or out of the use or inability to use the
      Work (including but not limited to damages for loss of goodwill,
      work stoppage, computer failure or malfunction, or any and all
      other commercial damages or losses), even if such Contributor
      has been advised of the possibility of such damages.

   9. Accepting Warranty or Additional Liability. While redistributing
      the Work or Derivative Works thereof, You may choose to offer,
      and charge a fee for, acceptance of support, warranty, indemnity,
      or other liability obligations and/or rights consistent with this
      License. However, in accepting such obligations, You may act only
      on Your own behalf and on Your sole responsibility, not on behalf
      of any other Contributor, and only if You agree to indemnify,
      defend, and hold each Contributor harmless for any liability
      incurred by, or claims asserted against, such Contributor by reason
      of your accepting any such warranty or additional liability.

   END OF TERMS AND CONDITIONS

   APPENDIX: How to apply the Apache License to your work.

      To apply the Apache License to your work, attach the following
      boilerplate notice, with the fields enclosed by brackets "[]"
      replaced with your own identifying information. (Don't include
      the brackets!)  The text should be enclosed in the appropriate
      comment syntax for the file format. We also recommend that a
      file or class name and description of purpose be included on the
      same "printed page" as the copyright notice for easier
      identification within third-party archives.

   Copyright [yyyy] [name of copyright owner]

   Licensed under the Apache License, Version 2.0 (the "License");
   you may not use this file except in compliance with the License.
   You may obtain a copy of the License at

       http://www.apache.org/licenses/LICENSE-2.0

   Unless required by applicable law or agreed to in writing, software
   distributed under the License is distributed on an "AS IS" BASIS,
   WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
   See the License for the specific language governing permissions and
   limitations under the License.


--- LLVM Exceptions to the Apache 2.0 License ----

As an exception, if, as a result of your compiling your source code, portions
of this Software are embedded into an Object form of such source code, you
may redistribute such embedded portions in such Object form without complying
with the conditions of Sections 4(a), 4(b) and 4(d) of the License.

In addition, if you combine or link compiled forms of this Software with
software that is licensed under the GPLv2 ("Combined Software") and if a
court of competent jurisdiction determines that the patent provision (Section
3), the indemnity provision (Section 9) or other Section of the License
conflicts with the conditions of the GPLv2, you may retroactively and
prospectively choose to deem waived or otherwise exclude such Section(s) of
the License, but only in their entirety and only with respect to the Combined
Software.
```
