## Causeway 2.14.0 - Layer v67

**Layer v67 brings the morning upstream fixes from VODKA, Mothercore, larpcity, Shiraz and act-mandy, plus the remaining bounded larp-more-better v0.8.1 pieces: full-detail reflections, tolerant bindings, an RR guide output ring and streaming memory pressure.** The launcher is 2.14.0. Your play folder, profiles, settings and saves stay as they are.

### Picture and Ray Reconstruction

- **Full-detail reflections (`LARP_FULL_REFLECTIONS`, off by default).** Traces ray-traced reflections on the full grid at every quality level, as the title's Ultra preset does, by rewriting the quality table at start. Costs some GPU time; set `1` to enable. Not compatible with Beer RR raw (`LARP_RR_RAW=1` with `LARP_RR_RAW_TITLE=beer`), which validates the stock table bytes and refuses to arm if the table was already rewritten: enable one or the other.
- **Texture sharpness and 16x anisotropic filtering.** The existing upscaler LOD bias switch is now exposed as `LARP_SAMPLER_UPSCALER_BIAS` (on by default; set `0` for softer old sampling), and `LARP_ANISOTROPY=16` raises anisotropic filtering. No duplicate default-on 16x setting was added.
- **RR guide decode output ring (`LARP_RR_DECODE_RING`, on by default).** Keeps one to three RR guide output sets sized by VRAM and render size; transient allocation misses fall back for the frame without latching RR broken. Set `0` for the old single set.
- **RR camera handedness A/B (`LARP_RR_CAMERA_RH`, off by default).** Opt-in algebraically equivalent right-handed camera splice for A/B testing.
- **DLSS jitter phases rounded up.** Quality uses 18 phases and Balanced 24 as NVIDIA lists them.
- **DLSS-G resources freed when turned off.** Turning frame generation off or switching generator releases Streamline's retained DLSS-G resources once; menus and loads keep them for fast return.
- **Effective frame generation suspends adaptive pacing and VSync holds** from the first requested frame, including menu pauses and 1x samples (`LARP_FRAME_PACING=0` restores old pacing).

### Loading, memory and stability

- **Streaming texture pressure (`LARP_VRAM_PRESSURE`, on by default).** Adapts streamed texture detail under sustained allocation refusals, over-target or over-budget use, with 150/300-frame hysteresis and 12 GiB+ in-reserve recovery. Set `0` to keep fixed texture detail.
- **Driver-cache settle after pipelines.** One idle pass takes the NVIDIA DXCache mapping out of the working set once every queued pipeline is made; `LARP_DRIVER_CACHE_TRIM=0` keeps it in. Repeat launches with a large mapped cache view also probe a second unmapped cache file when RAM headroom allows, and low-RAM starts keep pipeline clamps on workers.
- **FSR history reset after a skipped or failed dispatch.** The next recorded dispatch resets history so stale motion vectors do not smear.
- **DirectStorage memory-refused reads** (Windows errors 8, 14, 1450-1453, 1455) retry after cache release and bounded waits instead of failing the archive read.
- **Start without `MicrosoftGame.config`.** Falls back to the title's own id and 2048 MiB storage with one warning; existing ids are kept.
- **HDR display selection.** HDR range is read from the display that holds the game window across all adapters/outputs, and declining HDR writes an SDR range into the title's structure.
- **Shared xasync monitor snapshots** (perf only) and a null-handle guard in `XTaskQueueGetPort`.
- **Achievements token out-pointer** now receives the result pointer or null on failure.

### Input and launcher

- **Tolerant `bindings.ini` startup (`LARP_MNK_TOLERANT`, on by default).** One bad line no longer turns direct keyboard and mouse off; readable keys of an action list stay, `Enabled = 0` still keeps input off. Set `0` for the strict parser. Key aliases `MB4`, `MB5` and `BKSP` are accepted.
- **Raw mouse reclaim after overlays.** The opt-in raw-input thread parks for a live foreign owner and reclaims transient redirects after focus returns, including an overlay that unregisters the mouse while its window stays open.
- **Settings menu keeps inline comments** and indentation when changing a value.
- **Launcher preserves unreadable `launcher.json` bytes** as numbered `launcher.json.unreadable` backups before overwriting them.

### Unchanged

- No shader translator or title-data changes. Your profiles, saves, HDR, ultrawide, weather and custom settings are preserved. The layer is v67; the launcher is 2.14.0.

Keep your current play folder. The update preserves your profiles, settings and saves. See [all switches](https://github.com/Kam471/Causeway/blob/v2.14.0/docs/switches.md#layer-v67).

[Port notes](https://github.com/Kam471/Causeway/blob/v2.14.0/docs/port-notes.md) - [Switches](https://github.com/Kam471/Causeway/blob/v2.14.0/docs/switches.md) - [Credits](https://github.com/Kam471/Causeway/blob/v2.14.0/CREDITS.md)
