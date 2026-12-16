# Colossus 0.1.0 — capability matrix

1. **BLOCKED — Stock size and offset** (`src/lib.rs`, BLOCKED stubs): native `StructureBlockEditScreen`, `handleSetStructureBlock`, and `StructureBlock` deserialization still own their clamps. No sanctioned override verified; no substitute screen shipped.
2. **PARTIAL — Settings** (`src/lib.rs`, `src/limits_core.rs`, `assets/colossus/lang/`): five bilingual controls installed; default size 128, render 256, corner 0 meaning follow size, warning 4M, cap 16M. Runtime application, including stock outline distance, requires the host APIs below.
3. **PARTIAL — Corner cache** (`src/corners_core.rs`, `Corners::update`/`bounds`): tested position/name index; lookup visits only matching named corner records, not world volume. No authoritative lifecycle plus Detect Size integration.
4. **BLOCKED — Dedicated creative tab** (`src/lib.rs`, BLOCKED stubs): the verified build hook edits existing tab contents, not category registration. No operator-item leakage into ordinary tabs.
5. **BLOCKED — Stock Jigsaw** (`src/lib.rs`, BLOCKED stubs): bounded native codec and no verified simple limit hook; did not register a replacement structure type.
6. **DONE — Multiplayer compatibility** (`src/lib.rs`): no mod payload, no stock packet changes and no bypass of the server's checks. There is no multiplayer limit lift in this build.
7. **PARTIAL — Phone safety** (`src/limits_core.rs`, `policy`): bounded, overflow-safe policy tested independently. The live gate, localized volume warning and incremental progress require native operation integration; this module starts no world jobs and has no per-frame hooks.

Provenance: clean-room Rust logic based on the requested behavior; no original mod code copied. Released under LGPL-3.0-or-later at the user's request. The repository's Frame Doctor placeholder icon is reused under MIT separately. See NOTICE.
