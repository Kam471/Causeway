# System RAM and GPU VRAM: the separation the layer works with

This is the audit the placement ledger and the direct-access work were written from, updated to
the tree they are in. It says which memory belongs to whom, which heap class the API reports for
every host buffer the layer makes, why copies are admitted the way they are, and where the two
memory domains meet.

## 1. The platform model

The title is an Xbox Series title. On the console its GPU memory is unified memory: a GPU virtual
address is a CPU address, and the title's own CPU steps read and write exactly what its shaders
read and write.

On the PC the layer runs the title natively with a host GPU behind it, and the host has two memory
domains: system RAM (what the CPU owns) and the card's local VRAM (what the GPU owns). The D3D12
copy machinery moves bytes between them:

- `D3D12_HEAP_TYPE_CUSTOM` + write-back + L0: host buffers in system memory that the CPU maps and
  shaders read and write over the bus (`Host::shared_buffer`, `CardCpu::allocate`);
- `D3D12_HEAP_TYPE_DEFAULT`: device-local memory (`Host::uav_buffer`);
- `UPLOAD` / `READBACK`: the CPU-visible staging kinds (`Host::upload_buffer`,
  `Host::read_back_buffer`);
- `GPU_UPLOAD` (resizable BAR): VRAM the CPU maps (`Host::mapped_card_buffer`).

"The console's memory" is not one of these. The layer reproduces it: `xmem` makes pagefile-backed
sections for the title's physical pages, maps views of them at the title's addresses through
placeholders, and the title runs against those views. So a title address is a view of a section
page, and the section keeps the page alive while anything of ours holds a view of it
(`crate::inplace::SectionView`).

## 2. Heap classes, as the API reports them

The placement ledger (`crate::residency`) asks every host buffer it sees which heap class the API
reports for it: `HeapClass` and `class_of` call `ID3D12Resource::GetHeapProperties`.
`residency::placed` counts every buffer made by the copy and transfer machinery in
`host.rs` (shared, upload, read-back, unordered-access and CPU-mapped card buffers) by class and
bytes. The five-second line prints the counts.

This is deliberately the API's answer, not a claim about physical placement: a `DEFAULT`
allocation is counted as device-local because that is the heap class the API reports, not because
the bytes are proven resident. D3D12 has no per-resource residency query, and WDDM may page a
`DEFAULT` resource out. Nothing in this tree claims physical residency.

## 3. Ownership

- **CPU-owned, stays in system memory**: the title's own allocations and their section views; host
  mirrors of title memory (`CardCpu` and the single-sided shared buffers); staging and read-back
  buffers; the descriptor-stride table and per-draw CPU-written scratch; the layer's UI and CPU
  bookkeeping.
- **GPU-owned, device-local**: the card sides of title buffers and windows (`Card` with a
  `DEFAULT` buffer), the by-address arenas (`ARENA_CARD_BYTES`), textures and render targets the
  layer creates, depth twins, and the indirect-clamp buffers. Their contents are the card's; the
  layer keeps track of what changed and sends/fetches it.
- **Cross-domain transfers, explicit**: every two-sided copy (`shadow`'s refresh, sends, compare
  and copy-back; texture detiling staging; read-backs) and every directly placed buffer (below).
- **Directly placed title memory**: a buffer placed over the title's own section page or private
  allocation (`crate::inplace`), behind switches (section 6). The GPU reads and writes the
  title's bytes in place; there is no host copy for it at all.
- **Not established from source**: the driver's actual placement and pinning decisions
  (`GetHeapProperties` reports what was asked for, not where the bytes are).

## 4. How a copy is admitted

Title buffers (`shadow::lookup`) and windows (`shadow::loose`) ask `shadow::card_admission` /
`shadow::window_admission` before anything is allocated: the `cards` switch, `card_limits` /
`window_card_most` sizes, `Host::card_ready`, the DXGI budget line (`card_room_kept_on` 97% or
80% for buffers; `window_line` with the kept room and `resource::room_line` for windows;
`resource::card_copy_fits`), and the path's own byte cap. A refusal is a reason
(`residency::Fallback`), not silence, and the copy then stays in system memory.

The windows' device-local side is deliberately late for many windows: `card_late` gives a card
side only to windows asked for in two or more frames, most asked first. A window that would get no
card side this frame is not a refusal by the policy and is not placed directly before that
decision; it is a copy in system memory until the late policy gives it a device-local side (or
not).

The second memory sides are experiments, off by default: `VICTORY_CARD_ALL` gives every title
buffer's copy a second system-memory side, and `VICTORY_WINDOWS_OWN` does it for windows. A
second side is system memory. It is counted by the placement ledger, not against the device-local
budget of its path (section 5).

## 5. The placement ledger

`residency::placement_line` prints, every 5 seconds while a copy in system memory is alive (or
when `VICTORY_MEMORY_REPORT` is set; `=0` silences it):

- host buffers made since the start as the API reports them: count and MB by `HeapClass`;
- copies whose GPU-visible side is system memory: alive count and MB by `Fallback` reason
  (switch off, not eligible, host unavailable, budget, cap, allocation failed, view copy), and the
  total made since the start;
