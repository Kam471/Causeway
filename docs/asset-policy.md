# Asset policy

**Nothing from the game is stored in this repository.** Everything is built on your own PC from
files you supply. The same goes for any other proprietary material.

## Not allowed in git

In any form (files, string literals, fixtures, snapshots, docs, comments, commit messages):

* the title's assets: models, textures, shaders, audio, video, text, archives;
* its executable or any part of it: data, strings, tables, code bytes;
* anything derived from those: converted assets, decompiled code, shader dumps, extracted tables;
* the title data below: addresses in the executable, byte signatures of its code, build hashes of
  the executable, hashes of its shaders, store IDs and keys.

Name the pass or function in words instead of quoting its hash or address.

## Title data (`LARP_TITLE_DATA`)

The parts of the layer that hook the title or fix one of its shaders need the title data. It lives
in a folder outside the repository. `crates/larp-title` builds from it:

* `LARP_TITLE_DATA` set to that folder: the real values are compiled in, the build is the full
  layer (`cfg(larp_title_data)`), and tests that need real values run.
* unset: the stubs in `crates/larp-title/stub/` are used. They hold the same items with neutral
  values (no address, no signature, no hash), so the layer builds and runs, and every hook or
  shader fix that needs the data stays off. Hooks that cannot tell on their own check
  `larp_title::PRESENT` and log `title data not built in: <feature> off` once.

Every file in `stub/` must have a real counterpart in the folder, or the build stops and names the
missing ones. A new hook or shader fix puts its values in a new data file and a matching stub,
never in the code.

The release build gets the folder from an encrypted file, `title-data.tar.gz.enc`, on a draft
release named `title-data` (drafts are seen only by people with write access), with the key in
the `LARP_TITLE_DATA_KEY` secret. It is never in git. Without the key, as in a fork, the release
workflow builds with the stubs and the release notes say so.

## Allowed

* our own code that understands formats;
* names we choose for the title's functions and passes;
* struct and field offsets, name hashes the title's scripts use (joaat), public version numbers;
* small interoperability constants (magic numbers, enum values) we write;
* synthetic test data made by our own code.
* original launcher artwork. The Play header at `launcher/src/lagoon.webp`
  is an illustration of a fictional waterfront created for Causeway using
  OpenAI image generation from text alone. The launcher test pins this one
  image by size and SHA-256. Other WebP and RIFF files remain disallowed.
* the size and SHA-256 of each file of the Xbox package, in the launcher's
  `launcher/src-tauri/src/game-files.json`, so it can tell a player whether their copy is complete.
  A hash gives out no game data. The owner allowed this on 2026-12-13: "hashes are fine as long as
  they don't give out actual game data and copyrighted material". Addresses, code signatures and
  shader hashes still live only in the title data.

## The one exception

`crates/larp-formats/src/bcpack-tables.bin` (about 78 KB): the constant tables of the BCPack
format. A BCPack stream cannot be decoded without exactly these tables and they cannot be derived,
so they ship with VIctory and its forks (decision of 2026-11-23, an entry in `xtask/src/policy.rs`).
They are part of the format, not our work, and the repository's licence does not cover them.

## Enforcement

1. `.gitignore` keeps common data types and `/title-data/` out of `git status`.
2. `cargo xtask policy` (run by the pre-commit hook and by CI) is an allowlist: files must have an
   allowed type, stay under 768 KiB, hold no binary data or known binary signatures, and hold no
   long hex or base64 runs. Exceptions need an entry with a reason in `xtask/src/policy.rs`.
3. Tests that need real files take their paths from environment variables and skip when unset.

The Metal checks use three original, synthetic `.metal` programs. The policy lists their
exact source paths and applies every text and embedded-data check to them. Compiled
`.air` and `.metallib` outputs stay in the build directory.

## If something slips through

A follow-up commit is not enough: the history has to be rewritten. Tell the repository's owner
before anything else.