- directly backed copies: windows and title buffers alive, total made, and the refused direct asks
  by `NoDirect` reason (not openable, cap, host refused, host unavailable);
- the system's DXGI local and shared usage/budget for comparison.

The line is the measurement the direct-access switches are evaluated with: run with the switches
off, then on the same save, and compare what moved from the fallback classes to the directly
backed counts and what still had to copy.

## 6. Direct access

`crate::inplace` opens the title's own memory as a host heap and places a buffer in it:

- `inplace::openability` classifies a range: private memory committed whole, one contiguous run
  of one section (`Openability::View`), or a refusal (`Unmapped`, `Scattered`, `Holes`);
- for a section run, a refcounted `SectionView` maps our own view of the run,
  `OpenExistingHeapFromAddress1` opens a heap on that view, and a placed buffer covers the range;
  one view and one heap are shared per run (`REGIONS`, `REGION_MOST` 512 MiB), and the view keeps
  the section's pages alive after the title unmaps its own view and closes its handle;
- for private memory, a committed part of the allocation is opened the same way. A heap over the
  title's private pages pins them, so the title's own `VirtualFree`/`VirtualProtect` there can
  fail while it stands; that is the documented private-placement exception, and why the page-pool
  view is the recommended route;
- `inplace::part_opening` probes `ID3D12Device13` once per process; without it every placement
  is refused as `HostUnavailable` and copies are made as before.

`inplace::place_fallback` is the policy: exactly where `card_admission`/`window_admission`
refused a device-local side, it tries page-pool view memory (`VICTORY_INPLACE_VIEW=1` windows,
`=2` title buffers) and then private memory (`VICTORY_INPLACE=3`). A placed copy makes no
staging buffer, no mirror, no card side, no hash twin and no send/fetch/compare/copy-back state; the
mirror remains the fallback for every refusal. Legacy `VICTORY_INPLACE=1`/`=2` keep their old
"place anywhere openable" meaning and renderer port 1 keeps `VICTORY_PORT_CONSTANTS`; those are
not the migration policy and are unchanged.

## 7. Transfers and the synchronisation contract

For two-sided copies the contract is the copy machinery's: the CPU's mirror is refreshed before a
submission, shader writes are declared (`Shadow::gpu_writes`), what changed goes up before the
next submission, and what shaders wrote is found and copied back after the waits. For a directly
placed copy:

- shader writes are declared via `HostList::defer_gpu_write`, so the copy machinery's late waits
  order a CPU reader of those title bytes behind the flight that may write them;
- the title's own `VirtualFree`/decommit/release path (`watch::title_memory_freed`), its
  `VirtualProtect` (intercepted unconditionally in `xmem`) and `XMemFreeDefault`'s raw
  `VirtualFree` for 32-bit allocations let placed copies go before the kernel call;
- a mapping change lets go of every placed copy over the range through the exact placed-copy
  registry (`shadow::in_place_let_go`), and the section view stays mapped while a placed buffer
  holds it;
- the shortcut that predates this work stays: a host copy of the same bytes that a shader writes
  through a *different* copy is not told, because the card's writes are not seen by write watching.
  Placement does not widen it.

## 8. What this tree can and cannot establish

Local checks (`cargo check --workspace --all-targets --locked`, all features) and the software
adapter (WARP) tests in CI establish the mechanics: the API's heap class for the buffers made, the
placement data path both ways, the refcounted view's lifetime, the exact invalidation, the
declaration of placed writes, and the fallback policy. They do not establish:

- whether the target NVIDIA driver accepts `OpenExistingHeapFromAddress1` on private allocations
  and on section views, what it pins and at what working-set cost;
- physical residency, WDDM paging, and device-removal/TDR behaviour of the direct paths;
- how much of the real title's memory is openable (the in-place census, `VICTORY_INPLACE_PROBE=1`,
  has not been recorded on a run);
- the PCIe cost of GPU access to title memory in place against the copies it replaces.

Those need a run on the target hardware and driver; `docs/copy-bridges.md` section 9 states what
to measure and what would make a switch a default.

## 9. Checks

- `cargo check --workspace --all-targets --locked`: PASS (see `docs/copy-bridges.md` section 10
  for the verification record, including the CI full-test run and its baseline comparison).
- `cargo check --workspace --all-targets --all-features --locked`: the CI build check.
- `cargo test --workspace --locked`: the CI test run.
- `cargo clippy --workspace --all-targets --locked -- -D warnings`: the tree's own gate; its
  pre-existing failures are unchanged by this work (the same lints at `829188e`).

## Windows and the device-local budget, and the separation exceptions

Windows are copies of title memory outside any buffer object: vertex and index streams, constants
and everything else a draw reads from the title's own allocator. This note is about their
device-local budget, what is charged to it, and the exception switches that weaken the separation.

### 1. The budget

A window's device-local side is admitted by `shadow::window_admission`, before any buffer is
allocated:

- `window_card_most`: `VICTORY_CARD_WINDOWS_MB` if set; unset, a share of the card's budget from
  `default_window_card_mb` (none below an 8 GiB local budget, 9% of it capped at 1024 MiB up to
  12 GiB, 2560 MiB above that, 5120 MiB from 20 GiB);
- `window_line`: `window_card_percent(budget)` (`VICTORY_CARD_WINDOWS_PERCENT`, clamped 50..97;
  default 80/89/91 by card size) of the budget, less what the texture queue keeps free for card
  copies of title buffers and for render targets not yet made (`shadow::card_room_kept` +
  `resource::targets_room_kept`), capped at the texture queue's own line
  (`resource::room_line`), and never under four fifths of the budget (or the percent, if less);
- `resource::card_copy_fits`: the card's use plus this side must fit under its line;
- `WINDOW_CARD_BYTES`: the bytes of device-local window sides alive must stay under
  `window_card_most`.

A window gets no device-local side this frame when `card_late` is on and it has not been asked
for in two or more frames; that is a performance policy, not a refusal, and it does not put the
window on the direct path (the window stays a system-memory copy until the late policy decides).

### 2. What is charged to the budget

Only a device-local side is charged to `WINDOW_CARD_BYTES` and given back when the copy goes.
This was a defect fixed in this work: a window's second system-memory side (`VICTORY_WINDOWS_OWN`)
used to be charged to the same counter, so a system-memory fallback could consume the windows' VRAM
budget and refuse later windows their device-local side. A second side is system memory: it is
counted in the placement ledger (`residency::Fallback`), not against the device-local budget, and
`Shadow::drop` only gives back what a device-local side took (`Shadow::fallback` marks the
difference).

The by-address arenas (`shadow::by_address`, the title's memory addressed by raw shader
addresses) keep their own counter `ARENA_CARD_BYTES` and cap `arena_card_most`
(`VICTORY_MEMORY_CARD_MB`, 4096 MiB default). They are not charged to the windows' budget: this
tree already had that separation before this work (`take_under`/`ARENA_CARD_BYTES`), and it is
kept.

### 3. Exception matrix

| Switch | Default | What it weakens |
|---|---|---|
| `VICTORY_CARD_ALL` | off | every title buffer's copy gets a second system-memory side instead of a single side |
| `VICTORY_WINDOWS_OWN` | off | windows get a second system-memory side (and now correctly do not consume the window VRAM budget) |
| `VICTORY_WINDOWS_BAR_MB`, `VICTORY_SEND_BAR`, `VICTORY_WC_BAR` | off | CPU-mapped VRAM: the CPU writes GPU memory through the bus |
| `VICTORY_WC_NO_BACK`, `VICTORY_WC_NO_BACK_MIN_KB` | off | write-combined title memory whose shader writes are not copied back |
| `VICTORY_INPLACE` 1/2 | off | legacy in-place placement wherever the memory can be opened (not the migration policy) |
| `VICTORY_INPLACE` 3+ | off | the migration policy: place only the copies the policy refused a device-local side |
| `VICTORY_INPLACE_VIEW` 1/2 | off | place page-pool windows / title buffers over our own view of their section run |
| `VICTORY_INPLACE_MB` | 4096 | the most title bytes in place at once (opening pins pages) |
| `VICTORY_INPLACE_PROBE` | 0 | the openability probe and census (diagnostics) |
| `VICTORY_PORT_CONSTANTS` | off | renderer port 1: the title's 32-bit graphics heap in place |
| `VICTORY_MEMORY_REPORT` | unset | forces (`=1`) or silences (`=0`) the placement ledger line |

Every one of these is named at startup by `host::say_separation_switches`, with a warning for
the combinations the code documents as unsupported or as placement weakening, so a log states
which exceptions are in force. Nothing is enabled by default; with every switch unset the product
path behaves as at the base commit.

### 4. What the ledger shows for windows

With `VICTORY_MEMORY_REPORT=1` the placement line reports:
- the heap class of every host buffer made, including windows' shared CPU sides and any device-local
  side;
- copies whose GPU-visible side is system memory, alive and total, by reason: a window refused a
  card side by budget, cap or host; a window deliberately late; a window placed directly (not a
  copy at all, reported under the directly-backed counts instead);
- directly backed windows: alive, total, and the refused direct asks by reason.

### 5. What cannot be established here

The budget rules are static and were checked against the tree; WARP establishes the mechanics, not
the arithmetic. Not established without the target NVIDIA hardware:
- whether the card's budget and use the DXGI answer reports correspond to what the driver actually
  lets the process allocate and keep resident;
- the real cost of giving windows a device-local side on a card under memory pressure, and the PCIe
  cost of the windows that stay in system memory (directly placed or copied);
- whether opening a heap on a section run pins pages at a cost that changes the line, and how much
  of a real title's window memory is openable (the census).

### 6. Checks

The workspace check and the CI build/test runs cover the code; `docs/copy-bridges.md` section 10
holds the record. No default was changed: with every switch unset the windows' admission, budget,
line and second-side behaviour are those of the base tree, modulo the second-side accounting fix
described in section 2.
