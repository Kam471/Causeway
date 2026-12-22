/* what a switch does for you, in plain words: measured speed and lag, how risky it is, and why the
 * daily setup has it on or off. the numbers are from the rig's runs on this pc (rtx 5070 ti); a switch
 * with no entry gets what the daily script's own comment says, read by impactFromNote, and explain
 * always gives an answer (a "not measured" one when the comment has no numbers). never put a number
 * here that no run measured. */

import { layerNotes } from './layer-notes.ts'

export type Risk = 'safe' | 'watch' | 'risky'
/** good: green, meh: yellow, bad: red */
export type Grade = 'good' | 'meh' | 'bad'

export interface Impact {
  /** measured speed effect, short: "+16% fps", "no change", "not measured" */
  fps?: string
  /** measured input lag effect, short */
  lag?: string
  risk: Risk
  /** why the daily setup has it the way it is */
  why: string
  /** speed tag: faster or helps / no change, small cost or not measured / clearly slower or crashes */
  speed: Grade
  /** picture tag: same or better / slight change / visibly worse */
  picture: Grade
  /** the picture tag's short text: "same", "a touch softer" */
  pictureText: string
  /** one plain sentence for a player */
  simple: string
  /** 2 to 5 sentences: what it changes, where it came from, the numbers, the risk, why on or off */
  detail: string
}

export const RISK_TEXT: Record<Risk, string> = {
  safe: 'Safe',
  watch: 'Watch for glitches',
  risky: 'Can crash or break',
}

const SAME = { picture: 'good', pictureText: 'same' } as const

/** the six cpu switches turned off on 12-10 after the same a/b */
const cpuOff = (what: string, who: string): Impact => ({
  fps: 'no change',
  risk: 'watch',
  why: 'Off: no gain and more long frames in tests.',
  speed: 'bad',
  ...SAME,
  simple: `A CPU tweak that did not make the game faster here and caused a few hitches.`,
  detail: `It ${what}, on the CPU side, so the picture does not change. From ${who}. A/b on 12-10 with 3 runs each: no FPS gain, and 3 long frames with it on vs 0 off. Off by default for that reason; remove the # to try it.`,
})

export const IMPACT: Record<string, Impact> = {
  ...layerNotes,
  LARP_SL_FRESH_OPTIONS: {
    fps: 'not measured', risk: 'safe', why: 'Avoids treating a failed change as a success.', speed: 'meh', ...SAME,
    simple: 'Try again if Streamline got stuck at one frame after a pause.',
    detail: 'When another window takes focus, Streamline may refuse a pause. On return Causeway resends the requested state instead of assuming the old choice is still active. This helps one known failure path. It cannot create missing VRAM.',
  },
  LARP_PRESSURE_RELIEF: {
    fps: 'not measured', risk: 'safe', why: 'Only acts at or above the Windows budget.', speed: 'meh', ...SAME,
    simple: 'Give back unused graphics memory sooner when the Windows budget runs out.',
    detail: 'At the current budget limit, allow texture drops and release unused ray tracing pages. If this makes surfaces reload too often in a busy area, turn it off to restore the usual hold time.',
  },
  LARP_DESCRIPTOR_FAST: {
    fps: 'not measured', risk: 'safe', why: 'Cuts allocation work in the common case.', speed: 'meh', ...SAME,
    simple: 'Reuse texture lookups and keep small batches of graphics work together.',
    detail: 'Small descriptor copies fit in an inline buffer. Larger batches use the existing allocation path. Turn this off to compare the older path if a texture looks wrong.',
  },
  LARP_BUFFER_GUARD: {
    fps: 'not measured', risk: 'safe', why: 'Keeps the copy budget accurate.', speed: 'meh', ...SAME,
    simple: 'Avoid queuing repeated or stale buffer copies.',
    detail: 'Preparation can run ahead of the draw. Causeway skips stale requests and counts each pending buffer once. A draw that actually needs the data can still request it.',
  },
  LARP_WARM: {
    fps: 'not measured', risk: 'watch', why: 'Auto adapts to the history available.', speed: 'meh', ...SAME,
    simple: 'Prepare pipelines from previous runs, or choose how much to prepare.',
    detail: 'Auto uses requests and draws from recent play when there is enough history. It prepares the full list on a new setup. Try All if a new area stutters. Used only ignores extra draw history. Skip postpones creation until use.',
  },
  LARP_OVERLAY_FIT: {
    fps: 'not measured', risk: 'safe', why: 'Useful on remote displays and after moving windows.', speed: 'meh', ...SAME,
    simple: 'Keep the meter readable and clicks aligned when your display changes.',
    detail: 'Paint F9 and F10 to match the shape of the window, even if the saved resolution is wider. The game render size stays the same. Off restores the previous overlay size.',
  },
  LARP_MENU_COAST: {
    fps: 'not measured', risk: 'safe', why: 'Makes the active value easier to spot.', speed: 'meh', ...SAME,
    simple: 'Use a darker F10 menu with larger text and a marker on the current value.',
    detail: 'Press F10 and choose Controls to set mouse and aim speed. Switch this off to get the earlier plum panel. Font size and transparency stay as you set them.',
  },
  LARP_F9_GUIDE: {
    fps: 'not measured', risk: 'safe', why: 'Makes frame pacing visible during play.', speed: 'meh', ...SAME,
    simple: 'See long frames, memory pressure and why generation fell back to 1×.',
    detail: 'Cycle the monitor with F9. Shift + F9 hides it and restores your last view. The p95 number shows the frame time that 95% of recent samples met or beat. Smaller is smoother.',
  },
  LARP_OVERLAY_DIRECT: {
    fps: 'not measured', risk: 'safe', why: 'Avoids extra copies on large displays.', speed: 'meh', ...SAME,
    simple: 'Reduce temporary memory use when the menu or frame meter changes.',
    detail: 'The layer sends the painted pixels to the overlay without making an extra color copy. If Windows needs the opaque fallback, the layer still makes the copy then.',
  },
  LARP_BUILTIN_BINDINGS: {
    fps: 'not measured', risk: 'safe', why: 'Only applies in keyboard mode.', speed: 'meh', ...SAME,
    simple: 'Use the built-in layout when you pick Mouse + keys.',
    detail: 'Settings for driving, flying and dragging the sticks work with this layout. Your own bindings file takes priority. Turn the layout off to use the standard controls file.',
  },
  LARP_LIVE_MOUSE: {
    fps: 'not measured', risk: 'safe', why: 'Keeps both multipliers at 100% until you change them.', speed: 'meh', ...SAME,
    simple: 'Change how quickly the camera moves or aims without restarting.',
    detail: 'In F10, choose Controls and adjust the two speeds separately. The aim multiplier applies on foot. Both read 100% at your original speeds and leave controller sticks alone.',
  },
  LARP_PROXY_REPORT: {
    fps: 'not measured', risk: 'safe', why: 'An informational check for mod troubleshooting.', speed: 'meh', ...SAME,
    simple: 'See which common game libraries stay in place during solo play.',
    detail: 'PC setup lists matching filenames without opening the libraries. A matching name alone cannot tell you which mod installed it or whether it is active. Hiding the list leaves the files alone.',
  },
  LARP_MENU: {
    fps: 'no change', risk: 'safe', why: 'On by default in the build.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'Press F10 to open quick settings with or without NativeSettings.',
    detail: 'Use the keyboard or controller to change settings while playing. Turn this off to leave F10 free for another overlay. The optional Causeway tab in the pause menu stays available.',
  },
  LARP_SETTINGS_REREAD: {
    fps: 'no change', risk: 'safe', why: 'On by default in the build.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'Changes made in the game settings screen are kept when the layer saves.',
    detail: 'Settings changed in the game screen are not overwritten. From kit 7b (larp-duelsense, rdtg NativeSettings with VISE), on the rig build. On by default; a "0" line turns it off. Type-checked, not yet tried on the PC.',
  },
  LARP_VISE: {
    fps: 'not measured', risk: 'watch', why: 'On by default in the build.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'Loads the VISE plugin host that the in-game Causeway tab needs.',
    detail: 'Loads VISE from bin\\vise when its files are there. From kit 7b (larp-duelsense, rdtg NativeSettings with VISE), on the rig build. On by default; a "0" line turns it off. Type-checked, not yet tried on the PC.',
  },
  LARP_VISE_WAIT_ATTACH: {
    fps: 'not measured', risk: 'watch', why: 'On by default in the build.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'Waits for VISE to finish setting up (up to 15 seconds) before the game starts, so nothing races it.',
    detail: 'Holds the title start until VISE leaves its waiting state, polling every 25 ms for at most 15 s; VISE 0.3.2 already exports vise_core_get_status with the same 40-byte ABI, and a core without the export is skipped. From VIctory-xmem 2ef0455b (Tim-van-Oudheusden, GPL-3.0), adapted. On by default; a "0" line restores the old immediate start. Not measured on this PC.',
  },
  LARP_VISE_STATUS_DEFAULT: {
    fps: 'no change', risk: 'safe', why: 'On by default in the build.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'Keeps VISE\'s diagnostic status box and stuck centre cursor hidden at startup.',
    detail: 'Defaults VISE_STATUS_TOGGLE_VK to 0, but only when it is unset, so VISE 0.6.0\'s bundled menu starts with its diagnostic box hidden while its Insert menu still works. Set VISE_STATUS_TOGGLE_VK yourself (for example HOME) to choose your own key. From VIctory-xmem f89a5870 (Tim-van-Oudheusden, GPL-3.0), adapted. On by default; a "0" line leaves the variable unset, as before. Not measured on this PC.',
  },
  LARP_NS_XML: {
    fps: 'no change', risk: 'safe', why: 'On by default in the build.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'Adds a Causeway tab to the game settings screen, in place of the F10 overlay.',
    detail: 'A Causeway tab in the game settings screen. From kit 7b (larp-duelsense, rdtg NativeSettings with VISE), on the rig build. On by default; a "0" line turns it off. Type-checked, not yet tried on the PC.',
  },
  LARP_DS_HID_RETRY: {
    fps: 'no change', risk: 'safe', why: 'On by default in the build.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'If the DualSense misses a rumble stop or trigger release, it is sent again.',
    detail: 'Resends a missed rumble stop or trigger release. From kit 7b (larp-duelsense, rdtg NativeSettings with VISE), on the rig build. On by default; a "0" line turns it off. Type-checked, not yet tried on the PC.',
  },
  LARP_DS_PLAYER_LED: {
    fps: 'no change', risk: 'safe', why: 'On by default in the build.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'Lights the DualSense player light while it is connected.',
    detail: 'Lights the centre player light while connected. From kit 7b (larp-duelsense, rdtg NativeSettings with VISE), on the rig build. On by default; a "0" line turns it off. Type-checked, not yet tried on the PC.',
  },
  LARP_PAD_HAPTICS_REARM: {
    fps: 'not measured', risk: 'safe', why: 'On by default: reconnecting a DualSense rearms audio haptics instead of leaving capture stuck, and frames from before a suspend are dropped.',
    speed: 'meh', ...SAME,
    simple: 'Reconnecting your DualSense brings haptics back.',
    detail: 'From larpcity PR #6861 by ExzoTikStyle (GPL-3.0-or-later), adapted: pad haptics mode changes, pad connections, player-thread exit and shutdown are serialized on one latch, capture carries a generation so a mixer frame captured before a suspend-and-resume is dropped instead of landing in the new session, a duplicate connection keeps queued samples, and a dead player thread releases its latch (even on panic) so a reconnect can start it again; shutdown never respawns it. Default on in the layer; a "0" line restores the old behaviour. Unit-tested; not measured live yet, no shader-cache impact.',
  },
  LARP_BVH_GUARD: {
    fps: 'no change', risk: 'safe', why: 'On: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'Stops a possible crash while ray tracing gets set up.',
    detail: 'Ray tracing setup cannot call a missing function. From upstream kit 3 (larpcity), ab-1228. On by default in the build; a "0" line restores the old behaviour. Ported and type-checked, not measured on hardware yet.',
  },
  LARP_BVH_INDEX_GUARD: {
    fps: 'not measured', risk: 'safe', why: 'On by default: a drawable with no packed indices and no index buffer reads as zero indices instead of dereferencing a null address.',
    speed: 'meh', ...SAME,
    simple: 'Stops a rare crash when ray-traced geometry has no index buffer.',
    detail: 'From larpcity PR #6856 by ExzoTikStyle (GPL-3.0-or-later), adapted: the BVH geometry hook counts indices through a helper that returns 0 when neither packed triangle indices nor a plain index buffer exist, instead of reading index metadata at a null address plus 8. Packed indices still win over a plain index buffer when both exist. Default on in the layer; a "0" or "off" line restores the old unguarded read. Unit-tested; not measured live yet, no shader-cache impact.',
  },
  LARP_RT_DECODE_BOUNDS: {
    fps: 'no change expected', risk: 'safe', why: 'On: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'Keeps a ray tracing step from reading past its data.',
    detail: 'Ray tracing index decode stays in its buffer. From upstream kit 3 (larpcity), ab-1228. On by default in the build; a "0" line restores the old behaviour. Ported and type-checked, not measured on hardware yet.',
  },
  LARP_DSP_AVX2: {
    fps: 'not measured', risk: 'safe', why: 'On: the reverb convolution and its FFT run with AVX2/FMA where the CPU has them, scalar otherwise.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'The reverb math runs faster on CPUs with AVX2; the sound is the same.',
    detail: 'From VODKA pull request 2866, adapted to the interleaved convolver here: AVX2+FMA FFT butterflies and a 4-partition blocked multiply-accumulate over 8-bin blocks, with silent partitions and silent blocks skipped. On by default in the build; a "0" line restores the old scalar convolution and FFT exactly, and CPUs without AVX2/FMA keep the scalar shape. Unit tested against the scalar shape; not measured live yet, no shader cache impact.',
  },
  LARP_RT_TABLE_RELEASE: {
    fps: 'not measured', risk: 'safe', why: 'On: a stale ray tracing table is let go between builds instead of lingering.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'Old ray tracing tables are freed between builds instead of lingering.',
    detail: 'From VODKA pull request 2892, adapted to the single-table cache here: once a sweep has seen a generation become obsolete, the next sweep hands the old table to host retirement outside the lock, so its ranges and spans can be freed while no new top level is built; recordings and standing top levels keep their own references. On by default in the build; a "0" line restores the old keep until the next build behaviour. Unit tested; not measured live yet, no shader cache impact.',
  },
  LARP_SAFECOPY_NT: {
    fps: 'not measured', risk: 'safe', why: 'On in the layer, but AVX2 copies are off in the daily script, so it only runs when those are on too.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'Large uploads stop pushing hot data out of the processor cache.',
    detail: 'From VODKA pull request 2869 (skuza-oss/vodka, GPL-3.0-or-later), adapted: reads of 4096 bytes or more into our own upload memory use AVX2 non-temporal streaming stores with prefetch and a fence, and the vectored fault handler recovers exactly as the plain copy does. It sits under LARP_VODKA_AVX2_COPY, which the daily script ships off after measuring no gain for the AVX2 group, so turning only this on changes nothing. On by default in the layer; a "0" line restores the plain AVX2 stores. Runtime only in the warm manifest; no shader cache impact. Not measured here.',
  },
  LARP_IDLE_KEY_POLL: {
    fps: 'not measured', risk: 'watch', why: 'On: when the keyboard is idle (playing on a pad) almost every key scan is skipped.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'The game stops asking about every key when no key was touched.',
    detail: 'From VODKA pull request 2871 (skuza-oss/vodka, GPL-3.0-or-later), adapted: the keyboard scan runs only when GetLastInputInfo shows new key or mouse input past a 32 ms settle, a held key, a focus change, a window key or focus message, or a 1 second safety rescan; a failed last-input query always scans. On by default in the layer; a "0" line restores the old scan every poll over the full key range exactly. Runtime only in the warm manifest input group; no shader cache impact. Not measured here.',
  },
  LARP_WATCH_LOCKFREE: {
    fps: 'not measured', risk: 'watch', why: 'On: a read that cannot overlap a mapping change takes no lock at all.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'Checking title memory while a copy runs no longer queues on one lock.',
    detail: 'From VODKA pull request 2867 (skuza-oss/vodka, GPL-3.0-or-later), adapted behind this switch: while no mapping change is active, a no-wait title-memory read registers in a 64-slot lock-free counter table (a Dekker SeqCst handshake with the change side) and drops without the spans mutex; a change still waits for every fast reader, and readers take the old mutex path whenever a change is active or waiting. Default on in the layer; a "0" line restores the old locked registration and drop exactly. Unit-tested (switch parse, fast-path exclusion, concurrent readers against remappers); not measured live yet, no shader-cache impact (runtime-only in the warm manifest).',
  },
  LARP_RT_UPDATE_REVALIDATE: {
    fps: 'not measured', risk: 'safe', why: 'On: a fix from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'Rechecks a ray tracing update before it writes, so a changed source is rebuilt safely.',
    detail: 'From larpcity PR #6887 by ExzoTikStyle (GPL-3.0-or-later), adapted to Causeway ray tracing builds: an update source is revalidated when the build is recorded, and a fallback full build reacquires a larger reserved span within the range the title gave it. On by default; a "0" or "off" line restores the old reserved-size behaviour. Unit-tested; not measured live yet, no shader-cache impact.',
  },
  LARP_ALIAS_REVALIDATE: {
    fps: 'not measured', risk: 'safe', why: 'On: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'fixes a glitch',
    simple: 'Fixes textures that sometimes look wrong.',
    detail: 'Rebuilds stale texture view plans. From upstream kit 3 (larpcity), ab-1228. On by default in the build; a "0" line restores the old behaviour. Ported and type-checked, not measured on hardware yet.',
  },
  LARP_HEAP_RETRY: {
    fps: 'not measured', risk: 'safe', why: 'On: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'After the card runs out of memory for a moment, the game gets it back.',
    detail: 'After a low memory moment, heaps return a second later. From upstream kit 3 (larpcity), ab-1228. On by default in the build; a "0" line restores the old behaviour. Ported and type-checked, not measured on hardware yet.',
  },
  LARP_CRASH_PAGE_SAFE: {
    fps: 'no change', risk: 'safe', why: 'On: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'Makes the old AMD instruction fix itself crash proof.',
    detail: 'The AMD instruction handler cannot read past a page. From upstream kit 3 (larpcity), ab-1228. On by default in the build; a "0" line restores the old behaviour. Ported and type-checked, not measured on hardware yet.',
  },
  LARP_MIPS_UNLOCKED_READ: {
    fps: 'not measured yet', risk: 'watch', why: 'On: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'Texture copies stop blocking each other. May cut hitches.',
    detail: 'Texture reads skip a global lock while copying. From upstream kit 3 (larpcity), ab-1228. On by default in the build; a "0" line restores the old behaviour. Ported and type-checked, not measured on hardware yet.',
  },
  LARP_SUBRENDER_TLS_CACHE: {
    fps: 'not measured yet', risk: 'watch', why: 'On: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'Each drawing thread keeps its own cache, so they wait less.',
    detail: 'A lock-free cache on each recording thread. From upstream kit 3 (larpcity), ab-1228. On by default in the build; a "0" line restores the old behaviour. Ported and type-checked, not measured on hardware yet.',
  },
  LARP_SUBRENDER_STRICT: {
    fps: 'no change', risk: 'safe', why: 'Startup ordering only; the success path installs the same hooks.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'A failed recording-thread patch now stops startup cleanly instead of running half-patched.',
    detail: 'All viewport allocation and sized-free patches land before the viewport copy hooks, the callback state is published only after the final thread-count patch succeeds, and a partial install is returned as an error so pad release and normal startup cleanup run. From larpcity pull request 6860 (ExzoTikStyle), GPL-3.0-or-later, adapted behind a switch. On by default in the build; a "0" line (or off) restores the old hook order, early publication and swallowed failure. Ported and unit-tested, not measured on hardware yet.',
  },
  LARP_FILL_BATCH: {
    fps: 'not measured yet', risk: 'watch', why: 'On: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'Fewer locks when a batch of GPU work is finished.',
    detail: 'Fewer locks when a command list closes. From upstream kit 3 (larpcity), ab-1228. On by default in the build; a "0" line restores the old behaviour. Ported and type-checked, not measured on hardware yet.',
  },
  LARP_WARM_MANIFEST_INPUTS: {
    fps: 'faster starts', risk: 'safe', why: 'On: a fix or small saving from upstream.',
    speed: 'good', picture: 'good', pictureText: 'same',
    simple: 'Changing input settings no longer throws away the fast start list.',
    detail: 'Warm starts survive input setting changes. From upstream kit 3 (larpcity), ab-1228. On by default in the build; a "0" line restores the old behaviour. Ported and type-checked, not measured on hardware yet.',
  },
  LARP_THICK_SLABS: {
    fps: 'not measured', risk: 'watch', why: 'On: a fix or small saving from upstream.',
    speed: 'meh', picture: 'meh', pictureText: 'clouds and fog may change',
    simple: 'Lays out cloud and fog volumes correctly. Check that clouds and fog look right.',
    detail: 'Correct layout for clouds and fog volumes. From upstream kit 3 (larpcity), ab-1228. On by default in the build; a "0" line restores the old behaviour. Ported and type-checked, not measured on hardware yet.',
  },
  LARP_INT16_INLINE_F32: {
    fps: 'no change expected', risk: 'safe', why: 'On: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'fixes a glitch',
    simple: 'Fixes how some small numbers in shaders are read. Shaders rebuild once.',
    detail: 'Translator fix. Rebuilds the shader cache once. From upstream kit 3 (larpcity), ab-1228. On by default in the build; a "0" line restores the old behaviour. Ported and type-checked, not measured on hardware yet.',
  },
  LARP_READFIRSTLANE_ONE_SELECT: {
    fps: 'no change expected', risk: 'safe', why: 'On: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'fixes a glitch',
    simple: 'Fixes a shader step when no lanes are active. Shaders rebuild once.',
    detail: 'Translator fix. Rebuilds the shader cache once. From upstream kit 3 (larpcity), ab-1228. On by default in the build; a "0" line restores the old behaviour. Ported and type-checked, not measured on hardware yet.',
  },
  LARP_LANE_UNIFORM_IMPLICIT: {
    fps: 'no change expected', risk: 'safe', why: 'On: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'fixes a glitch',
    simple: 'Fixes how the translator tracks shared values. Shaders rebuild once.',
    detail: 'Translator fix. Rebuilds the shader cache once. From upstream kit 3 (larpcity), ab-1228. On by default in the build; a "0" line restores the old behaviour. Ported and type-checked, not measured on hardware yet.',
  },
  LARP_DPP_ROW_MASK_CONSOLE: {
    fps: 'no change expected', risk: 'safe', why: 'On: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'fixes a glitch',
    simple: 'Fixes a lane shuffle step in shaders. Shaders rebuild once.',
    detail: 'Translator fix. Rebuilds the shader cache once. From upstream kit 3 (larpcity), ab-1228. On by default in the build; a "0" line restores the old behaviour. Ported and type-checked, not measured on hardware yet.',
  },
  LARP_DECODE_FIXES: {
    fps: 'no change expected', risk: 'safe', why: 'On: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'fixes a glitch',
    simple: 'Fixes two rare shader decode cases. Shaders rebuild once.',
    detail: 'Translator fix. Rebuilds the shader cache once. From upstream kit 3 (larpcity), ab-1228. On by default in the build; a "0" line restores the old behaviour. Ported and type-checked, not measured on hardware yet.',
  },
  LARP_INLINE_F64_BITS: {
    fps: 'no change expected', risk: 'safe', why: 'On: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'fixes a glitch',
    simple: 'Fixes how some large numbers in shaders are read. Shaders rebuild once.',
    detail: 'Translator fix. Rebuilds the shader cache once. From upstream kit 3 (larpcity), ab-1228. On by default in the build; a "0" line restores the old behaviour. Ported and type-checked, not measured on hardware yet.',
  },
  LARP_PAIRS_FIXES: {
    fps: 'no change expected', risk: 'safe', why: 'On: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'fixes a glitch',
    simple: 'Fixes a lane pair step in shaders. Shaders rebuild once.',
    detail: 'Translator fix. Rebuilds the shader cache once. From upstream kit 3 (larpcity), ab-1228. On by default in the build; a "0" line restores the old behaviour. Ported and type-checked, not measured on hardware yet.',
  },
  LARP_LANE_PAIRS_NVIDIA: {
    fps: 'not measured', risk: 'safe', why: 'On: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'fixes a glitch',
    simple: 'Fixes the tiled shadow filter on NVIDIA. Needs the local fix list.',
    detail: 'Fixes tiled shadows on NVIDIA. Needs the hash list. From upstream kit 3 (larpcity), ab-1228. On by default in the build; a "0" line restores the old behaviour. Ported and type-checked, not measured on hardware yet.',
  },
  LARP_WIDEN_BARRIER_REFUSE: {
    fps: 'no change expected', risk: 'safe', why: 'On: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'Avoids a pattern that can hang the graphics card.',
    detail: 'Avoids a GPU hang pattern around barriers. From upstream kit 3 (larpcity), ab-1228. On by default in the build; a "0" line restores the old behaviour. Ported and type-checked, not measured on hardware yet.',
  },
  LARP_OPT_CANON_CMP: {
    fps: 'not measured', risk: 'safe', why: 'On: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'Shaders do a little less work. Shaders rebuild once.',
    detail: 'The optimizer merges equal comparisons. From upstream kit 3 (larpcity), ab-1228. On by default in the build; a "0" line restores the old behaviour. Ported and type-checked, not measured on hardware yet.',
  },
  LARP_SAVE_COPY_SPACE: {
    fps: 'no change', risk: 'safe', why: 'On: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'A save checks there is room first, so it never gets half written.',
    detail: 'Saves check free space first. From upstream kit 3 (larpcity), ab-1228. On by default in the build; a "0" line restores the old behaviour. Ported and type-checked, not measured on hardware yet.',
  },
  LARP_SAVE_BLOB_SIZE: {
    fps: 'no change', risk: 'safe', why: 'On: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'Refuses a broken save size instead of writing it.',
    detail: 'Refuses absurd save sizes. From upstream kit 3 (larpcity), ab-1228. On by default in the build; a "0" line restores the old behaviour. Ported and type-checked, not measured on hardware yet.',
  },
  LARP_XGAMESAVE_READ_LENGTH: {
    fps: 'not measured', risk: 'safe', why: 'On by default: a save blob that changes length during a read is rejected instead of handed back torn.',
    speed: 'meh', ...SAME,
    simple: 'A save that changes size while it is read is refused, not half-read.',
    detail: 'From larpcity PR #6905 by ExzoTikStyle (GPL-3.0-or-later), adapted: the blob read takes the length from the opened handle, reserves that plus one probe byte fallibly, reads at most one byte past it, and refuses any read whose actual length differs (truncated or grown) before caller buffers are touched. Healthy unchanged blobs read byte-identically. Default on in the layer; a "0" line restores the old unbounded read. Unit-tested; not measured live yet, no shader-cache impact.',
  },
  LARP_XMA_DECODE_FIX: {
    fps: 'not measured', risk: 'safe', why: 'On by default: the XMA quantisation step reads its last extension chunk at the exact bit boundary, and a cut-off step is refused instead of corrupting the channel step.',
    speed: 'meh', ...SAME,
    simple: 'Sound steps decode at the right volume on boundary frames.',
    detail: 'From larpcity PR #6906 by ExzoTikStyle (GPL-3.0-or-later), adapted: the 5-bit extension loop now reads a chunk ending exactly at the frame end, requires a terminating chunk, and uses checked/saturating arithmetic for the step and the dequantisation exponent. Healthy streams decode identically. Default on in the layer; a "0" line restores the old loop exactly. Unit-tested; not measured live yet, no shader-cache impact.',
  },
  LARP_APU_RETAIN: {
    fps: 'not measured', risk: 'safe', why: 'On by default: APU streams and XMA sample buffers are kept across activations instead of freed and remade.',
    speed: 'meh', ...SAME,
    simple: 'Sound setups are reused instead of rebuilt every time.',
    detail: 'From larpcity PR #1955 by HolyRoses (GPL-3.0-or-later), adapted: inactive APU streams are kept in bounded per-channel buckets (boxed, reset on reuse) and XMA sample buffers in a context-count-bounded pool allocated lazily, and releasing the contexts drops the pool and the saved decoder carries. Default on in the layer; a "0" line restores fresh streams and buffers on every activation. Unit-tested; not measured live yet, no shader-cache impact.',
  },
  LARP_STORAGE_USAGE_ERR: {
    fps: 'no change', risk: 'safe', why: 'On: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'Storage checks report a real error instead of zero.',
    detail: 'Storage query fails honestly. From upstream kit 3 (larpcity), ab-1228. On by default in the build; a "0" line restores the old behaviour. Ported and type-checked, not measured on hardware yet.',
  },
  LARP_STORAGE_PROMPT_WRITABLE: {
    fps: 'no change', risk: 'safe', why: 'On: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'The game sees your real free disk space.',
    detail: 'Storage grant matches real free disk. From upstream kit 3 (larpcity), ab-1228. On by default in the build; a "0" line restores the old behaviour. Ported and type-checked, not measured on hardware yet.',
  },
  LARP_MANIFEST_SIZE_SAT: {
    fps: 'no change', risk: 'safe', why: 'On: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'Stops a huge number turning into a tiny storage quota.',
    detail: 'No tiny quota from a huge number. From upstream kit 3 (larpcity), ab-1228. On by default in the build; a "0" line restores the old behaviour. Ported and type-checked, not measured on hardware yet.',
  },
  LARP_XMEM_MAP_OVERFLOW: {
    fps: 'no change', risk: 'safe', why: 'On: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'Guards against a memory mapping crash.',
    detail: 'Crash hardening for memory maps. From upstream kit 3 (larpcity), ab-1228. On by default in the build; a "0" line restores the old behaviour. Ported and type-checked, not measured on hardware yet.',
  },
  LARP_XMEM_LATE_COMMIT: {
    fps: 'not measured', risk: 'watch', why: 'On by default: a late partial commit inside a 64 KiB placeholder reservation now replaces the placeholder gaps it spans instead of failing, leaving mapped views and already-committed pages in place.',
    speed: 'meh', ...SAME,
    simple: 'Committing part of a reserved memory range later works instead of failing.',
    detail: 'From larpcity PR #6901 by ExzoTikStyle (GPL-3.0-or-later), adapted to Causeway xmem: a fixed-address MEM_COMMIT inside a physical-page reservation walks the span, replaces placeholder gaps with write-watched private memory, recommits decommitted or reprotected private spans, and commits mapped views last (alias-pool views stay reserved), rolling replacements back to placeholders on failure and preserving the allocation error across logging. It applies only to commit-only requests: a fixed reserve+commit or an explicit placeholder replace keeps the host collision semantics, and a failed late commit also restores decommitted spans and changed protections before retrying. Mixed and unaligned ranges are not published to the GPU committed-heap classifier. Default on in the layer; a "0" line restores the plain host-call behaviour exactly. Unit tests cover the walk (partial commit beside mapped pages, overlaps, decommits, foreign reuse, alias-pool views, error preservation); not measured live yet, no shader-cache impact.',
  },
  LARP_WINE_XMEM: {
    fps: 'not measured', risk: 'watch', why: 'Wine can report one protected region as if it were the whole allocation.',
    speed: 'meh', ...SAME,
    simple: 'Helps Wine commit reserved memory after remapping or protection changes.',
    detail: 'Checks the ends of write-watched allocations and remembers adjacent placeholders after replacement. Enabled under Wine with Late memory commit. Native Windows is unchanged. Switch off to compare the previous memory checks.',
  },
  LARP_D3DMETAL: {
    fps: 'not measured', risk: 'watch', why: 'Some Wine drivers accept unsupported views and then abort inside Metal.',
    speed: 'meh', picture: 'meh', pictureText: 'may lose detail',
    simple: 'Avoids some graphics crashes on a Mac using Wine with D3DMetal.',
    detail: 'Enable only with D3DMetal. Skips unsupported texture aliases and XR bias textures. Avoids unsafe native RGB32 writes. Some detail can disappear. Identifies translated shaders separately for the driver cache, uses mapped counters and leaves depth bounds disabled. Has no effect on native Windows.',
  },
  LARP_ROSETTA_ZERO: {
    fps: 'not measured', risk: 'watch', why: 'An unsupported AMD instruction usually triggers an exception.',
    speed: 'meh', ...SAME,
    simple: 'Prepare common memory clearing loops before starting under Apple Wine.',
    detail: 'Recognizes complete CLZERO loops, aligns each 64-byte line and uses ordinary stores. A single instruction keeps the exception path. Turn off to handle loops when they first run.',
  },
  LARP_ROSETTA_CLWB: {
    fps: 'not measured', risk: 'watch', why: 'Rosetta can fault on every visit to an unsupported CLWB instruction.',
    speed: 'meh', ...SAME,
    simple: 'Avoid exceptions when the guest writes back a range of cache lines.',
    detail: 'This only changes recognized CLWB loops on the virtual Apple CPU under Wine. It preserves the pointer and comparison flags. Turn it off to use the previous exception handler.',
  },
  LARP_ROSETTA_WIDE: {
    fps: 'not measured', risk: 'watch', why: 'Changes how other threads can observe 32-byte writes and may slow loading.',
    speed: 'meh', ...SAME,
    simple: 'Try this after a Rosetta write error or a freeze during loading.',
    detail: 'On the Apple virtual CPU under Wine, split recognized unaligned 256-bit vector stores into two 128-bit writes, preserving CPU flags across both. Leave off if loading works.',
  },
  LARP_WINE_PCM: {
    fps: 'not measured', risk: 'watch', why: 'Spatial effects and dynamic objects are unavailable on the stereo path.',
    speed: 'meh', ...SAME,
    simple: 'Try stereo when Wine can play ordinary audio but its spatial stream fails.',
    detail: 'Only under Wine. Static speaker channels mix to shared stereo at 48 kHz. This can add latency and changes the speaker mix. Turn off to use the normal spatial stream.',
  },
  LARP_APPLE_RUMBLE: {
    fps: 'not measured', risk: 'watch', why: 'Vibration is optional. Some controllers have a single haptic channel or none.',
    speed: 'meh', ...SAME,
    simple: 'Allow short pulses on the Mac controller handles during Play.',
    detail: 'Requires Apple gamepads in the Mac launcher. Uses Core Haptics for supported pads. No adaptive triggers. Disabled by default and independent of Wine and Windows gamepads.',
  },
  LARP_APPLE_PADS: {
    fps: 'not measured', risk: 'watch', why: 'Native gamepads replace the Wine input source for this session.',
    speed: 'meh', ...SAME,
    simple: 'Use a controller recognized by macOS when Wine misses it.',
    detail: 'Enable this in the Mac launcher under Wine. Supports up to four extended gamepads. The launcher sends input over a private pipe during Play. Keyboard input stays active. Vibration is a separate option. No gyro. Off by default.',
  },
  LARP_ROSETTA_FOCUS: {
    fps: 'not measured', risk: 'watch', why: 'The Wine controller can keep sending input after switching apps.',
    speed: 'meh', ...SAME,
    simple: 'Release held controls while using another Mac app.',
    detail: 'Only on Rosetta under Wine. After switching back, release held keys and controller buttons once to use them again.',
  },
  LARP_ROSETTA_KEYS: {
    fps: 'not measured', risk: 'watch', why: 'Function keys can control the display or media on a Mac.',
    speed: 'meh', ...SAME,
    simple: 'Use left Option with the number row in the Wine window.',
    detail: 'Left Option with 2 toggles the cursor, 9 cycles the panel and 0 opens settings. Ignore gameplay mouse input while the cursor is free. Only affects Rosetta.',
  },
  LARP_ROSETTA_SCROLL: {
    fps: 'not measured', risk: 'watch', why: 'Treating every small movement as a full step can repeat a button press.',
    speed: 'meh', ...SAME,
    simple: 'Count full wheel notches in Automatic and Mouse + keys.',
    detail: 'On Rosetta, collect 120 wheel units per press and hold for 70 ms. Keep a 40 ms gap. Drop queued input when capture ends or motion reverses. PC layout and menu scrolling already use their own counters.',
  },
  LARP_APPLE_PRESSURE: {
    fps: 'not measured', risk: 'watch', why: 'Recreating caches when memory is tight may add work.',
    speed: 'meh', ...SAME,
    simple: 'Let the Mac signal low memory even below the budget shown by Wine.',
    detail: 'With the Mac launcher only. A warning reduces spare heaps and idle ray tracing pages. A critical alert allows requested texture drops if pressure relief is enabled. No hard cap or game quality change is imposed.',
  },
  LARP_APPLE_BUDGET: {
    fps: 'not measured', risk: 'watch', why: 'The shared memory preset can miss graphics allocations if Wine reports no budget.',
    speed: 'meh', ...SAME,
    simple: 'Count the graphics heaps Causeway owns when using the Mac memory preset.',
    detail: 'Use the higher of tracked graphics allocations and local usage. The Mac preset also avoids forcing a streaming budget below the normal minimum. The Windows launcher has no Mac preset.',
  },
  LARP_CROSSOVER_BOTTLE: {
    fps: 'not measured', risk: 'watch', why: 'A Wine wrapper can select a different default bottle.',
    speed: 'meh', ...SAME,
    simple: 'Use the existing CrossOver bottle chosen in the Mac launcher.',
    detail: 'The Mac launcher checks the bottle and passes its name to the standard CrossOver wrapper. Turn off only for custom wrappers that honor WINEPREFIX. No effect on Windows.',
  },
  LARP_APPLE_BACKUP: {
    fps: 'not measured', risk: 'watch', why: 'Making copies takes disk space and can delay launch.',
    speed: 'meh', ...SAME,
    simple: 'Keep a copy of each changed Mac save folder before playing.',
    detail: 'The Mac launcher verifies existing copies, saves changed folders and stops before starting Wine on a backup error. Copies stay until removed in Finder. No effect on Windows.',
  },
  LARP_APPLE_HOME: {
    fps: 'not measured', risk: 'watch', why: 'Changes the Mac launcher only.',
    speed: 'meh', ...SAME,
    simple: 'Use the same artwork, colors and Play controls on both systems.',
    detail: 'Set LARP_APPLE_HOME=0 before starting the Mac app to restore the original system layout. The game and Windows launcher keep their current settings.',
  },
  LARP_APPLE_PROFILES: {
    fps: 'not measured', risk: 'watch', why: 'Changing profiles can affect the next run.',
    speed: 'meh', ...SAME,
    simple: 'Keep several configurations and review the differences before applying one.',
    detail: 'Named profiles omit paths, the external upscaler choice and automatic backups. Set LARP_APPLE_PROFILES=0 before opening Causeway on Mac to hide this editor.',
  },
  LARP_APPLE_REVIEW: {
    fps: 'not measured', risk: 'watch', why: 'A stale setup can change the settings used by Wine.',
    speed: 'meh', ...SAME,
    simple: 'Stop before starting Wine when another window changed your setup.',
    detail: 'Protects Play, test and preparation commands from stale selections. Set LARP_APPLE_REVIEW=0 before opening the Mac launcher to use the current saved defaults.',
  },
  LARP_APPLE_HISTORY: {
    fps: 'not measured', risk: 'watch', why: 'Mac users can compare Wine settings and foreground frame samples after Play.',
    speed: 'meh', ...SAME,
    simple: 'Keep the last 20 Play summaries on this Mac.',
    detail: 'The Mac launcher records the Wine run time and selected graphics choices. The frame summary covers the final monitor window. Clear saved summaries in Play or turn this off to skip history.',
  },
  LARP_WINE_PCM_FOLLOW: {
    fps: 'not measured', risk: 'watch', why: 'Requires Stereo for spatial audio. Switching endpoints can interrupt playback briefly.',
    speed: 'meh', ...SAME,
    simple: 'Keep stereo playback going after switching headphones.',
    detail: 'Check the Wine default for the requested role and reopen a stalled or invalidated stereo stream. A specific device selection stays pinned.',
  },
  LARP_WINE_SPATIAL_WAIT: {
    fps: 'not measured', risk: 'watch', why: 'Helps test Wine outputs whose timer can run ahead of playback.',
    speed: 'meh', ...SAME,
    simple: 'The silent spatial check can wait for room in a busy Wine audio buffer.',
    detail: 'Each packet gets up to 250 ms after a full buffer. It still needs a fresh event. Playback and stereo mixing stay unchanged.',
  },
  LARP_WINE_SPATIAL_RETRY: {
    fps: 'not measured', risk: 'watch', why: 'Waiting for another event can add latency to the audio thread.',
    speed: 'meh', ...SAME,
    simple: 'Try for gaps when the Wine spatial test reports early events.',
    detail: 'On a full Wine buffer, wait up to 20 ms for one more event. Keeps the Wine object mixer. Off with Stereo for spatial audio. Stop or reset cancels the retry.',
  },
  LARP_WINE_PCM_BUFFER: {
    fps: 'not measured', risk: 'watch', why: 'Four extra packets can add about 21 ms of latency.',
    speed: 'meh', ...SAME,
    simple: 'Try with stereo mixing if audio crackles after a pause.',
    detail: 'With Wine stereo enabled, buffer up to four extra 256-frame packets and prime again if the queue empties. A partial refill can start after 45 ms. Turn off if sound lags.',
  },
  LARP_ROSETTA_AVX: {
    fps: 'not measured', risk: 'watch', why: 'Rosetta can run vector code without reporting ordinary x86 state support.',
    speed: 'meh', ...SAME,
    simple: 'Test the actual instructions when the Mac reports incomplete CPU state.',
    detail: 'With Wine on the Rosetta virtual CPU, try the advertised vector operations in a separate process. A failed calculation, crash, missing feature or timeout keeps the CPU check closed. Turn off for the standard x86 state check.',
  },
  LARP_CROSSARCH_DETECT: {
    fps: 'not measured', risk: 'watch', why: 'Wine can use a different translator even on an Apple CPU.',
    speed: 'meh', ...SAME,
    simple: 'Reserve Rosetta-specific fixes for a matching Wine process.',
    detail: 'Check the host reported by Wine and the loaded CrossArch client before using Rosetta vector checks, split stores, cache write-backs or geometry tiles. Older Wine builds can omit the host name. Turn off for the earlier CPU brand check.',
  },
  LARP_ROSETTA_STORES: {
    fps: 'not measured', risk: 'watch', why: 'Rosetta can stall when resuming a masked write across protected pages.',
    speed: 'meh', ...SAME,
    simple: 'Use simpler writes on tracked pages in Wine on Mac.',
    detail: 'Replaces supported masked stores and half conversions in the mapped image before starting. File contents stay unchanged. Turn off to compare the original instructions. No change on native Windows.',
  },
  LARP_WINE_TLS_UNLOAD: {
    fps: 'not measured', risk: 'watch', why: 'An incorrect slot on unload can stop the next worker before it starts.',
    speed: 'meh', ...SAME,
    simple: 'Preserve thread storage when Wine unloads a mapped executable.',
    detail: 'Returns the original static TLS index to Wine after the last callback and before the executable is released. Ordinary DLLs keep their own index.',
  },
  LARP_METAL_MESH_GUARD: {
    fps: 'not measured', risk: 'watch', why: 'Oversized mesh outputs can leave D3DMetal waiting indefinitely.',
    speed: 'meh', picture: 'meh', pictureText: 'may lose geometry',
    simple: 'Skip meshes that could stall the GPU on a Mac using D3DMetal.',
    detail: 'With the D3DMetal profile, estimate the final mesh output size including driver padding. Draws above 32 KiB may disappear. Disable only to test a driver with a different layout. Native Windows stays unchanged.',
  },
  LARP_METAL_MESH_LINK: {
    fps: 'not measured', risk: 'watch', why: 'Removing outputs requires the next stage to declare everything it reads.',
    speed: 'meh', picture: 'meh', pictureText: 'may recover geometry',
    simple: 'Keep more geometry visible while guarding against oversized meshes.',
    detail: 'With the D3DMetal mesh limit on, retry a rejected mesh using the actual pixel inputs. Keep system values, packed outputs and the original resource bindings. A retry can take extra time when a pipeline is created.',
  },
  LARP_METAL_MESH_REPLAY: {
    fps: 'not measured', risk: 'watch', why: 'Extra GPU work and memory traffic. Unsupported layouts still lose geometry.',
    speed: 'meh', picture: 'meh', pictureText: 'may recover geometry',
    simple: 'Recover mesh draws on drivers without native mesh support.',
    detail: 'In the D3DMetal profile, run triangle meshes in batches. The GPU stores their outputs in a temporary buffer, then reads the corners through a vertex shader. The original pixel stage stays in use.',
  },
  LARP_METAL_MESH_WEIGHTS: {
    fps: 'not measured', risk: 'watch', why: 'A mesh pixel shader can read triangle weights or individual corner data that the driver does not expose.',
    speed: 'meh', picture: 'meh', pictureText: 'may recover geometry',
    simple: 'Keep supported triangles when D3DMetal lacks pixel barycentrics.',
    detail: 'Compute mesh fallback sends the weights and corner values as extra pixel inputs. Programs that cannot fit or link safely are still skipped. Other draws keep their native inputs.',
  },
  LARP_METAL_TRIANGLE_WEIGHTS: {
    fps: 'not measured', risk: 'watch', why: 'Drivers without barycentric inputs can lose a triangle draw even with a valid vertex program.',
    speed: 'meh', picture: 'meh', pictureText: 'may recover geometry',
    simple: 'Keep supported vertex draws when pixel barycentrics are missing.',
    detail: 'A geometry stage forwards each triangle with its corner values and weights. This also works for shared indices. Other topologies keep their original paths.',
  },
  LARP_METAL_AUTO_RT: {
    fps: 'not measured', risk: 'watch', why: 'A D3DMetal driver may lack inline ray queries.',
    speed: 'meh', picture: 'meh', pictureText: 'may restore lighting',
    simple: 'Lets D3DMetal run ray walks in software if the driver lacks DXR 1.1.',
    detail: 'Keeps the original builder and translates its compute stages so the software ray tests can read the resulting nodes. Uses a separate shader cache key. It can be slower. Disable to restore the original DXR requirement.',
  },
  LARP_METAL_VIEW_FILLS: {
    fps: 'not measured', risk: 'watch', why: 'Waiting for large view heaps can briefly delay submissions.',
    speed: 'meh', picture: 'meh', pictureText: 'may avoid missing textures',
    simple: 'Avoid missing texture data while D3DMetal fills a descriptor heap.',
    detail: 'Keep native command submission separate from shader-visible view heap creation and bulk null copies. Other queues can still submit together.',
  },
  LARP_METAL_RGB32: {
    fps: 'not measured', risk: 'watch', why: 'The driver can step through triples as pairs or fail when creating a writable view.',
    speed: 'meh', picture: 'meh', pictureText: 'may recover geometry',
    simple: 'Preserve all three values in each RGB32 element.',
    detail: 'Use aligned raw views and translate typed reads, writes and sizes on D3DMetal. Switching this rebuilds the Metal shader cache.',
  },
  LARP_METAL_QUEUE_RECOVERY: {
    fps: 'not measured', risk: 'watch', why: 'Some D3DMetal versions still complete fences when the GPU stops accepting work.',
    speed: 'meh', picture: 'meh', pictureText: 'may restore a frozen picture',
    simple: 'Try to recover a frozen picture if the driver stops executing work.',
    detail: 'On D3DMetal, check a small copy between frames and retry a miss. Replace the affected queue only after another failed copy and a successful check on the new queue. Lost work cannot be replayed.',
  },
  LARP_METAL_SHADER_INDEX: {
    fps: 'not measured', risk: 'watch', why: 'A second copy of every saved shader can leave less memory for a game.',
    speed: 'meh', ...SAME,
    simple: 'Keep the saved shader list small in memory.',
    detail: 'On D3DMetal, scan the catalog and read a saved shader when a pipeline needs it. Checking every requested record can take longer on slow storage. The cache format stays the same.',
  },
  LARP_METAL_PIPELINE_LIBRARY: {
    fps: 'not measured', risk: 'watch', why: 'Drivers vary in how they save and reload pipelines.',
    speed: 'meh', ...SAME,
    simple: 'Run D3D12 frame before Play to check library support.',
    detail: 'Try this when the driver returns empty caches. The first run can take longer and use more disk space. Turn it off to use your previous pipeline folder again.',
  },
  LARP_METAL_SPLIT_UNKNOWN: {
    fps: 'not measured', risk: 'watch', why: 'An indirect dispatch can ask for more than 65,535 groups along one axis.',
    speed: 'meh', picture: 'meh', pictureText: 'may restore missing tiles',
    simple: 'Cover the last tiles of a wide render pass.',
    detail: 'D3DMetal can split an unclassified one-dimensional dispatch when its shader accepts a group offset. Known small dispatches keep the direct path. Extra GPU commands can cost time.',
  },
  LARP_METAL_TILES: {
    fps: 'not measured', risk: 'watch', why: 'Some drivers mishandle tile remapping and can hang.',
    speed: 'meh', ...SAME,
    simple: 'Try only after a successful baseline on D3DMetal.',
    detail: 'On Rosetta with D3DMetal, test tier 2 remapping, copies and zero reads before mapping large geometry buffers on demand. Driver issues can still cause hangs. Ray tracing keeps its existing buffers.',
  },
  LARP_METAL_LOCK_RECOVERY: {
    fps: 'not measured', risk: 'watch', why: 'An interrupted update can leave an image lock held across later frames.',
    speed: 'meh', picture: 'meh', pictureText: 'may restore image updates',
    simple: 'Release abandoned image locks after both GPU queues finish.',
    detail: 'Requires D3DMetal, queue recovery and 64-bit image emulation. After lost work or dropped updates, verify a fresh copy on both queues before clearing abandoned locks. Recovery can pause a frame.',
  },
  LARP_METAL_VOLUME_READS: {
    fps: 'not measured', risk: 'watch', why: 'Some D3DMetal drivers can return stale texels if a read shares a submission with its writer.',
    speed: 'meh', picture: 'meh', pictureText: 'may fix texture reads',
    simple: 'Starts a separate submission for 3D textures changing from writable to readable.',
    detail: 'Keeps the original list order and waits. Splitting native queue calls can add CPU overhead. Other Wine profiles and native Windows keep the original batches.',
  },
  LARP_METAL_UAV_SIZE: {
    fps: 'not measured', risk: 'watch', why: 'D3DMetal can report zero width and height for writable textures.',
    speed: 'meh', picture: 'meh', pictureText: 'may fix missing detail',
    simple: 'Ask for sizes at the level selected by each writable texture view.',
    detail: 'This sets an explicit mip operand for writable texture queries on D3DMetal. Toggling it switches shader caches. Windows and other Wine profiles keep their existing shaders.',
  },
  LARP_METAL_SAMPLE_OFFSETS: {
    fps: 'not measured', risk: 'watch', why: 'An unsupported texture instruction can leave a shader untranslated.',
    speed: 'meh', picture: 'meh', pictureText: 'may recover texture samples',
    simple: 'Read a neighboring texel at the selected mip level.',
    detail: 'Keep the offset separate from the bias, comparison and gradients. D3DMetal uses a new shader cache on first use. Other graphics profiles keep their translations.',
  },
  LARP_METAL_GRADIENTS: {
    fps: 'not measured', risk: 'watch', why: 'A misread texture gradient can select the wrong level of detail.',
    speed: 'meh', picture: 'meh', pictureText: 'can restore texture detail',
    simple: 'Read full and half precision texture gradients in the correct order.',
    detail: 'Use G16 to choose gradient precision and A16 for coordinates, even when a sample has an offset or minimum level. Only D3DMetal needs a new shader cache.',
  },
  LARP_METAL_GATHER: {
    fps: 'not measured', risk: 'watch', why: 'A gather reading the neighbouring texel can cull against the wrong depth.',
    speed: 'meh', picture: 'meh', pictureText: 'can fix shadow and occlusion edges',
    simple: 'Compute the exact gather texel footprint with the hardware rounding.',
    detail: 'Use a 32-bit exact product and 1/512 texel rounding instead of f32 subtraction on D3DMetal gathers at a level. Windows keeps its existing lowering. Only D3DMetal needs a new shader cache.',
  },
  LARP_METAL_PRESENT_MAX: {
    fps: 'not measured', risk: 'watch', why: 'A smaller final image can make text and fine details softer.',
    speed: 'meh', picture: 'meh', pictureText: 'can reduce detail',
    simple: 'Try a smaller swap chain when the Mac runs low on memory.',
    detail: 'D3DMetal keeps the aspect ratio. The game renders at its chosen resolution. A smaller final image can require an extra draw. The limit pauses during frame generation and Frame Warp.',
  },
  LARP_METAL_LIGHT_COPY: {
    fps: 'not measured', risk: 'watch', why: 'The extra texture and copies can increase memory use and frame time.',
    speed: 'meh', picture: 'meh', pictureText: 'may restore light colors',
    simple: 'Try if the packed light copy succeeds and the cast fails.',
    detail: 'Force the existing R32 to RGB9E5 copy path for placed views on D3DMetal. Off uses a direct view when supported. Leave it off when both tests pass.',
  },
  LARP_METAL_ATOMIC_LOCKS: {
    fps: 'not measured', risk: 'watch', why: 'A driver can report support for 64-bit image atomics and still drop the writes.',
    speed: 'meh', picture: 'meh', pictureText: 'may restore missing layers',
    simple: 'Use 32-bit locks to update both halves of a texel.',
    detail: 'D3DMetal only. This uses a separate shader cache. Contention can slow a draw. At the retry limit an update is dropped and the log reports the count.',
  },
  LARP_METAL_LOCK_BALLOT: {
    fps: 'not measured', risk: 'watch', why: 'WinMac reported a stalled retry loop on an M1 Max with a shorter GPU vote.',
    speed: 'meh', ...SAME,
    simple: 'Use the full wave mask for 64-bit image updates on D3DMetal.',
    detail: 'After releasing image locks, test all four mask words for work remaining. Only used by 64-bit image emulation. Switching rebuilds that D3DMetal shader cache.',
  },
  LARP_METAL_ATOMIC_UMAX: {
    fps: 'not measured', risk: 'watch', why: 'Busy pixels can share a lock attempt. Sparse groups do extra work.',
    speed: 'meh', ...SAME,
    simple: 'Group unsigned maxima when the old value is unused.',
    detail: 'Optional with 64-bit image updates and the full wave mask on D3DMetal. Each pair needs the same view and texel. Switching uses a separate D3DMetal shader cache.',
  },
  LARP_WINE_HLSL: {
    fps: 'not measured', risk: 'watch', why: 'Some built-in Wine compilers lack shader functions used by the layer.',
    speed: 'meh', ...SAME,
    simple: 'Helps Wine compile the screen, overlay and compute passes.',
    detail: 'Uses explicit root signatures for the overlay and guide pass. If tiled sharpening cannot compile, each thread samples its own pixels. A serial fallback bounds indirect draws if the regular pipeline fails. Both fallbacks can cost more. Uses compatible ray preparation shaders for buffer copies and instance lookups. Native Windows keeps its original path.',
  },
  LARP_DRIVER_CACHE_TRIM: {
    fps: 'not measured', risk: 'watch', why: 'The NVIDIA cache walk is unnecessary with D3DMetal.',
    speed: 'meh', ...SAME,
    simple: 'Choose how often the layer checks for mapped NVIDIA cache files.',
    detail: 'Automatic uses 60 seconds on Windows. Wine leaves the cache alone because asking it to evict unlocked pages can have no effect. Set 60 to restore the previous schedule or 0 to disable it.',
  },
  LARP_DSTORAGE_READ_RANGE: {
    fps: 'no change', risk: 'safe', why: 'On: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'A bad streaming read fails at once instead of grabbing 4 GB.',
    detail: 'A bad streaming read fails fast. From upstream kit 3 (larpcity), ab-1228. On by default in the build; a "0" line restores the old behaviour. Ported and type-checked, not measured on hardware yet.',
  },
  LARP_DSTORAGE_STAGING_CLAMP: {
    fps: 'no change', risk: 'safe', why: 'On: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'A wrong streaming buffer setting is corrected.',
    detail: 'A bad staging size setting clamps. From upstream kit 3 (larpcity), ab-1228. On by default in the build; a "0" line restores the old behaviour. Ported and type-checked, not measured on hardware yet.',
  },
  LARP_BUFFER_EXTENT: {
    fps: 'no change', risk: 'safe', why: 'On: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'Refuses buffer sizes that would overflow.',
    detail: 'Overflowing buffer sizes refused. From upstream kit 3 (larpcity), ab-1228. On by default in the build; a "0" line restores the old behaviour. Ported and type-checked, not measured on hardware yet.',
  },
  LARP_IMAGE_TMP_UNIQUE: {
    fps: 'no change', risk: 'safe', why: 'On: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'Starting twice can no longer break the cached game files.',
    detail: 'Two launches cannot corrupt the cached image. From upstream kit 3 (larpcity), ab-1228. On by default in the build; a "0" line restores the old behaviour. Ported and type-checked, not measured on hardware yet.',
  },
  LARP_MOUSE_PACKET_ATOMIC: {
    fps: 'no change', risk: 'safe', why: 'On: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'Diagonal mouse moves feel smoother.',
    detail: 'Diagonal mouse moves stay in one frame. From upstream kit 3 (larpcity), ab-1228. On by default in the build; a "0" line restores the old behaviour. Ported and type-checked, not measured on hardware yet.',
  },
  LARP_PS_SLOT_KEEP: {
    fps: 'no change', risk: 'safe', why: 'On: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'Your DualSense keeps working when another pad disconnects.',
    detail: 'Keeps the slot and rumble when another pad drops. From upstream kit 3 (larpcity), ab-1228. On by default in the build; a "0" line restores the old behaviour. Ported and type-checked, not measured on hardware yet.',
  },
  LARP_XG_TILING_NULL: {
    fps: 'no change', risk: 'safe', why: 'On: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'Guards against a crash in a texture layout query.',
    detail: 'Crash hardening for a tiling query. From upstream kit 3 (larpcity), ab-1228. On by default in the build; a "0" line restores the old behaviour. Ported and type-checked, not measured on hardware yet.',
  },
  LARP_CARD_WAIT_BOUNDED: {
    fps: 'no change expected', risk: 'safe', why: 'On: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'If the graphics card drops out, the game closes with a message instead of freezing.',
    detail: 'A lost GPU ends the game with a message, no hang. From upstream kit 2 (larpcity, Vodka, somerandomgame), ab-1227. On by default in the build; a "0" line restores the old behaviour. Ported and type-checked, not measured on hardware yet.',
  },
  LARP_BARRIER_HOLD: {
    fps: 'no change expected', risk: 'safe', why: 'On: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'Fixes a crash when the game frees a texture that is still in use.',
    detail: 'Fixes a crash when a texture is freed too early. From upstream kit 2 (larpcity, Vodka, somerandomgame), ab-1227. On by default in the build; a "0" line restores the old behaviour. Ported and type-checked, not measured on hardware yet.',
  },
  LARP_RESOLVE_VALIDATE: {
    fps: 'no change expected', risk: 'safe', why: 'On: a resolve that does not fit is skipped instead of sent to the card unchecked.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'Stops a mismatched texture resolve from reaching the card unchecked.',
    detail: 'From larpcity PR #6862 by ExzoTikStyle (GPL-3.0-or-later), adapted: an MSAA resolve is sent whole only when both sides are Texture2D, the source is multisampled and the destination single-sampled, the base sizes and depths match and the selected mip sizes match; otherwise it is clipped to the smaller selected mip, and a mismatched or out-of-range resolve is skipped (counted, warned once) before any list use. On by default in the build; a "0" line (or off) restores the old unchecked resolve. Ported and unit-tested, not measured on hardware yet.',
  },
  LARP_FINALS_FAST: {
    fps: 'not measured', risk: 'safe', why: 'On: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'Does the per-frame memory upkeep with less CPU work.',
    detail: 'Cheaper per-frame memory bookkeeping. From upstream kit 2 (larpcity, Vodka, somerandomgame), ab-1227. On by default in the build; a "0" line restores the old behaviour. Ported and type-checked, not measured on hardware yet.',
  },
  LARP_RT_COUNTS_VRAM: {
    fps: 'not measured', risk: 'safe', why: 'On: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'Keeps ray tracing counters on the graphics card instead of going back and forth.',
    detail: 'Ray tracing counters live in video memory. From upstream kit 2 (larpcity, Vodka, somerandomgame), ab-1227. On by default in the build; a "0" line restores the old behaviour. Ported and type-checked, not measured on hardware yet.',
  },
  LARP_COMMIT_GUARD_RESUME: {
    fps: 'not measured', risk: 'safe', why: 'On: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'Pipeline caching starts again after the PC runs low on memory.',
    detail: 'Caching resumes after a low memory moment. From upstream kit 2 (larpcity, Vodka, somerandomgame), ab-1227. On by default in the build; a "0" line restores the old behaviour. Ported and type-checked, not measured on hardware yet.',
  },
  LARP_COMMIT_LIMIT_SURVIVE: {
    fps: 'not measured', risk: 'safe', why: 'On: survives a full Windows commit limit instead of dying unexplained.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'When Windows memory is full, the game retries, evicts streamed data and explains instead of crashing.',
    detail: 'Refused commits at the Windows commit limit (os error 1455) are retried after a yield, recorded for the crash report, and said once in full with the system commit figures and what to do; the streamed arena tells the title to evict so commit is freed, and the write-combined heap commits still-refused pages on touch. The crash report carries the last refusal, and the crash-dump thread stack is precommitted. From larpcity/larp PR #6784 (aptenstudio, GPL-3.0-or-later), adapted to this tree shapes. On by default; a "0" line restores the old behaviour exactly. Ported and unit-tested, not measured live yet, no shader-cache impact.',
  },
  LARP_COMMIT_LOAD_FAST: {
    fps: 'not measured', risk: 'safe', why: 'On: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'The world loads without a long black screen.',
    detail: 'Once the world-load keep cap is full, pipeline creations stop re-checking Windows commit headroom, and the headroom itself is read with a call that does not count every process and thread. From larpcity/larp PR #6845 (SergeAx, GPL-3.0-or-later). On by default in the build; a "0" line restores the old checks. Ported and type-checked, not measured on hardware yet.',
  },
  LARP_WORLD_PIPE_SERIAL: {
    fps: 'not measured', risk: 'safe', why: 'On: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'New-world shader builds cannot lose their saved place to a race.',
    detail: 'Reserving a place for a world-load pipeline and releasing it when a build finishes are done under one lock, re-checking the result, the world flag, the memory guard and the cap together, so two creations of one pipeline claim one place at most and a late mark is not dropped from a stale reading. A failed build or a release under low memory headroom returns its place. From larpcity/larp PR #6886 (ExzoTikStyle, GPL-3.0-or-later), adapted to this tree’s queue (its used-list gate and the #6845 commit reading are kept). On by default in the build; a "0" line restores the old reserve/release exactly. Ported and unit-tested, not measured on hardware yet, no shader-cache impact.',
  },
  LARP_SL_PICTURE_EXTENT: {
    fps: 'no change here', risk: 'safe', why: 'On: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'Frame generation leaves black bars alone. No change on your screen.',
    detail: 'Frame gen ignores black bars. From upstream kit 2 (larpcity, Vodka, somerandomgame), ab-1227. On by default in the build; a "0" line restores the old behaviour. Ported and type-checked, not measured on hardware yet.',
  },
  LARP_INDIRECT_SPLIT4: {
    fps: 'not measured', risk: 'safe', why: 'On: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'fixes a glitch',
    simple: 'Fixes patches of stale lighting when rendering above 2560x1440.',
    detail: 'Fixes stale lighting tiles above 1440p render. From upstream kit 2 (larpcity, Vodka, somerandomgame), ab-1227. On by default in the build; a "0" line restores the old behaviour. Ported and type-checked, not measured on hardware yet.',
  },
  LARP_COMPACT_EXPORTS: {
    fps: 'not measured', risk: 'safe', why: 'On: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'fixes a glitch',
    simple: 'Fixes faces turning dark and glossy in mirrors. The shader cache rebuilds once.',
    detail: 'Fixes dark glossy faces in mirrors. Rebuilds the shader cache. From upstream kit 2 (larpcity, Vodka, somerandomgame), ab-1227. On by default in the build; a "0" line restores the old behaviour. Ported and type-checked, not measured on hardware yet.',
  },
  LARP_BOUNDED_SCALAR_READS: {
    fps: 'not measured', risk: 'safe', why: 'On: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'fixes a glitch',
    simple: 'Fixes blurry makeup. Only works with the local fix list in bin\\by-hash.',
    detail: 'Fixes makeup blur. Needs the local hash list. From upstream kit 2 (larpcity, Vodka, somerandomgame), ab-1227. On by default in the build; a "0" line restores the old behaviour. Ported and type-checked, not measured on hardware yet.',
  },
  LARP_ROUNDED_POINT_SAMPLES: {
    fps: 'not measured', risk: 'safe', why: 'On: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'fixes a glitch',
    simple: 'Fixes dark squares in soft sun shadows on NVIDIA. Needs the local fix list.',
    detail: 'Fixes dark squares in sun shadows. Needs the hash list. From upstream kit 2 (larpcity, Vodka, somerandomgame), ab-1227. On by default in the build; a "0" line restores the old behaviour. Ported and type-checked, not measured on hardware yet.',
  },
  LARP_IDLE_LDS_LOCAL: {
    fps: 'not measured', risk: 'safe', why: 'On: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'fixes a glitch',
    simple: 'Fixes water and plane shot glitches. Needs the local fix list.',
    detail: 'Fixes water culling glitches. Needs the hash list. From upstream kit 2 (larpcity, Vodka, somerandomgame), ab-1227. On by default in the build; a "0" line restores the old behaviour. Ported and type-checked, not measured on hardware yet.',
  },
  LARP_STACKS_SAFE: {
    fps: 'no change', risk: 'safe', why: 'On: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'Makes the crash report tool itself crash proof.',
    detail: 'The crash dumper cannot crash itself. From upstream kit 2 (larpcity, Vodka, somerandomgame), ab-1227. On by default in the build; a "0" line restores the old behaviour. Ported and type-checked, not measured on hardware yet.',
  },
  LARP_DS_FULL_PRESS: {
    fps: 'no change', risk: 'safe', why: 'On: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'DualSense triggers count as fully pressed a bit earlier.',
    detail: 'DualSense triggers read full at 95% press, and a trigger held at its end stays full until let back below 80% so trigger resistance or vibration cannot make the throttle flicker. From upstream kit 2 (larpcity, Vodka, somerandomgame) and GimzzyLarp a70cd23/Palmline b7661fc, ab-1227. On by default in the build; a "0" line restores the old behaviour. Ported and type-checked, not measured on hardware yet.',
  },
  LARP_MENU_TAB_SOLID: {
    fps: 'no change', risk: 'safe', why: 'On: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'The selected tab in the F10 menu is easier to see.',
    detail: 'The selected F10 tab is painted solid. From upstream kit 2 (larpcity, Vodka, somerandomgame), ab-1227. On by default in the build; a "0" line restores the old behaviour. Ported and type-checked, not measured on hardware yet.',
  },
  LARP_F10_STICK_RELEASE: {
    fps: 'no change', risk: 'safe', why: 'On: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'Closing the F10 menu while holding a stick no longer eats your input.',
    detail: 'Closing F10 with a stick held keeps your input. From upstream kit 2 (larpcity, Vodka, somerandomgame), ab-1227. On by default in the build; a "0" line restores the old behaviour. Ported and type-checked, not measured on hardware yet.',
  },
  LARP_MENU_KEEP_SCROLL: {
    fps: 'no change', risk: 'safe', why: 'On: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'The F10 menu list no longer jumps when you move up.',
    detail: 'The F10 list stops jumping when you move up. From upstream kit 2 (larpcity, Vodka, somerandomgame), ab-1227. On by default in the build; a "0" line restores the old behaviour. Ported and type-checked, not measured on hardware yet.',
  },
  LARP_CAP_LIVE: {
    fps: 'no change', risk: 'safe', why: 'On: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'Changing the FPS cap in F10 works right away.',
    detail: 'An FPS cap changed in F10 applies at once. From upstream kit 2 (larpcity, Vodka, somerandomgame), ab-1227. On by default in the build; a "0" line restores the old behaviour. Ported and type-checked, not measured on hardware yet.',
  },
  LARP_FOLDER_UNQUOTE: {
    fps: 'no change', risk: 'safe', why: 'On: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'Folder settings work even when they have quotes.',
    detail: 'Folder settings with quotes work. From upstream kit 2 (larpcity, Vodka, somerandomgame), ab-1227. On by default in the build; a "0" line restores the old behaviour. Ported and type-checked, not measured on hardware yet.',
  },
  LARP_ZIPLOGS_CONTROLS: {
    fps: 'no change', risk: 'safe', why: 'On: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'The F6 log ZIP also packs your controls file.',
    detail: 'F6 log ZIP includes the controls file. From upstream kit 2 (larpcity, Vodka, somerandomgame), ab-1227. On by default in the build; a "0" line restores the old behaviour. Ported and type-checked, not measured on hardware yet.',
  },
  LARP_AGILITY_SCAN: {
    fps: 'no change', risk: 'safe', why: 'On: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'Fixes a rare case where the game refuses to start.',
    detail: 'Fixes D3D12 refusing to start. From upstream kit 2 (larpcity, Vodka, somerandomgame), ab-1227. On by default in the build; a "0" line restores the old behaviour. Ported and type-checked, not measured on hardware yet.',
  },
  LARP_LOG_WARN: {
    fps: 'no change', risk: 'safe', why: 'On: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'Warns you when the log setting is wrong.',
    detail: 'Warns about a bad log setting. From upstream kit 2 (larpcity, Vodka, somerandomgame), ab-1227. On by default in the build; a "0" line restores the old behaviour. Ported and type-checked, not measured on hardware yet.',
  },
  LARP_DSTORAGE_WORKERS_CHECK: {
    fps: 'no change', risk: 'safe', why: 'On: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'Stops a hang when texture streaming could not start.',
    detail: 'No hang when DirectStorage workers fail. From upstream kit 2 (larpcity, Vodka, somerandomgame), ab-1227. On by default in the build; a "0" line restores the old behaviour. Ported and type-checked, not measured on hardware yet.',
  },
  LARP_DSTORAGE_PRESSURE_RETRY: {
    fps: 'no change', risk: 'safe', why: 'On by default: only a failed streaming read changes: it frees queued decoded results and tries the rest of the read once more.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'A streaming read that hits a brief memory shortage is retried once instead of failing.',
    detail: 'A DirectStorage file read that fails with ERROR_NO_SYSTEM_RESOURCES (1450) drops the decoded-result store\'s queued entries (at most 256 MiB pending) once and resumes the unread rest once; a second failure or any other error is the old error. The same switch stops a transient store-header read error at startup from emptying the whole store. From vodka pull request 2619 (skuza-oss, GPL-3.0-or-later), adapted: Causeway has no in-memory inflate cache, so the store queue is what is shed. On by default; a "0" line restores the old single try and the old emptying. Not measured live yet, no shader-cache impact.',
  },
  LARP_DSTORAGE_GROUP_WRITES: {
    fps: 'no change', risk: 'safe', why: 'On by default: the same cache bytes land in fewer writes (one index write per group, data before index); a failed group publishes nothing.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'Streamed textures are written to the cache in batches, so driving hitches less while the cache grows.',
    detail: 'On by default (unset; read at launch; from VODKA pull request 2826, skuza-oss/vodka, GPL-3.0-or-later, adapted: Causeway has no upstream append_batch, so its writer drains the entries already queued, at most 32, and groups them): adjacent small records (payloads up to 64 KiB merged with their header) gather toward 256 KiB in one write, a larger payload writes directly after flushing through its header, and the index records go in one write after the data; entries publish only after both succeed, and a filed turn past the cache cap first publishes the pending group. The file format and cache identity are unchanged. 0 or off restores the old one-entry-at-a-time writer exactly. Upstream measured batch writes on another machine; not measured live here yet, no shader-cache impact.',
  },
  LARP_DSTORAGE_CLOSE_RELEASE: {
    fps: 'no change', risk: 'safe', why: 'On by default: closing a streaming file frees only its still-queued decoded cache blocks; open files and the saved cache are untouched.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'Closing a streaming file frees its queued decoded blocks at once, leaving room for files in use.',
    detail: 'On by default (unset; read at launch; from VODKA pull request 2967, fantastic-candy, skuza-oss/vodka, GPL-3.0-or-later, adapted: Causeway has no in-memory inflate cache, so the shed blocks are the decoded-result store\'s pending writer queue, at most 256 MiB): each file open carries a generation, entries queued by its reads are tagged with it, and when the last reference (queued reads hold their own) drops, just that generation\'s queued entries are removed and freed outside the queue lock, preserving the order of the survivors and everything already saved to the persistent store. 0 or off restores the old behaviour exactly (queued entries drain normally whenever the file closed). Not measured live here yet, no shader-cache impact (runtime-only in the warm manifest).',
  },
  LARP_MAP_DRAG_WIDE: {
    fps: 'no change', risk: 'safe', why: 'On: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'Fixes a glitch when dragging the map far.',
    detail: 'Fixes a map drag overflow. From upstream kit 2 (larpcity, Vodka, somerandomgame), ab-1227. On by default in the build; a "0" line restores the old behaviour. Ported and type-checked, not measured on hardware yet.',
  },
  LARP_MOUSE_CAMERA_STEADY: {
    fps: 'no change', risk: 'safe', why: 'On by default: a slow frame while the mouse keeps moving keeps its motion, and a look the game locks adds nothing.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'Steadier mouse look on slow frames, and no mouse turn while the game locks the look.',
    detail: 'From larpcity pull request 6923 (gamingwithhomie, GPL-3.0-or-later; the slow-frame, look-lock and raw-thread pieces from VODKA), adapted to Causeway mouselook.rs (this tree\'s Darner direct camera, no mousehook.rs): a gap up to 250 ms (350 ms with LARP_MOUSE_SWIPE) keeps its motion only while the mouse moved within the last 100 ms, instead of the old gap-only drop; when the game zeroes both look scales the direct camera adds nothing; and play.log gets a 5 s delivery line (asks, with motion, holes, dropped, largest step) while the mouse moves. Default on; a "0" line restores the old stale rule and zoom mapping exactly and logs nothing. Pure unit tests cover freshness, the lock and the delivery counts; not measured in game here yet, no shader-cache impact (runtime-only in the warm manifest).',
  },
  LARP_MOUSE_RAW_THREAD: {
    fps: 'not measured', risk: 'watch', why: 'Off by default: the game window reads the mouse as before until this is set.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'Reads the mouse on its own thread, so a frame cannot miss motion and the next get double.',
    detail: 'PR 6923\'s opt-in name (larpcity pull request 6923, gamingwithhomie, GPL-3.0-or-later; the thread and its ownership check from VODKA) for this tree\'s existing raw-input thread: LARP_MOUSE_RAW_THREAD=1 (or on/true/yes) starts the same thread as LARP_RAWINPUT_THREAD=1, which drains WM_INPUT on a message-only window registered with RIDEV_INPUTSINK instead of through the game window, whose messages the game takes once a frame. Once a second the thread checks it still holds the mouse; if another part of the process took it, the thread stops and the game window reads the mouse again. Off by default; unset restores the old game-window path exactly. Pure unit tests cover the names and the owner read; the thread itself is not measured in game here yet, no shader-cache impact (runtime-only in the warm manifest).',
  },
  LARP_MAP_DRAG_RELEASE: {
    fps: 'no change', risk: 'safe', why: 'On by default: a move whose wparam lacks a held button ends that drag, so a release outside the window no longer sticks.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'Lets go of a map drag when the button was let go outside the game window.',
    detail: 'From larpcity pull request 6921 (tasoby with s-shipkov, GPL-3.0-or-later), adapted to menumouse.rs (this tree has no mapmouse.rs): on a map move, a button whose MK bit is absent from wparam has its held state cleared before the drag is read, so a drag let go over the desktop past a windowed game stops panning at the first move back inside instead of following the cursor until the next click. Left and middle drags and the right button state are covered; the X buttons are untouched, as upstream. The poll-time pad clearing in this tree stays; this closes the moves between polls. Default on; a "0" line restores the old drag-until-button-up exactly. Pure unit tests cover the held and released cases; not measured in game here yet, no shader-cache impact.',
  },
  LARP_RAM_GUARD: {
    fps: 'not measured', risk: 'safe', why: 'On: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'Shader building pauses when the PC is low on memory, so it does not run out.',
    detail: 'Shader builds pause under 2 GB free RAM. From upstream kit 2 (larpcity, Vodka, somerandomgame), ab-1227. On by default in the build; a "0" line restores the old behaviour. Ported and type-checked, not measured on hardware yet.',
  },
  LARP_BULK_16G: {
    fps: 'not measured', risk: 'safe', why: 'On: on a PC with 16 GiB RAM or less, shader builds keep more workers going when memory is low.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'Shader workers keep building on a 16 GiB PC even when free RAM is low.',
    detail: 'On a PC with 16 GiB RAM or less, the low-memory pause for shader building starts later and ends sooner (half the usual thresholds), so the menu does not wait minutes for the startup shaders. From VODKA pull request 2915 (skuza-oss/vodka, GPL-3.0-or-later), adapted to this tree\'s separate commit and free-RAM pauses. On by default; a "0" line restores the old thresholds. Not measured in game here yet.',
  },
  LARP_WATCHDOG_FEED_IDLE: {
    fps: 'not measured', risk: 'safe', why: 'On by default: the watchdog is also fed while no frame begins, so a long hitch outside pipeline building does not end the run.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'A long hitch with nothing queued no longer trips the watchdog and ends the run.',
    detail: 'From VODKA pull request 2983 (skuza-oss/vodka, GPL-3.0-or-later): the thread that feeds the title watchdog twice a second also feeds it while the frame counter has not moved for about two seconds, covering stalls where the queue is empty and no thread waits, which previously ended the run when the watchdog fired at about 30 seconds. The stall still logs. On by default; a "0" line restores feeding only during pipeline waits. Not measured in game here yet.',
  },
  LARP_CARDMEM_ZERO_BUDGET: {
    fps: 'no change expected', risk: 'safe', why: 'On by default: a zero DXGI budget no longer reads as always over target, so heaps can grow and looks are not counted over.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'A driver or Wine reporting 0 MB of VRAM budget no longer blocks texture-heap growth or triggers memory pressure.',
    detail: 'From VODKA 19c68e65 (PR #2619 follow-up) / funk-larp 72572227 (skuza-oss/vodka, GPL-3.0-or-later): a zero DXGI budget (seen under Wine/Proton and some drivers early on) made target 0, so pressure read as always over target, may_grow refused growth (pop-in), and the tight-budget look could latch tight forever. With the guard on those figures count as no figures for pressure, room and growth (and stale cached pressure numbers clear); the account line reports no figures for a zero budget. On by default; a "0" line restores the old arithmetic. Not measured in game here yet.',
  },
  LARP_READBACK_UPLOAD_SNAPSHOT: {
    fps: 'no change', risk: 'safe', why: 'On by default: readback bytes and their published hash are taken as one seqlock snapshot; a landing between them is retried or resent at the next close.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'A CPU write landing during a readback upload can no longer send stale bytes to the card or leave the wrong hash behind.',
    detail: 'From funk-larp 6db1130d / DropItLikeItsHot 3cce94856 (GPL-3.0; adapted from DILIH via funk-larp, credit RicerBoy and contributors): an upload read title memory and published its hash in two unsynchronised steps, so a landing between them could send pre-landing bytes up and leave a hash the next close mistook for a CPU write. With the guard on the upload retries under the seq seqlock up to 8 times, then sends the last read and marks the object for resend at the next close. On by default; a "0" line restores the old single read and hash. Not measured live here; unit tests cover retry, exhaustion, unsettled resend and the seqlock.',
  },
  LARP_PAD_MIXER_GUARD: {
    fps: 'not measured', risk: 'watch', why: 'An inactive pad needs no new audio. A controller that is busy reading its buffer can skip one block without holding up game sound.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'Keep game audio moving when a DualSense is disconnected or busy.',
    detail: 'Checks less often for a wired audio endpoint while there is no wired connection. Reconnecting a pad requests a fresh check. Turn this off and restart to compare the earlier behavior if you notice gaps in controller vibration.',
  },
  LARP_DS_BT_HAPTICS: {
    fps: 'not measured', risk: 'watch', why: 'The existing DualSense output thread carries haptic effects over Bluetooth when the wired audio endpoint is unavailable.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'Feel more detailed vibration on a wireless DualSense. Turn this off if you prefer standard rumble.',
    detail: 'Experimental, adapted from Kradnah’s VODKA #3878. Enable Haptics and rumble, then restart the game. The wireless controller uses the same gain as the USB connection. Wired audio takes priority. If effects drop out, try USB or turn this switch off. Packet tests cover timing and handoff. Physical wireless feedback still needs a player check.',
  },
  LARP_DS_HAPTICS_FLAGS: {
    fps: 'no change', risk: 'safe', why: 'On by default: DualSense rumble-emulation/audio-haptics-off flags are set only while motors run or on release, so quiet reports keep USB audio haptics on.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'DualSense audio haptics keep working when rumble is idle instead of being switched off by trigger or light-bar reports.',
    detail: 'From larpcity/larp#3116 via funk-larp 50bc6834 (GPL-3.0-or-later): the DualSense flag byte set 0x03 (rumble emulation and audio haptics off) on every report. As SDL does, 0x03 is now set while a motor runs, in a release report, or when a nonzero motor request returns to zero; still-motor trigger and light-bar reports send 0x00, leaving the pad audio haptics on. DualShock 4 stays 0x01. On by default; a "0" line restores 0x03 on every DualSense report. Not tried on hardware here yet; unit tests cover still motors, running motors, stops, release and the rollback path.',
  },
  LARP_LIVE_STATE_REUSE: {
    fps: 'not measured', risk: 'safe', why: 'On by default: pipelines created live reuse the identical graphics states already held on that thread.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'Repeat pipeline states are shared instead of rebuilt during startup.',
    detail: 'From VODKA pull request 2946 (skuza-oss/vodka, GPL-3.0-or-later): live pipeline creation keeps the eight most recent identical graphics states per creation thread and hands out the shared one, comparing every decoded field. Recorded streams, shader selection, keys and disk formats are unchanged. On by default; a "0" line restores a fresh state per pipeline. Not measured in game here yet.',
  },
  LARP_PENDING_PIPELINE_BOX: {
    fps: 'not measured', risk: 'safe', why: 'On by default: pending pipeline records stay small until a pipeline is kept, saving memory under pressure.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'Skipped startup pipelines take far less memory while they wait.',
    detail: 'From VODKA pull request 2976 (skuza-oss/vodka, GPL-3.0-or-later): a pending pipeline record no longer reserves space for a full built pipeline; the built pipeline is stored separately only when a successful result is kept, and failures stay terminal as before. On by default; a "0" line restores the old publication. Not measured in game here yet.',
  },
  LARP_DSTORAGE_NORMAL: {
    fps: 'not measured yet', risk: 'watch', why: 'On: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'Texture streaming runs at normal priority. May change hitches while driving.',
    detail: 'Texture streaming at normal priority. From upstream kit 2 (larpcity, Vodka, somerandomgame), ab-1227. On by default in the build; a "0" line restores the old behaviour. Ported and type-checked, not measured on hardware yet.',
  },
  LARP_SYSTEM_SHADER_CACHE: {
    fps: 'not measured yet', risk: 'watch', why: 'On: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'Lets Windows keep its own second copy of the shaders. Measured the same FPS (34.8 vs 34.7). Off by default.',
    detail: 'Windows keeps no second shader copy. 1 keeps it. From upstream kit 2 (larpcity, Vodka, somerandomgame), ab-1227. On by default in the build; a "0" line restores the old behaviour. Ported and type-checked, not measured on hardware yet.',
  },
  LARP_ALIAS_OVERLAP_LIMIT: {
    fps: 'not measured', risk: 'safe', why: 'On: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'fixes a glitch',
    simple: 'Fixes coloured outlines at water edges. May use a bit more video memory.',
    detail: 'Fixes coloured outlines at water edges. From upstream kit 2 (larpcity, Vodka, somerandomgame), ab-1227. On by default in the build; a "0" line restores the old behaviour. Ported and type-checked, not measured on hardware yet.',
  },
  LARP_WARM_MANIFEST: {
    fps: 'faster second start', risk: 'safe', why: 'On: a fix or small saving from upstream.',
    speed: 'good', picture: 'good', pictureText: 'same',
    simple: 'Later starts skip pipelines already built, so they load faster.',
    detail: 'Warm starts skip pipelines already built. From upstream kit 2 (larpcity, Vodka, somerandomgame), ab-1227. On by default in the build; a "0" line restores the old behaviour. Ported and type-checked, not measured on hardware yet.',
  },
  LARP_RESOURCE_DESC1: {
    fps: 'no change', risk: 'safe', why: 'On: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'Fixes a small memory read bug.',
    detail: 'Fixes a too-long read in resource info. From upstream kit 2 (larpcity, Vodka, somerandomgame), ab-1227. On by default in the build; a "0" line restores the old behaviour. Ported and type-checked, not measured on hardware yet.',
  },
  LARP_HIDE_PIPELINE_BANNER: {
    fps: 'no change', risk: 'safe', why: 'Off: a matter of taste.',
    speed: 'meh', picture: 'good', pictureText: 'no banner',
    simple: 'Hides the banner that shows while shaders are being built.',
    detail: 'Hides the pipeline compile banner. From upstream kit 2, ab-1227. Off by default because the banner tells you why a first start is slow.',
  },
  LARP_BY_HASH_DIR: {
    risk: 'safe', why: 'Set: points at bin\\by-hash.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'The folder where three shader fixes find their lists.',
    detail: 'The makeup blur, soft shadow and water fixes only act on shaders listed in this folder. The lists stay on this PC, nothing is shipped.',
  },
  LARP_LAND_SPLIT: {
    fps: 'not worse', risk: 'safe', why: 'On: measured not slower.',
    speed: 'meh', ...SAME,
    simple: 'Draws the land in smaller pieces. Measured no slower here.',
    detail: 'Splits land drawing into smaller pieces. 12-10 runs: 37.5 and 36.8 base FPS vs 33.6 to 37.9 without, so not worse. On by default.',
  },
  LARP_SCOPED_COPY_BARRIER: {
    fps: 'not worse', risk: 'safe', why: 'On: measured not slower.',
    speed: 'meh', ...SAME,
    simple: 'Copies only wait for their own data instead of everything.',
    detail: 'A copy waits only on its own buffer, not a full GPU barrier. Measured with land split on 12-10: not worse. On by default.',
  },
  LARP_PATCH_INSERTQ: {
    fps: 'about the same', risk: 'safe', why: 'On: fixes a crash at no cost.',
    speed: 'good', ...SAME,
    simple: 'Fixes a crash from two old amd-only CPU instructions.',
    detail: 'Two places in the game use insertq, an old AMD instruction, and run it natively instead. 12-10: 31.6 vs 30.7 to 33.3 base FPS and no crash. On because it removes a crash.',
  },
  LARP_DS_LIGHTBAR_TITLE: {
    fps: 'no cost', risk: 'safe', why: 'On: free.',
    speed: 'good', ...SAME,
    simple: 'The DualSense light bar changes with the game.',
    detail: 'The light bar follows what the game asks for. Measured no FPS cost on 12-10. On by default.',
  },
  LARP_DS_RUMBLE_CURVE: {
    fps: 'no cost', risk: 'safe', why: 'On: free.',
    speed: 'good', ...SAME,
    simple: 'Rumble feels like on a PS5.',
    detail: 'Splits rumble over the two DualSense motors like a PS5 does. No FPS cost on 12-10. On by default.',
  },
  LARP_LATENCY_REPORT: {
    fps: 'unmeasured', risk: 'safe', why: 'Optional. Useful when tuning frame generation.',
    speed: 'meh', ...SAME,
    simple: 'Measure the time from the game tick to the end of GPU rendering.',
    detail: 'Reads NVIDIA Reflex timing every five seconds where available. F9 shows the latest median under PC. History averages eligible sample windows. Device and display delay are outside this measurement.',
  },
  LARP_BCPACK_AVX2: {
    fps: 'faster loading', risk: 'safe', why: 'On: same result, 3 clean runs.',
    speed: 'good', ...SAME,
    simple: 'Decodes textures faster with your CPU, same picture.',
    detail: 'Texture decoding uses AVX2. Output is byte identical. 12-10: 3 runs, no crash, picture clean. On by default.',
  },
  LARP_JOIN_WAKE: {
    fps: 'on: about -6% FPS', lag: 'on: 51 vs 48 ms', risk: 'watch', why: 'Off: slower here.',
    speed: 'bad', ...SAME,
    simple: 'A thread wake up tweak that made the game a bit slower here.',
    detail: 'Changes how waiting job threads wake. Crashed in ab-1224; fixed in ab-1225. 12-11: 31.6 on vs 33.6 off base FPS, 51 vs 48 ms lag. The build has it on, so the usual script turns it off with 0.',
  },
  LARP_FEED_DIRECT: {
    fps: 'about -17% FPS', risk: 'watch', why: 'Off: slower here.',
    speed: 'bad', ...SAME,
    simple: 'A feed shortcut that made the game slower here.',
    detail: '12-10: 31.5 and 31.7 vs 37.9 base FPS, slow frames 35 vs 28 ms, lock contention. Off.',
  },
  LARP_DRAW_FAST: {
    fps: 'no gain', risk: 'watch', why: 'Off: no gain, worse hitches.',
    speed: 'bad', ...SAME,
    simple: 'A draw shortcut that did not help and made hitches worse.',
    detail: '12-10: 30.2 base FPS, slow frames 33.9 vs 28.2 ms. Off.',
  },
  LARP_JOB_FUTEX: {
    fps: 'slower', risk: 'watch', why: 'Off: slower here.',
    speed: 'bad', ...SAME,
    simple: 'Another way for job threads to wait. Slower here.',
    detail: '12-10: 31.2 base FPS, slow frames 35.3 vs 28.2 ms, latency p95 57 ms. Off.',
  },
  LARP_REFLEX_LIMIT: {
    fps: 'no gain at 35 FPS', lag: '61 ms in that test', risk: 'safe', why: 'Leave off unless you want Reflex to handle the cap.',
    speed: 'meh', ...SAME,
    simple: 'Ask Reflex to limit the rendered frame rate.',
    detail: 'This follows the base frame cap unless you set a separate Reflex limit. An earlier test at 35 FPS saw 35 rendered FPS and 61 ms of reported latency. Check the frame graph before adopting a new cap.',
  },
  LARP_ASYNC_COMPUTE: {
    fps: 'no gain', risk: 'watch', why: 'Off: no gain.',
    speed: 'meh', ...SAME,
    simple: 'Runs some GPU work side by side. No gain here.',
    detail: 'With merged sends on 12-10: 30.4 and 33.5 vs 33.6 base FPS. Off.',
  },
  LARP_COALESCE_SENDS: {
    fps: 'no gain', risk: 'watch', why: 'Off: no gain.',
    speed: 'meh', ...SAME,
    simple: 'Sends GPU work in fewer batches. No gain here.',
    detail: 'Tested with async compute on 12-10: no FPS gain. Off.',
  },
  LARP_SUBMIT_FAST: {
    fps: 'not measured', risk: 'watch', why: 'Off: opt-in; not measured here.',
    speed: 'meh', ...SAME,
    simple: 'Does some submit-thread work with fewer locks and allocations. Off until tried here.',
    detail: 'From VODKA pull request 2882 (skuza-oss, GPL-3.0-or-later), adapted behind one switch: waiting-slot drains take fewer locks, the small/copy list pools release finished lists in order, small uploads are sent by reference with prefix tails, a list with no submission steps skips them, and texture and mip scratch is reused. Upstream measured a leaner submit thread on another PC; not measured here. Off by default; only a "1" line turns it on, and anything else is the old behaviour. Unit-tested; no shader-cache impact.',
  },
  LARP_OPT_FENCE_WAIT: {
    fps: '0: about -10% FPS', risk: 'safe', why: 'On: turning it off measured slower.',
    speed: 'good', ...SAME,
    simple: 'A smarter GPU wait. Turning it off made the game slower.',
    detail: 'On by default in the build. With 0 on 12-10: 32.9 vs 36.6 base FPS. Leave it on.',
  },
  LARP_WAIT_SPIN_US: {
    fps: '50: about -17% FPS', risk: 'watch', why: 'Off: spinning measured slower.',
    speed: 'bad', ...SAME,
    simple: 'Spins the CPU briefly while waiting. Slower here.',
    detail: 'With 50 µs on 12-10: 30.4 vs 36.6 base FPS. Off.',
  },
  LARP_SL_BUFFERS: {
    fps: '2 tested', risk: 'safe', why: '2 worked best in the original test. Try Auto if another GPU needs more room.',
    speed: 'good', ...SAME,
    simple: 'Buffers available for presenting pictures with Streamline, NGX or the layer alone.',
    detail: 'Set a whole number from 2 to 8. Auto gives Streamline 4 and other paths 2. The included script uses 2. The original test measured 35.3 vs 33.2 base FPS and 44 vs 49 ms with the earlier setting.',
  },
  LARP_CORES: {
    fps: 'no gain', risk: 'safe', why: 'Auto splits AMD CCDs; fast restores core binding. Free measured no gain.',
    speed: 'meh', ...SAME,
    simple: 'Choose which CPU cores run the game and the layer workers.',
    detail: 'Auto keeps the game on its preferred AMD L3 domain and runs layer workers on the other CCD; fast restores core binding, title passes the console masks through and free binds nothing. With free on 12-10: 37.8 vs 37.7 base FPS.',
  },
  LARP_SHADER_FAST: {
    fps: 'not measured', risk: 'watch', why: 'Off: rebuilds the shader cache.',
    speed: 'meh', picture: 'meh', pictureText: 'may change slightly',
    simple: 'Faster shader math. Needs a full shader rebuild, not measured yet.',
    detail: 'Turning it on re-translates the whole shader cache, so it was not measured on 12-10. Off.',
  },
  LARP_HOST_FLOAT: {
    fps: 'not measured', risk: 'watch', why: 'Off: rebuilds the shader cache.',
    speed: 'meh', picture: 'meh', pictureText: 'may change slightly',
    simple: 'PC style float math in shaders. Not measured yet.',
    detail: 'Turning it on re-translates the whole shader cache, so it was not measured on 12-10. Off.',
  },
  LARP_SUBMIT_AHEAD: {
    fps: 'not measured', risk: 'risky', why: 'On by default in ab-1226. Turn off first if it hangs.',
    speed: 'meh', ...SAME,
    simple: 'Sends GPU work from its own thread so the game waits less.',
    detail: 'GPU submission runs on its own thread (dilih 1.3). High risk: a hang or crash if wrong. Untested in play yet. If ab-1226 crashes or the picture breaks, turn this off first.',
  },
  LARP_VODKA_VBIB_DEDUP: {
    fps: 'not measured', risk: 'watch', why: 'On by default in ab-1226.',
    speed: 'meh', ...SAME,
    simple: 'Skips setting the same model data twice.',
    detail: 'Skips re-recording the same vertex and index buffers (Vodka). Medium risk, untested in play yet.',
  },
  LARP_VODKA_MIPS_WAVE: {
    fps: 'not measured', risk: 'watch', why: 'On by default in ab-1226.',
    speed: 'meh', ...SAME,
    simple: 'Uploads texture detail in batches.',
    detail: 'Batches the barriers around mip uploads (Vodka). Medium risk, untested in play yet.',
  },
  LARP_VODKA_SCRATCH_WORDS: {
    fps: 'not measured', risk: 'watch', why: 'On by default in ab-1226.',
    speed: 'meh', ...SAME,
    simple: 'Uses less scratch memory per draw.',
    detail: 'A smaller descriptor scratch area (Vodka). Medium risk, untested in play yet.',
  },
  LARP_BARRIER_MERGE: {
    fps: 'not measured', risk: 'watch', why: 'On by default in ab-1226.',
    speed: 'meh', picture: 'meh', pictureText: 'watch for glitches',
    simple: 'Merges duplicate GPU waits.',
    detail: 'Merges duplicate GPU barriers (OceanDrive). Picture bugs if wrong. Untested in play yet.',
  },
  LARP_CPU_WAVE1: {
    fps: 'not measured', risk: 'watch', why: 'On by default in ab-1226.',
    speed: 'meh', ...SAME,
    simple: 'A batch of small CPU savings from Vodka.',
    detail: 'Vodka CPU wave 1: shape tags and draw memo spans. Untested in play yet.',
  },
  LARP_REPLAY_DIRTY_FAST: {
    fps: 'not measured', risk: 'watch', why: 'On by default: dirty replay setters skip the full save/restore/TLS thunk.',
    speed: 'meh', ...SAME,
    simple: 'Dirty render-state setters on non-recording threads take a shorter hand-written path.',
    detail: 'From VODKA 24c529a (GPL-3.0-or-later): a setter that only marks every slot dirty is detoured to a small fast thunk that calls the original once, sets the added slots dirty bits and returns without the full replay thunk save/restore, depth and TLS work; recording threads still jump straight to the original. Raw asm covered by a unit test (register and stack arguments, return value, dirty bits, recording slot). Default on in the layer; a "0" or "off" line restores the old full thunk. Not measured on this PC, no shader-cache impact.',
  },
  LARP_DESC_SPIN_YIELD: {
    fps: 'not measured', risk: 'safe', why: 'On by default: a descriptor record read yields at 64 spins and sleeps after 128 instead of spinning 2048 times.',
    speed: 'meh', ...SAME,
    simple: 'Descriptor record reads give up spinning sooner so a busy writer thread is not starved.',
    detail: 'From VODKA 4d323f0 (GPL-3.0-or-later; its 2048-spin predecessor was larpcity/larp#1419): a record read that keeps losing the stripe retries up to 128 times, yields once at 64 and then sleeps 1 ms, instead of spinning 2048 times before sleeping. Keeps fast cache-miss retries while not burning an SMT sibling when a writer is preempted. Default on in the layer; a "0" or "off" line restores the 2048-spin budget. Not measured on this PC, no shader-cache impact.',
  },
  LARP_FENCE_LATCH: {
    fps: 'not measured', risk: 'safe', why: 'On by default: a fence wait that already reached its value stays reached if a deferred signal then rewinds the value (10 then 5).',
    speed: 'meh', ...SAME,
    simple: 'Stops a rare hang or hitch when a fence signal is published and rewound before the waiter runs.',
    detail: 'From larpcity PR #6859 by ExzoTikStyle (GPL-3.0-or-later), adapted: each pending fence wait (a blocking title-thread wait or a queue hold) registers its threshold before the layer settles deferred signals, so a 10-then-5 rewind cannot hide a threshold already reached. Current values, direct GPU writes and event handles behave as before; a wait behind queued work does not latch a signal from before it registered. Default on in the layer; a "0" or "off" line restores the old raw-value wait. Not measured on this PC yet, no shader-cache impact.',
  },
  LARP_STARTUP_EXEC_IN_PLACE: {
    fps: 'no change', risk: 'safe', why: 'On by default: uses about half the startup memory for the title executable, same patched bytes either way.',
    speed: 'meh', ...SAME,
    simple: 'Starts the game with less memory held back for the game file itself.',
    detail: 'From larpcity PR #6868 by ExzoTikStyle (GPL-3.0-or-later), adapted: the startup executable is patched in the same memory block it was read into, instead of keeping the original and the patched copy side by side (about 115 MB at startup). The patched image is identical; only the duplicate block goes away. Default on in the layer; a "0" or "off" line restores the old two-copy preparation. Not measured on this PC, no shader-cache impact.',
  },
  LARP_PIECES_UPLOAD_ACCOUNT: {
    fps: 'not measured', risk: 'safe', why: 'On by default: a submission deducts only the bytes it actually queued, and a cancelled upload wakes waiters at once instead of after a one-second timeout.',
    speed: 'meh', ...SAME,
    simple: 'Stops brief hitches when streamed buffer uploads are cancelled or race a submission.',
    detail: 'From larpcity PR #6855 by ExzoTikStyle (GPL-3.0-or-later), adapted to the local take() and copy queue: take deducts only queued copies from the upload-byte count (concurrent reservations still being prepared survive) and notifies after unlocking when copies were removed; a cancelled or stale upload deducts its reservation and wakes waiters after unlocking. Default on in the layer; a "0" or "off" line restores zeroing across reservations with no cancellation wakeup. Unit-tested; not measured live yet, no shader-cache impact.',
  },
  LARP_PIECES_RELEASE_TAKE: {
    fps: 'not measured', risk: 'safe', why: 'On by default: a pager release covering whole pages takes each page\'s piece list once, sorted and deduped as before, instead of re-checking every piece for overlap under the streaming lock.',
    speed: 'meh', ...SAME,
    simple: 'Stops brief hitches when streamed geometry pages are handed back in dense areas.',
    detail: 'From VODKA pull request 2844 (skuza-oss/vodka, GPL-3.0-or-later), adapted to this tree\'s pieces.rs, whose shapes match upstream: a release aligned to whole pages removes each covered page\'s piece list once and reuses the first list for the result; unaligned ranges keep the exact overlap check and crossing pieces are still removed from neighbouring pages on release. Default on in the layer; a "0" or "off" line restores the old overlap-filtered scan exactly. Unit-tested (whole pages, ordering, crossing pieces, partial and empty ranges); not measured live yet, no shader-cache impact.',
  },
  LARP_CARD_BARRIERS: {
    fps: 'not measured', risk: 'safe', why: 'On by default: a card-side constants copy waits only on its own buffers instead of draining every UAV write, and GPU-written constants stay visible to the copy.',
    speed: 'meh', ...SAME,
    simple: 'Copies of GPU-written constants no longer wait for unrelated GPU work.',
    detail: 'From VODKA 17b0a51 and 7e11294 (GPL-3.0-or-later): HostList::card_constants_at orders its source and private slab with scoped enhanced buffer barriers (shader, ClearUAV and copy writers; SYNC_DRAW added on direct lists) instead of legacy transitions plus a UAV barrier that defaults to a global drain. A legacy UAV barrier does not make compute UAV writes visible to a copy, so GPU-written constants could read stale. Default on in the layer; a "0" or "off" line restores the legacy transitions and UAV barrier exactly. Not measured on this PC yet, no shader-cache impact.',
  },
  LARP_DESC_TABLE_EPOCH: {
    fps: 'not measured', risk: 'safe', why: 'On by default: a direct view write refreshes cached persistent descriptor tables instead of leaving them stale.',
    speed: 'meh', ...SAME,
    simple: 'A newly created view in a shared descriptor table shows up at the next bind.',
    detail: 'From VODKA 24c529a (GPL-3.0-or-later): descriptor::write_words (direct view creation including CBVs, texture-event writes and placed records) now publishes tablefill::written(handle, 1) while its stripe guard is held, as copy_simple already did, so cached persistent-table lists keyed on the table write count refresh. CopyDescriptorsSimple keeps its bulk publish. Default on in the layer; a "0" or "off" line restores copy-only publishing. Not measured on this PC yet, no shader-cache impact.',
  },
  LARP_DESC_REBIND: {
    fps: 'not measured', risk: 'safe', why: 'On by default: a buffer refresh asked outside its copy\'s logical extent refreshes nothing instead of underflowing the clamp length.',
    speed: 'meh', ...SAME,
    simple: 'A view reaching past the end of a smaller registered buffer no longer asks for a wrapped-around refresh length.',
    detail: 'From larpcity PR #6873 by ExzoTikStyle (GPL-3.0-or-later), adapted: Shadow::refresh and its diagnostics twin validate the asked address against the copy\'s logical extent (logical_offset) and clamp to the bytes left, so a padded view starting past a smaller registered buffer defers nothing instead of computing start + len - address, which underflows there. The upstream submission-drain rebind handoff, refresh holds and transient/refused alias split are not ported (they need upstream\'s BufferPick/BufferUsers shape, which Causeway does not have). Default on in the layer; a "0" or "off" line restores the old unchecked clamp exactly. Pure-helper tests cover the logical offset and clamp; not measured on this PC, no shader-cache impact.',
  },
  LARP_DESC_SUBMIT_REBIND: {
    fps: 'not measured', risk: 'watch', why: 'Off by default (opt-in): an indexed buffer slot another open list still reads is rebound at the next submission drain instead of under that list, and a failed placed alias is retried instead of left null.',
    speed: 'meh', ...SAME,
    simple: 'Buffer views are rebound between submissions, never under a list already recorded.',
    detail: 'From larpcity PR #6873 by ExzoTikStyle (GPL-3.0-or-later), adapted: the heap pass revalidates each indexed buffer slot under its making stripe (BufferPick/Installed, the entry from the same record snapshot); a contested slot queues for the submission drain, which settles first (WHY_REBIND), then rebinds it and replays the swap as a refresh onto older open lists (BufferRead generations in Deferred, replay holds kept apart in refresh_holds and released on resubmission). Placed-alias failures split: deterministic refusals settle once per (record, backing) weakly, transient CreatePlacedResource failures retry at the next pass or drain. Opt-in (only "1" turns it on) because the adaptation to this tree\'s submission planning is not measured live yet; unset, "0" or "off" restores the old slot making, refresh holds and alias outcomes exactly, and LARP_DESC_REBIND\'s logical-extent guard is unaffected. Pure state-machine tests cover the handoff, swap replay, pruned-swap fast path and refusal expiry; the D3D12 hardware tests stay upstream-only. No shader-cache impact.',
  },
  LARP_DESC_SNAPSHOT_RELEASE: {
    fps: 'not measured', risk: 'safe', why: 'On by default: a heap make or drop no longer leaks a boxed copy of the shader-heap range list for the rest of the run.',
    speed: 'meh', ...SAME,
    simple: 'Throwaway descriptor heaps stop leaving a copy of the heap list behind each time.',
    detail: 'From VODKA pull request 2886 by fantastic-candy (GPL-3.0-or-later), adapted: a generation is published under the heap registry write lock and each recording thread reuses one range buffer, refreshing it under the read lock only when the generation changes, instead of leaking a boxed copy of the whole range list on every visible heap creation and every heap drop (a render target heap drop copied a list it never joined). Only shader-visible view and sampler heaps update the registry either way; first-match order and the lock held by release_dynamic are unchanged. A reader keeps capacity for its largest observed list until thread exit, so a session with few heap changes and many readers may use more memory. Default on in the layer; a "0" or "off" line restores the leaked whole-list publishing exactly. Pure tests cover visibility, range boundaries, overlapping heaps, removal, storage reuse and generation saturation. Not measured on this PC yet, no shader-cache impact.',
  },
  LARP_ALTENTER_FIX: {
    fps: 'not measured', risk: 'safe', why: 'On by default: Alt+Enter stays the layer borderless toggle even behind the Streamline factory proxy, and a DXGI exclusive-fullscreen state reached anyway is left at the next present instead of showing nothing.',
    speed: 'meh', ...SAME,
    simple: 'Alt+Enter and Alt+Tab cannot leave a black, unpresenting exclusive-fullscreen swap chain.',
    detail: 'From VODKA 30e05ef (GPL-3.0-or-later), adapted from Beer-by-Foxhound b001b2f: the no-Alt+Enter window association is made on the factory the swap chain was created through and on the plain system factory (a Streamline proxy may accept it without forwarding), plus a distinct swap-chain parent; activate/size events on the shown window arm one relaxed check at the next present, which leaves DXGI exclusive fullscreen only if it is actually exclusive. Borderless, F2, menu fullscreen, overlay and HDR paths are untouched. Default on in the layer; a "0" or "off" line restores the parent-only association with no recovery. Not measured live yet, no shader-cache impact.',
  },
  LARP_MVFG_RETIRE: {
    fps: 'not measured', risk: 'safe', why: 'On by default: fixes MVFG frame-generation artifacts after a resolution or mode change, by retiring the replaced depth/motion history with its GPU list, sizing MVFG from the motion grid, and resampling mismatched depth onto that grid.',
    speed: 'meh', ...SAME,
    simple: 'MVFG frame generation stops smearing old depth and motion after a resolution change.',
    detail: 'From larpcity/larp PR #6863 by ExzoTikStyle (GPL-3.0-or-later), adapted behind this switch: replaced MVFG depth+motion history copies are handed to Presenting::retire so in-flight work finishes before they drop, the MVFG context is sized from the motion-vector grid instead of the depth grid, and depth at a different size is point-resampled onto the motion grid by a small compute pass. Only the layer\'s own MVFG generator changes; DLSS/FSR/Streamline keep their sizing. Default on in the layer; a "0" or "off" line restores the old unretired replacement, render-sized context and unresampled depth. Not measured live yet, no shader-cache impact.',
  },
  LARP_FAST_TURN_MV: {
    fps: 'not measured', risk: 'safe', why: 'On by default: a fast mouse turn no longer reports a fraction of its real motion, so upscalers and frame generation stop doubling and breaking up what the camera follows.',
    speed: 'meh', ...SAME,
    simple: 'Fast camera turns stop smearing and doubling the player and the background in generated frames.',
    detail: 'From larpcity/larp PR #3362 (moistman7, GPL-3.0-or-later), root-caused by SASKOMANDO (SAS CNF LARP LAUNCHER): the title capped how far the camera could turn between two frames (above about 330 degrees a second it turned the last frame\'s camera only part-way), and the motion vectors are built from that last camera, so a fast turn reported far too little motion. The cap jump is made nops through the existing checked patch helper, before the title runs; slow turns take the same path as before. Default on in the layer; a "0" or "off" line leaves the limit exactly as it was. The patch offset and bytes are title data and live in the local title-data file, not here. Not measured on this PC yet, no shader-cache impact.',
  },
  LARP_SRV_REFUSAL_FIX: {
    fps: 'not measured', risk: 'safe', why: 'On by default: a buffer SRV the host refuses leaves a null view and no stale shift or kept buffer behind, and a refused constant view reads zeros through the null-constants slot instead of dropping the draw.',
    speed: 'meh', ...SAME,
    simple: 'A refused buffer view cannot keep showing the previous buffer in its slot.',
    detail: 'From larpcity PR #6858 (ExzoTikStyle, GPL-3.0-or-later), adapted to Causeway shapes (no stride table; the shift is cleared): byteviews::srv returns Option and nulls the slot on refusal, descriptor/host.rs raw_at/null_raw_at/heap_view/buffer_srv_on clear slot state and publish nothing on refusal, and draw.rs place/constant_slot recycle an unpublished slot to singles (constant_slot falls back to null_constants(); a refused scratch view caches nothing). Success paths are unchanged; a "0" or "off" line restores the old slot-left-as-it-was publishing and the dropped draw on a refused constant exactly. Tests cover the stale-slot reproduction (pure) and the refused-constant recycle (ignored, needs native D3D12); not measured live yet, no shader-cache impact.',
  },
  LARP_STREAM_8GB_HEADROOM: {
    fps: 'not measured', risk: 'safe', why: 'On by default: on a card under 10 GiB with no --stream-budget asked, the title pool is lowered automatically to the process budget and card memory room less 4 GiB (never below 2400 MB), instead of staying at the title size or a third of the room on an 8 GB card.',
    speed: 'meh', ...SAME,
    simple: 'Gives an 8 GB card a bigger automatic streaming budget with room left for the rest of the game.',
    detail: 'From larpcity PR #6865 by aptenstudio (GPL-3.0-or-later), adapted to Causeway shapes: Causeway had no automatic stream budget at all (only an explicit --stream-budget lowered the pool), so the switch on takes the automatic budget upstream already had and gives it the new headroom formula; switch off restores Causeway pre-port exactly (no automatic lowering, kept-drop counts summed in the one old log clause). UMA stays a third of the room; at or over 10 GiB nothing automatic happens; an automatic share at or above the title pool is logged at info now, not warn. Upstream Pressure thinning step is not ported: this tree has no Pressure machine to take its pool-full hold out of. Kept-drop reasons (target versus kept-side ceiling) are counted apart in the log. Not measured on this PC yet, no shader-cache impact (runtime-only in the warm manifest).',
  },
  LARP_CARD_NONLOCAL_PRESSURE: {
    fps: 'not measured', risk: 'safe', why: 'On by default: on a discrete card, once the shared (non-local) segment reaches 95% and local use has already reached 75%, optional card copies stop at 75% instead of 80%, and the pressed look the heaps read follows; a copy starting below 75% can still cross it within the normal 80% limit.',
    speed: 'meh', ...SAME,
    simple: 'When shared memory is nearly full, the game stops putting optional copies on the card sooner and says so in the log.',
    detail: 'From larpcity PR #6911 by ExzoTikStyle (GPL-3.0-or-later), adapted to the older cardmem shape here: there is no upstream Pressure machine or spare-bytes ceiling to tighten, so tight shared memory rides the existing pressed look and the may_place cap (earlier placements since the look count, as before). Local headroom rules are unchanged: the pager still sizes only from the local segment, UMA and unknown adapters never tighten, and plenty of shared room changes nothing. The account line also names both DXGI segments. Switch off (0/off) restores the old local-only behaviour exactly. Not measured live yet; upstream exercised the 95% trigger in unit tests only (its smoke card had abundant shared memory). No shader-cache impact (runtime-only in the warm manifest).',
  },
  LARP_TDR_ADVICE: {
    fps: 'no cost', risk: 'safe', why: 'On by default: log text only on the device-removal path; advises a longer TdrDelay only for timeout-like reasons and names NVIDIA\'s shader heap when its driver-profile bit is unset.',
    speed: 'good', ...SAME,
    simple: 'Crash logs give the right advice instead of telling everyone to raise TdrDelay.',
    detail: 'From larpcity PR #6875 by gamingwithhomie (GPL-3.0-or-later), adapted: this tree had no removal-time advice and its shader heap is a driver-profile bit set at startup by nvprofile::apply, so crate::nvheap records the startup outcome; a "0"/"off" line restores the old report exactly. Log text only; not measured live, no shader-cache impact.',
  },
  LARP_REFLEX_STATE_GATE: {
    fps: 'not measured', risk: 'safe', why: 'On by default: Streamline Reflex sleep, mode changes and latency markers are serialized, the meter sample is skipped while one is in flight instead of racing it, and a missing slReflexGetState no longer takes Streamline down. With the latency line on, a per-stage line (sim/submit/driver-present/OS-queue/GPU/total averages and maxima) follows the PC latency line.',
    speed: 'meh', ...SAME,
    simple: 'Reflex status checks never collide with the game\'s frame timing, and the log shows where each frame spends its time.',
    detail: 'From larpcity PR #6897 by ExzoTikStyle (GPL-3.0-or-later), adapted to Causeway\'s streamline.rs/reflex.rs shapes: slReflexGetState is optional (only the meter needs it), GetState takes the gate\'s write side with try_write and skips the sample when busy, Sleep/SetOptions run under gate-read plus a direct mutex and PCL markers under gate-read on their own (lock order: the Reflex mode lock, then gate read, then direct), and the NVAPI latency buffer moves to a heap try_lock. The per-stage line rides the existing LARP_LATENCY_REPORT switch and keeps the median/p95 line and its depth trigger unchanged. Default on in the layer; a "0" or "off" line restores the old unguarded calls, the required GetState and the single median line exactly. Unit-tested (gate skipping, switch parse, stage aggregation, NVAPI query reset); not measured live yet, no shader-cache impact.',
  },
  LARP_STAGE_SLOT_RECLAIM: {
    fps: 'not measured', risk: 'safe', why: 'On by default: when a recording thread exits, the staging descriptor slots it took but never used go back to the free list and its sweep entry is pruned, instead of up to a block of slots per exited thread being held for the whole run.',
    speed: 'meh', ...SAME,
    simple: 'Threads that stop recording give their spare descriptor staging slots back straight away.',
    detail: 'From larpcity PR #6885 by ExzoTikStyle (GPL-3.0-or-later), adapted to Causeway stage.rs: the mines registry is weak and pruned by the sweep (the registry lock is released before any mine is locked or dropped), and Mine returns only its unused slots from Drop, with the free-list guard released before its FrameSet retires its views. Default on in the layer; a "0" or "off" line restores the old strong-registry retention exactly (mines held strongly, never pruned, nothing returned on thread exit). Pure tests cover the slot return, its reuse and the registry prune over a real thread exit, plus an ignored native-D3D12 thread-exit test; not measured live yet, no shader-cache impact (runtime-only in the warm manifest).',
  },
  LARP_STAGE_EMPTY_SET_FAST: {
    fps: 'not measured', risk: 'safe', why: 'On by default: a staging set that never published a view is given back at once instead of waiting as an empty record behind the oldest live list, so exited threads do not pile up empty records there.',
    speed: 'meh', ...SAME,
    simple: 'Empty descriptor staging sets finish straight away instead of queueing.',
    detail: 'From VODKA pull request 2855 by skuza-oss/vodka (GPL-3.0-or-later), the empty-set piece only, adapted to Causeway stage.rs: Causeway already reclaims an exited thread mine unused slots through the weak registry of larpcity PR 6885, so the upstream sweep replacement is not ported; what was missing is that an ended set with no slots still queued an empty record behind every live list. Default on in the layer; a "0" or "off" line restores queueing every ended set alike exactly. Unit-tested (fast-path gate and a live-list drop); not measured live yet, no shader-cache impact (runtime-only in the warm manifest).',
  },
  LARP_CREATED_RECORD_SKIP: {
    fps: 'not measured', risk: 'safe', why: 'On by default: on a warm start the first save scans the saved pipeline records, and creations already listed there no longer copy their record body into the save queue; their shaders are still collected in case the separate shader store lacks one.',
    speed: 'meh', ...SAME,
    simple: 'Pipelines already saved are not copied again on every start.',
    detail: 'From VODKA pull request 2874 by skuza-oss/vodka (GPL-3.0-or-later), adapted to Causeway created.rs: the first successful scan is shared (an Arc index) with the noting thread, records queued before the scan are still checked by the writer, and the disk index stays immutable with successful appends counted instead of a second copy of each new key. Default on in the layer; a "0" or "off" line restores copying every first-seen record body exactly, with the same files written. Unit-tested (known, new, duplicate and pre-scan creations, missing shaders and the off path); not measured live yet, no shader-cache impact (record keys and formats unchanged, runtime-only in the warm manifest).',
  },
  LARP_COPYBACK_RETAIN: {
    fps: 'not measured', risk: 'safe', why: 'On by default: a texture recorded for a readback copy stays alive until that copy has run, instead of being released while the copy is still in flight.',
    speed: 'meh', ...SAME,
    simple: 'Readback copies keep their texture until they have run.',
    detail: 'From larpcity PR #6889 by ExzoTikStyle (GPL-3.0-or-later), adapted: each recorded copyback keeps its source host texture alive inside the deferred copy list until the submission completes and is counted, and a released texture forgets its pending first copy before its host copy retires, so no later submission starts a copy of a texture that is going away. Default on in the layer; a "0" or "off" line restores the old behaviour exactly (source dropped after recording, first copy forgotten after retirement). Unit-tested; not measured live yet, no shader-cache impact.',
  },
  LARP_THIN_LIST_RELEASE: {
    fps: 'not measured', risk: 'safe', why: 'On by default: a list that is done recording lets go of its card-copy notes at once, instead of holding the textures they name into its next recording.',
    speed: 'meh', ...SAME,
    simple: 'Finished command lists let go of their card-copy notes straight away.',
    detail: 'From VODKA pull request 2817 (skuza-oss/vodka, GPL-3.0-or-later), adapted: this tree has no thin back-list pool, so the release sits in HostList::clear, the point where a recording retires; a submitted list has already consumed its notes, so only an abandoned recording changes. Default on in the layer; a "0" or "off" line restores the old behaviour exactly. Unit-tested; not measured live yet, no shader-cache impact.',
  },
  LARP_FG_RESUME: {
    fps: 'no cost', risk: 'safe', why: 'On: fixes frame gen staying off.',
    speed: 'good', ...SAME,
    simple: 'Frame generation comes back after the map, pause or a skipped cutscene.',
    detail: 'Before, frame generation could stay off after the map or pause menu (dilih). Untested in play yet. On by default.',
  },
  LARP_FG_OFF_HOLD: {
    fps: 'no cost', risk: 'safe', why: 'On by default: after DLSS-G is switched off, three presents go out without generation before it is asked on again, instead of an immediate off/on in one present.',
    speed: 'meh', ...SAME,
    simple: 'When frame generation switches straight back on, it waits a few frames instead of stalling.',
    detail: 'From VODKA pull request 2725 (GPL-3.0-or-later), adapted to Causeway dlssfg.rs: a switch-off (the wanted count going to off, or the stuck detector switching a one-frame DLSS-G off) holds DLSS-G off for three tagged presents before it is asked on again; those presents are shown without generation and DLSS-G keeps its resources. A pending non-retaining rearm cycle (LARP_SL_REARM_RELEASE) is not held, as its off is already the recovery. Default on in the layer; a "0" or "off" line restores the immediate off/on exactly. Unit-tested (the pure hold countdown); not measured on this PC yet, no shader-cache impact.',
  },
  LARP_FG_OFF_CLEANUP: {
    fps: 'no cost', risk: 'safe', why: 'On by default: releasing finished frame generation input copies frees card memory after generation is switched off.',
    speed: 'meh', ...SAME,
    simple: 'When you turn frame generation off, copies it no longer needs are let go.',
    detail: 'From VODKA pull request 2918 (GPL-3.0-or-later), adapted to Causeway dlssfg.rs: turning generation off used to check the last tag lists once, so copies owned only by the pool could stay reserved for the rest of the run. While generation stays off, later presents now reap the stopped sides and let the single input-copy slot go once nothing else holds it (a busy slot is retried next present, never waited on). Frame Warp keeps using the copies until it too stops, and a dispatch recorded before the stop cannot refill the queues after a restart. Default on in the layer; a "0" or "off" line restores the old one-check cleanup exactly. Unit-tested (the pure reap/trim state machines and switch parse); not measured on this PC yet, no shader-cache impact.',
  },
  LARP_SL_39_BACKOFF: {
    fps: 'no cost', risk: 'safe', why: 'On by default: stops the every-frame retry churn when Streamline refuses DLSS-G over its memory budget.',
    speed: 'good', ...SAME,
    simple: 'When Streamline refuses frame generation (result 39, card memory), wait a second before asking again.',
    detail: 'After Streamline refuses to switch DLSS-G on (result 39), the layer re-asks at most once a second for the same count instead of on every present, and no longer switches DLSS-G off and on to clear a refusal. A count change, a menu toggle or a map/pause asks again at once. Off (0) restores the immediate retry. Not measured on this rig yet.',
  },
  LARP_SL_RESUME_RESET: {
    fps: 'no cost', risk: 'safe', why: 'On by default: a reset only means DLSS-G starts fresh instead of trusting stale motion.',
    speed: 'good', ...SAME,
    simple: 'When frame generation pauses or is refused, it restarts cleanly instead of smearing the old frames.',
    detail: 'If more than 100 ms passed since the last accepted frame-generation present, or Streamline refused to switch generation on, the next frame resets its motion history instead of chaining onto a stale one. No off/on cycling and no new resources. Off (0) restores the old chaining. Not measured on this rig yet.',
  },
  LARP_SL_RESIZE_RESET: {
    fps: 'no cost', risk: 'safe', why: 'On by default: after a resize the old sizes and counters were simply stale.',
    speed: 'good', ...SAME,
    simple: 'After you change resolution or fullscreen size, frame generation learns the new size and starts its stall counting over.',
    detail: 'A resize or format change refreshes the sizes handed to Streamline (they used to be latched from the first frame) and clears the stuck-frame counters and last-frame marks. Off (0) restores the first-frame latch and the carryover. Not measured on this rig yet.',
  },
  LARP_SL_SETOPTIONS_STRICT: {
    fps: 'no cost', risk: 'watch', why: 'On by default: resizing buffers Streamline still holds risks a hang; a refused switch-off may delay one resize by presents.',
    speed: 'good', ...SAME,
    simple: 'When you change resolution, frame generation lets go of the old buffers first, or the resize waits.',
    detail: 'Before a resize or presenter replacement, DLSS-G is switched off and the answer is checked strictly: only a clean accept (RESULT_OK, never the out-of-VRAM warning) lets the swap chain change go ahead. If Streamline refuses, the old swap chain and presenter stay and the change is retried at the next present. Off (0) restores resizing anyway after a refused switch-off. From larpcity/larp PR #6869 (ExzoTikStyle, GPL-3.0-or-later). Not measured on this rig yet.',
  },
  LARP_SL_REARM_RELEASE: {
    fps: 'not measured', risk: 'watch', why: 'Off by default: unmeasured, and releasing the generator resources may hitch or trip a memory refusal.',
    speed: 'meh', ...SAME,
    simple: 'When frame generation sticks at one frame, fully release it and switch it back on, retrying each step.',
    detail: 'Normally a stuck generator is switched off to be switched on again with its resources kept. With this on, that off releases the resources instead, and the layer remembers the half-done cycle: a refused off is retried, then the switch-on, never a memory refusal (result 39). Off by default until tried in an A/B run; unset or 0 is the old behaviour exactly. Not measured on this rig yet.',
  },
  LARP_SL_MIDFRAME_WAIT_BOUND: {
    fps: 'no cost', risk: 'safe', why: 'On by default: only a first generated picture whose fence never signals waits longer, then the wait ends and is logged.',
    speed: 'good', ...SAME,
    simple: 'If the first generated picture never finishes, frame generation stops waiting for it and moves on.',
    detail: 'The frame-generation pacer waits for the first generated picture to be made. While pacing from made is armed, a fence that never signals used to end the wait quickly at a quarter frame; now it waits at most the longest of that quarter, four whole frames and 250 ms, logs the fence and the elapsed wait once, then shifts the waiting pictures by the usual capped amount. The wait is measured from the first unsignalled picture across presents, so continuing to present cannot restart it. A picture that finishes within the old quarter-frame cap is timed exactly as before; one that finishes later ends the wait when it signals, and superseded generated pictures are then skipped and counted as any late pictures are. Off (0) restores the old quarter-frame cap and the per-present let-go exactly. Adapted from larpcity issue 6879 (chrisohearn, GPL-3.0-or-later). Not measured on this rig yet.',
  },
  LARP_AUDIO_MMCSS: {
    fps: 'no cost', risk: 'safe', why: 'On: steadier sound.',
    speed: 'good', ...SAME,
    simple: 'Gives game audio top priority so it crackles less.',
    detail: 'Game audio threads get the Windows pro audio priority (dilih). Untested in play yet. On by default.',
  },
  LARP_RT_PRESET: {
    fps: '+16% FPS', risk: 'safe', why: 'On: cheaper ray tracing settings, picture checked by eye.',
    speed: 'good', picture: 'good', pictureText: 'same, checked',
    simple: 'Makes ray traced shadows and lighting cheaper so the game runs faster.',
    detail: 'Uses lighter ray tracing settings: soft shadows and ray tracing structures at low, sun shadows at medium. Taken from the DILIH ray tracing defaults. A/b with 2+2 runs: 34.3 vs 29.7 base FPS (+16%), and the picture was checked by eye. On by default; remove the line for the title\'s high setting.',
  },
  LARP_DLSS_PRESET: {
    fps: '+15% FPS', risk: 'safe', why: 'K: faster model on RTX 50. M is a touch sharper.',
    speed: 'good', picture: 'meh', pictureText: 'a touch softer',
    simple: 'Picks a faster DLSS upscaler model: more frames for a slightly softer picture.',
    detail: 'Switches the DLSS upscaler from model M to model K, which NVIDIA lists as cheaper on RTX 50 cards. A/b with 2+2 runs: 34.2 vs 29.7 base FPS (+15%). Model M is a touch sharper. K is the usual pick because the gain is large and the difference is small.',
  },
  LARP_DLSS_INPUT_GUARDS: {
    fps: 'no cost', risk: 'safe', why: 'On by default: a DLSS feature declared larger than its output is held to the output, so NGX does not refuse it.',
    speed: 'good', ...SAME,
    simple: 'Stops DLSS being asked for a bigger picture than it shows.',
    detail: 'DLSS Super Resolution (and Ray Reconstruction) features are made for a render size. Before, that was the largest render size the title declared for its context, even where the title declared it larger than the output picture, and NGX refuses a feature whose render size is larger than its output. Now the feature render size is held to the output size, and never below the size of the dispatch asking for it. For the usual case (largest render size at or under the output) nothing changes. A bad pre-exposure value was already kept from DLSS here (only a finite, above-zero value reaches it, else 1). Off (0) restores the old largest-render-size feature exactly. From larpcity PR 6894 (gamingwithhomie, GPL-3.0-or-later, from VODKA). Not measured on this rig yet.',
  },
  LARP_SHARPEN_UPSCALED: {
    fps: 'not measured', risk: 'watch', why: 'On by default: where no sharpening is set, the upscaled picture gets a light 0.2 (DLSS: the sharpening pass and its output-sized copy; FSR: its own RCAS). A sharpening you set yourself is kept either way.',
    speed: 'meh', picture: 'good', pictureText: 'a touch crisper',
    simple: 'Makes the upscaled picture a little crisper when you have not picked a sharpening yourself.',
    detail: 'From larpcity PR #6916 by gamingwithhomie (GPL-3.0-or-later): an upscaled picture is softer than a native one, so where the settings name no strength the layer now sharpens lightly at 0.2 (FSR\'s own RCAS under FSR, NVIDIA Image Scaling\'s pass under DLSS; nothing with the title\'s own upscaler). Upstream measured it on another PC (DLSS, no halo in its captures, frame rate within its run-to-run spread, one output-sized copy texture); not measured on this PC, and upstream did not run the FSR, HDR-output or frame-generation cases, so watch those. This switch only governs the unset case: a value from the settings file or LARP_SHARPENING is kept either way, and off stays a choice there. Switch off (0/off) restores the old unset-is-off behaviour, and the F10 menu then names off as the default again. No shader-cache impact (the pass is compiled at first use, as before).',
  },
  LARP_SHARPEN_HDR_SAFE: {
    fps: 'not measured', risk: 'watch', why: 'On by default: DLSS linear-HDR output is left unsharpened after live v41 tests showed the light 0.2 HDR sharpening pass could blow highlights out into bloom/whiteout bursts.',
    speed: 'meh', picture: 'good', pictureText: 'no HDR bloom bursts',
    simple: 'Leaves DLSS linear-HDR pictures unsharpened so the HDR sharpening pass cannot blow out bright lights.',
    detail: 'Observed live on 2026-12-15 with HDR10 output: v41 added the light default sharpening at 0.2, and on linear HDR output (FFX_HDR) the NIS/CAS sharpening pass has no local radiance ceiling; bright lamps/windows bloomed into white-blue bursts. With sharpening off (or this guard on) the bursts were gone; normal SDR sharpening is unchanged. LARP_SHARPEN_HDR_SAFE=0 restores the old linear-HDR sharpening pass. SHADDER v10 independently added HDR-safe sharpening math for the same failure mode; this guard simply leaves linear HDR unsharpened for now.',
  },
  LARP_RR_SPEC_ALBEDO: {
    fps: 'about the same', risk: 'safe', why: 'Off (bare F0) is the current picture; envbrdf is an experiment to A/B.',
    speed: 'meh', picture: 'meh', pictureText: 'unmeasured in game',
    simple: 'Ray Reconstruction only: hands DLSS the pre-integrated specular response instead of the raw specular colour.',
    detail: 'NVIDIA\'s guide wants the environment BRDF of (specular colour, roughness, facing angle), not the bare specular colour; the bare form can grain on reflections. envbrdf computes that fit in the guide decode; f0 (or unset) keeps the current bare decode. From OP-lite aac3f7b, here off by default. Not measured in game yet.',
  },
  LARP_RR_REACTIVE_MASK: {
    fps: 'about the same', risk: 'safe', why: 'Off by default; an experiment for car glass and bright paint under Ray Reconstruction.',
    speed: 'meh', picture: 'meh', pictureText: 'unmeasured in game',
    simple: 'Ray Reconstruction only: tells DLSS which bright pixels to trust from this frame.',
    detail: 'Writes a reactive-mask guide from the upscaler colour: saturate((luma-4)/12)*0.85, so sunlit paint and glass highlights lean on the current frame instead of history. From Vodka 08aa0a4 (the car-glass fix). Needs Ray Reconstruction. Not measured in game yet.',
  },
  LARP_RR_MOIRE_FIX: {
    fps: 'about the same', risk: 'safe', why: 'Off by default; only changes anything together with RR specular albedo = envbrdf.',
    speed: 'meh', picture: 'meh', pictureText: 'unmeasured in game',
    simple: 'Ray Reconstruction only: stops back-facing normals collapsing to a grazing angle in the specular guide.',
    detail: 'Keeps the signed normal-to-view dot and clamps saturate(abs(NoV)) only inside the environment BRDF, so back-facing surfaces do not all read as grazing and shimmer (Vodka 8c65543, PR #242 moire fix). No effect while the specular albedo is bare F0. Not measured in game yet.',
  },
  LARP_UPSCALER: {
    fps: 'about the same', risk: 'safe', why: 'DLSS on RTX, FSR on AMD and Intel.',
    speed: 'meh', picture: 'good', pictureText: 'cleaner picture',
    simple: 'Picks what upscales the picture: DLSS on RTX cards, FSR on AMD and Intel.',
    detail: 'Auto uses DLSS where it is ready and FSR otherwise. DLSS is NVIDIA RTX only. FSR works on AMD, Intel and NVIDIA cards when its files are present. Ray Reconstruction is DLSS only and denoises ray traced reflections and shadows; measured cost on this PC about 0 FPS.',
  },
  LARP_FRAME_GENERATION: {
    fps: '4x: about 138 shown', lag: 'a little more than 2x', risk: 'safe', why: '4x: tested with no resets on this card.',
    speed: 'good', picture: 'meh', pictureText: 'generated frames',
    simple: 'Adds generated frames between real ones so motion looks much smoother.',
    detail: 'Frame generation shows 2, 3 or 4 frames for each frame the game draws; 4x needs an RTX 50 card. Bot run on 12-10: 4 frames shown per game frame, 0 resets, base FPS 34.5 vs 35.9 at 2x, so about 138 shown on the 240 Hz screen. Generated frames can show small artifacts in fast motion and add a little lag. 4x is the usual pick; remove the line to choose in the F10 menu.',
  },
  LARP_REFLEX_SLEEP: {
    fps: 'depends on load', lag: 'Skip can add delay', risk: 'safe', why: 'The usual wait helps keep the queue short.',
    speed: 'meh', ...SAME,
    simple: 'Choose when NVIDIA Reflex waits before the next game tick.',
    detail: 'On lets the driver pace every tick. Adaptive skips the wait while the queue is empty. Skip removes every wait and can let the CPU queue too much work. Each choice keeps the frame markers. Compare frame times and PC latency on the same route.',
  },
  LARP_REFLEX_RESET_DEFER: {
    fps: 'not measured', risk: 'safe', why: 'On by default: a Reflex mode or limit change waits while a frame token is pinned, instead of landing between its sleep, tag and present; retried at the next frame.',
    speed: 'meh', ...SAME,
    simple: 'Changing the Reflex mode cannot split one frame\'s markers across two modes.',
    detail: 'From larpcity PR #6864 (ExzoTikStyle, GPL-3.0-or-later), adapted: while a pre-tick sleep token or a pinned present token is in flight, giving the asked mode to the driver is deferred (the given mode stays, so the next tick, submit or present retries) instead of landing mid-frame; a change that does land invalidates every frame numbered so far and drops the queued ones, and a marker rechecks its number under the mode lock so no stale frame is marked under the new mode. With nothing in flight the driver sees exactly the old sequence. A "0" or "off" line restores giving the mode at once, exactly as before. Not measured live yet, no shader-cache impact.',
  },
  LARP_REFLEX_SUBMIT_FINAL: {
    fps: 'not measured', risk: 'safe', why: 'Off by default: ends a frame\'s submission only after its final display list has signalled, instead of at the present\'s entry; the marker order is unchanged but the timing moves, so it ships off until measured.',
    speed: 'meh', ...SAME,
    simple: 'The driver hears the submission ended only once the last list is actually on its way.',
    detail: 'From larpcity PR #6864 (ExzoTikStyle, GPL-3.0-or-later), adapted to Causeway\'s older present paths: the frame is reserved at the present, and SubmitEnd is emitted after the final display list\'s signal succeeds (the host copy, or frame generation\'s first generated or kept-fallback list; paced and catch-up pictures carry no frame), then PresentStart/End bracket the swap chain call. A failed signal emits no SubmitEnd and the caller\'s fallback copy ends it instead. Streamline frame generation pins the frame for its tags and ends the submission at its tagged list, since it presents internally. Off by default because the success-path timing changes across the FG/Streamline/Frame Warp paths and none of that could be run here; a "1" line takes it. Not measured live yet, no shader-cache impact.',
  },
  LARP_DRAW_SCRATCH: cpuOff('reuses each list\'s draw staging buffers', 'thanos-larp'),
  LARP_CONST_WORDS: cpuOff('keeps root constants up to 16 words inline', 'thanos-larp'),
  LARP_BARRIER_BATCH: cpuOff('sends two back to back barriers as one call', 'thanos-larp'),
  LARP_CLAMP_SCOPED: cpuOff('makes the indirect draw clamp order only its own buffer', 'OceanDrive'),
  LARP_ROOTSIG_CACHE: cpuOff('shares one root signature between pipelines with the same layout', 'OceanDrive'),
  LARP_MAINT_BATCH: cpuOff('sends the two per-submission upkeep lists in one call', 'OceanDrive'),
  LARP_FG_ONE_LIST: {
    fps: 'no change', risk: 'safe', why: 'Off: neutral on this PC.',
    speed: 'meh', ...SAME,
    simple: 'A frame generation detail that made no difference here.',
    detail: 'Puts frame generation\'s evaluation and the first shown picture in one command list and one present. A/b on a GPU bound scene: neutral. Off by default; remove the # to try it.',
  },
  LARP_CARD_RESERVE_MB: {
    fps: 'no effect', risk: 'safe', why: 'Not read by the current build.',
    speed: 'meh', ...SAME,
    simple: 'An older memory reserve setting. The current build does not read it, so it has no effect.',
    detail: 'Kept in the script for older builds. The current layer sizes its own video memory reserve from the card budget instead, so changing this value does nothing today.',
  },
  LARP_AUDIO_BUFFER_MS: {
    risk: 'safe', why: '100: 60 ms crackled in heavy scenes.',
    speed: 'meh', ...SAME,
    simple: 'Decodes sound a bit further ahead so it does not crackle in busy scenes.',
    detail: 'How many milliseconds of game audio are decoded ahead. 60 ms crackled at about 26 FPS; 100 ms rides through the heavy sections. Speed was not measured; the cost is a little memory.',
  },
  LARP_PAGER_BACKOFF: {
    fps: 'less stutter', risk: 'safe', why: 'On: a waiting thread stops burning a core.',
    speed: 'good', ...SAME,
    simple: 'Stops a waiting thread from hogging the CPU, so less stutter while the world loads.',
    detail: 'When a memory request is refused, the thread waits 1 ms instead of spinning a core at 100%. From VODKA and larpcity. It targets stutter while streaming; no FPS number was taken. On by default.',
  },
  LARP_ARENA_KEEP: {
    fps: 'fewer stalls', risk: 'safe', why: 'On: freed memory kept ready.',
    speed: 'good', ...SAME,
    simple: 'Keeps some freed memory ready to reuse, so fewer stalls while the world loads.',
    detail: 'Keeps up to 256 MB of given back pages committed, so there are fewer slow VirtualAlloc calls while streaming. From VODKA. No FPS number was taken. On by default.',
  },
  LARP_ALIAS_DIRECT: {
    fps: 'not measured', risk: 'watch', why: 'Off: waits for a look test.',
    speed: 'meh', picture: 'meh', pictureText: 'not checked',
    simple: 'Copies some textures in one step instead of two. Not tested yet.',
    detail: 'Copies aliased textures with one GPU copy instead of two. From VODKA. Not measured, and it touches textures, so it stays off until a visual a/b.',
  },
  LARP_WEATHER_ROWS: {
    risk: 'risky', why: 'On (owner): may touch your save. Test on a spare save first.',
    speed: 'meh', ...SAME,
    simple: 'Adds rows to pick and cycle the weather in the F10 menu.',
    detail: 'Adds rows to set or cycle the weather in the F10 menu; time of day rows are always there. Turned on by the owner on 12-10 after backing up the save. It may touch your save, so test on a spare save first. Speed not measured.',
  },
  LARP_VIEWPASS_AHEAD: {
    fps: 'not measured', risk: 'risky', why: 'Off: may show stale geometry.',
    speed: 'meh', picture: 'meh', pictureText: 'may show old geometry',
    simple: 'Prepares buffer views early. Keep off if characters freeze in a T-pose.',
    detail: 'Starts the next frame’s view pass at present time. Late animation updates can be missed. This is the experiment Tequila disabled in 0.4.3 under a different switch name. Causeway already leaves it off.',
  },
  LARP_FEED_UNLOCKED_COPY: {
    fps: 'not measured', risk: 'watch', why: 'Off: experimental.',
    speed: 'meh', ...SAME,
    simple: 'An experimental CPU tweak. Not measured yet.',
    detail: 'Copies fed heap bytes with the lock released, so other threads wait less. Experimental and not measured. Off by default.',
  },
  LARP_NO_BG_SHADER_WORK: {
    fps: 'not measured', risk: 'watch', why: 'Off: may need Windows developer mode.',
    speed: 'meh', ...SAME,
    simple: 'Stops Windows from re-optimising shaders in the background. Not measured yet.',
    detail: 'Stops the D3D12 runtime from re-optimising shaders in the background, which frees some CPU. Not measured. It may need Windows developer mode, so it is off.',
  },
  LARP_NO_TEARING: {
    lag: 'a little more', risk: 'safe', why: 'Off: tearing is rare at the frame cap, less lag without it.',
    speed: 'meh', picture: 'good', pictureText: 'no tearing',
    simple: 'Stops screen tearing, for a little more input lag.',
    detail: 'Presents in a VSync style, so the screen never shows parts of two frames at once. It adds a little input lag. Off by default because tearing is rare at the frame cap. Speed not measured.',
  },
  LARP_KEEP_AWAKE: {
    risk: 'safe', why: 'On: no sleep or screen saver mid game.',
    speed: 'meh', ...SAME,
    simple: 'Keeps the PC and screen awake while you play.',
    detail: 'Tells Windows not to sleep or start the screen saver while the game runs. No effect on speed. On by default.',
  },
  LARP_HOLD_CLOCKS: {
    fps: 'steadier in back', risk: 'safe', why: 'On: Windows keeps full CPU speed for the game.',
    speed: 'good', ...SAME,
    simple: 'Keeps the CPU at full speed for the game even when its window is not in front.',
    detail: 'Asks Windows to keep full CPU clocks for the game and its shader compilers when the window is not in front. From VODKA. No FPS number was taken. On by default.',
  },
  LARP_MESH_WARM: {
    fps: 'fewer stalls', risk: 'safe', why: 'On: fewer first-use stalls.',
    speed: 'good', ...SAME,
    simple: 'Prepares mesh shaders ahead of time, so fewer hitches the first time you see things.',
    detail: 'Warms mesh pipelines on their worker thread, so there are fewer stalls the first time they are used. From Bandaid. No FPS number was taken. On by default.',
  },
  LARP_MIPS_PRECREATE: {
    fps: 'fewer stalls', risk: 'safe', why: 'On: fewer streaming stalls.',
    speed: 'good', ...SAME,
    simple: 'Prepares textures in the background, so fewer stalls while the world loads.',
    detail: 'Makes mip textures on the DirectStorage worker, so there are fewer streaming stalls. From LarpCeption. No FPS number was taken. On by default.',
  },
  LARP_FRAME_SPIN: {
    fps: 'varies', risk: 'safe', why: 'A long busy wait can take CPU time away from other work.',
    speed: 'meh', ...SAME,
    simple: 'Set how a frame wait ends. A zero margin always sleeps.',
    detail: 'With Yield at frame start enabled, any positive margin uses the same 250 µs yield window. With it off, the layer spins for up to the selected margin, between 100 and 3000 µs.',
  },
  LARP_NATIVE_MODS: {
    fps: 'not measured', risk: 'watch', why: 'Off: experimental, not tried on this PC yet.',
    speed: 'meh', ...SAME,
    simple: 'Experimental multiplayer: loads the sixm mod so you can play with friends.',
    detail: 'Loads sixm, the community multiplayer mod, from the mods folder. It is fetched from its own release page on the first start with this on and pinned to a tested build. In game, Insert opens the server browser and End the console, and first person stays on F8. Off writes 0 so old in-game Settings rows cannot turn it back on.',
  },
  LARP_COOP: {
    fps: 'not measured', risk: 'watch', why: 'Off: experimental, not tried on this PC yet.',
    speed: 'meh', ...SAME,
    simple: 'Co-op with a friend: host a game, or join one with their invite code.',
    detail: 'Host starts a hidden sixm server, puts its invite code on the clipboard and in play\\coop-invite.txt, then joins it. A friend\'s invite code joins their game instead. Turns on experimental multiplayer by itself. Off by default: experimental, and missions are not shared.',
  },
  LARP_COOP_NAME: {
    fps: 'no change', risk: 'safe', why: 'Not set: the name you had, else a player number.',
    speed: 'meh', ...SAME,
    simple: 'The name your friends see in co-op.',
    detail: '3 to 16 letters or digits. Not set: the name you used before, else a player number.',
  },
  LARP_SIXM_UI: {
    fps: 'no change', risk: 'watch', why: 'Off: Causeway runs multiplayer for you.',
    speed: 'meh', ...SAME,
    simple: 'Shows sixm as it comes, with its own windows and updates. Leave off.',
    detail: 'Off: Causeway runs sixm hidden and handles invites and updates. On: sixm opens its own browser and console, for testing only.',
  },
  LARP_MODS: {
    fps: 'no change', risk: 'watch', why: 'Not set: the mods beside the game are used.',
    speed: 'meh', ...SAME,
    simple: 'The folder native mods are loaded from. Empty means the one beside the game.',
    detail: 'Where the layer looks for mod dlls when experimental multiplayer is on. Not set: bin\\mods, the folder the sixm download fills. A dll whose name starts with _ or . Is skipped. Only change it if you keep mods somewhere else.',
  },
  LARP_DSTORAGE_PANIC_GUARD: {
    fps: 'not measured', risk: 'safe', why: 'On: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'Stops a failed file read from freezing the loading thread.',
    detail: 'A failed streaming request no longer hangs its worker. From kit 4, on by default in the build; a "0" line turns it off. Not measured on hardware.',
  },
  LARP_ALIAS_PAGES_MAX: {
    fps: 'not measured', risk: 'safe', why: 'On: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'Reserves a bigger pool of address space for texture aliases.',
    detail: 'Bigger reserved alias pool (address space only). Risk low. From kit 4, on by default in the build; a "0" line turns it off. Not measured on hardware.',
  },
  LARP_CONSOLE_SAFE: {
    fps: 'not measured', risk: 'safe', why: 'On: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'A failed console write can no longer close the game.',
    detail: 'A console write failure cannot end the game. From kit 4, on by default in the build; a "0" line turns it off. Not measured on hardware.',
  },
  LARP_SCRATCH_MIDDLE: {
    fps: 'not measured', risk: 'safe', why: 'On: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'Command lists keep less scratch memory around.',
    detail: 'Command lists hold less scratch memory. Risk low. From kit 4, on by default in the build; a "0" line turns it off. Not measured on hardware.',
  },
  LARP_RESIDENT_ASK: {
    fps: 'not measured', risk: 'watch', why: 'On: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'Speeds up a memory zeroing step on Intel CPUs. Check for hitches.',
    detail: 'Faster memory zeroing emulation on Intel. Risk low, with a hitch A/B suggested. From kit 4, on by default in the build; a "0" line turns it off. Not measured on hardware.',
  },
  LARP_CUBE_LEAST_LEVEL: {
    fps: 'not measured', risk: 'safe', why: 'On: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'fixes a glitch',
    simple: 'Fixes how cube texture levels are picked in shaders.',
    detail: 'Translator correctness fixes (part of one group in the script). Risk low. From kit 4, on by default in the build; a "0" line turns it off. Not measured on hardware.',
  },
  LARP_ISA_BITWISE_MODS: {
    fps: 'not measured', risk: 'safe', why: 'On: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'fixes a glitch',
    simple: 'Fixes bitwise shader instructions with modifiers.',
    detail: 'Translator correctness fixes (part of one group in the script). Risk low. From kit 4, on by default in the build; a "0" line turns it off. Not measured on hardware.',
  },
  LARP_CVT_RPI_EXACT: {
    fps: 'not measured', risk: 'safe', why: 'On: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'fixes a glitch',
    simple: 'Fixes a rounding conversion in shaders.',
    detail: 'Translator correctness fixes (part of one group in the script). Risk low. From kit 4, on by default in the build; a "0" line turns it off. Not measured on hardware.',
  },
  LARP_GET_LOD_COORDS: {
    fps: 'not measured', risk: 'safe', why: 'On: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'fixes a glitch',
    simple: 'Fixes the texture level of detail query in shaders.',
    detail: 'Translator correctness fixes (part of one group in the script). Risk low. From kit 4, on by default in the build; a "0" line turns it off. Not measured on hardware.',
  },
  LARP_SCALAR_ADD_SCC: {
    fps: 'not measured', risk: 'safe', why: 'On: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'fixes a glitch',
    simple: 'Fixes a scalar add carry flag in shaders.',
    detail: 'Translator correctness fixes (part of one group in the script). Risk low. From kit 4, on by default in the build; a "0" line turns it off. Not measured on hardware.',
  },
  LARP_IMAGE_G16_ADDR: {
    fps: 'not measured', risk: 'safe', why: 'On: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'fixes a glitch',
    simple: 'Fixes an image address step in shaders.',
    detail: 'Translator correctness fixes (part of one group in the script). Risk low. From kit 4, on by default in the build; a "0" line turns it off. Not measured on hardware.',
  },
  LARP_DS_WRAP_DATA: {
    fps: 'not measured', risk: 'safe', why: 'On: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'fixes a glitch',
    simple: 'Fixes a wrapped data share step in shaders.',
    detail: 'Translator correctness fixes (part of one group in the script). Risk low. From kit 4, on by default in the build; a "0" line turns it off. Not measured on hardware.',
  },
  LARP_TYPED_HEAP_ATOMICS: {
    fps: 'not measured', risk: 'safe', why: 'On: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'fixes a glitch',
    simple: 'Fixes typed memory atomic steps in shaders.',
    detail: 'Translator correctness fixes (part of one group in the script). Risk low. From kit 4, on by default in the build; a "0" line turns it off. Not measured on hardware.',
  },
  LARP_INT_MEDIAN_BOUNDS: {
    fps: 'not measured', risk: 'safe', why: 'On: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'fixes a glitch',
    simple: 'Fixes integer median bounds in shaders.',
    detail: 'Translator correctness fixes (part of one group in the script). Risk low. From kit 4, on by default in the build; a "0" line turns it off. Not measured on hardware.',
  },
  LARP_RAY_TMIN_CLAMP: {
    fps: 'not measured', risk: 'safe', why: 'On: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'fixes a glitch',
    simple: 'Fixes the nearest hit distance of ray tracing queries.',
    detail: 'Ray tracing query fixes (two switches in one group). Risk low. From kit 4, on by default in the build; a "0" line turns it off. Not measured on hardware.',
  },
  LARP_RAY_EXTENT_BITS: {
    fps: 'not measured', risk: 'safe', why: 'On: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'fixes a glitch',
    simple: 'Fixes how far ray tracing queries reach.',
    detail: 'Ray tracing query fixes (two switches in one group). Risk low. From kit 4, on by default in the build; a "0" line turns it off. Not measured on hardware.',
  },
  LARP_F16_RNE_FAST: {
    fps: 'not measured', risk: 'safe', why: 'On: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'A cheaper way to convert half floats, fewer shader steps.',
    detail: 'Cheaper half-float conversion (upstream counts 17 ops against 42). Risk low. From kit 4, on by default in the build; a "0" line turns it off. Not measured on hardware.',
  },
  LARP_FENCE_NO_INIT: {
    fps: 'not measured', risk: 'safe', why: 'On: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'CPU waits no longer wake the graphics device early.',
    detail: 'CPU fence waits do not start the GPU device early. Risk low. From kit 4, on by default in the build; a "0" line turns it off. Not measured on hardware.',
  },
  LARP_TEXHEAP_RETRY: {
    fps: 'not measured', risk: 'safe', why: 'On: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'Retries a failed texture allocator make instead of giving up for the session.',
    detail: 'Adapted from larpcity 47207067 (PR #4950, saurabhbhoir456; co-authored vanya890, GPL-3.0-or-later): a failed D3D12MA allocator make is retried after an exponential backoff from 1 to 60 seconds instead of being cached as none for the run, and a placed-texture miss while the allocator is not ready is left unsettled for a later frame. A concurrent ask waits for the make already in flight and shares its result, as before. Default on in the layer; a "0" or "off" line restores the old permanent cache. Failure path and concurrent first asks; not measured on hardware. No shader-cache impact.',
  },
  LARP_DESCRIPTOR_HEAP_RETRY: {
    fps: 'not measured', risk: 'watch', why: 'Off by default: opt-in retry for a failed descriptor heap make.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'Retries a failed descriptor heap make instead of giving up for the session.',
    detail: 'Adapted from larpcity PR #4942 (saurabhbhoir456, GPL-3.0-or-later; unmerged upstream, not cherry-picked): a failed host descriptor heap make is retried after an exponential backoff from 1 to 60 seconds instead of being cached as none for the run, queued descriptor writes are replayed into the made heap, and the pending queue is bounded. A concurrent ask waits for the make in flight and shares its result, as before. Default off in the layer; only an explicit 1, on, true or yes turns it on, and anything else restores the old permanent cache exactly. Failure path only; not measured on hardware. No shader-cache impact.',
  },
  LARP_TEX_BLOCK_STREAMING: {
    fps: 'not measured', risk: 'watch', why: 'On: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'Bigger texture heaps on 16 GB cards, fewer stalls, more video memory.',
    detail: 'Bigger texture streaming heaps on 16 GB cards (fewer stalls). Risk low, uses more VRAM. From kit 4, on by default in the build; a "0" line turns it off. Not measured on hardware.',
  },
  LARP_UPLOAD_ARENA_SHARED: {
    fps: 'not measured', risk: 'watch', why: 'On: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'Texture upload buffers are shared and made ahead, fewer stalls when aiming.',
    detail: 'Texture upload buffers shared and made ahead (also the _AHEAD switch), fewer stalls when aiming. Risk low to medium. From kit 4, on by default in the build; a "0" line turns it off. Not measured on hardware.',
  },
  LARP_PRELOAD_NO_DEPTH: {
    fps: 'not measured', risk: 'safe', why: 'On: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'Shadow pipelines stay loaded from the start, so the start is longer.',
    detail: 'Shadow pipelines stay loaded from startup. Risk low, longer start and more RAM. From kit 4, on by default in the build; a "0" line turns it off. Not measured on hardware.',
  },
  LARP_ALIAS_FLOAT_SPLIT: {
    fps: 'not measured', risk: 'safe', why: 'On: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'fixes a glitch',
    simple: 'Fixes a blue fringe along shorelines.',
    detail: 'Fixes the shoreline blue fringe. Risk low. From kit 4, on by default in the build; a "0" line turns it off. Not measured on hardware.',
  },
  LARP_MIPS_READ_POOL: {
    fps: 'not measured', risk: 'safe', why: 'On: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'Reuses texture read buffers instead of making new ones.',
    detail: 'Reuses texture read buffers. Risk low. From kit 4, on by default in the build; a "0" line turns it off. Not measured on hardware.',
  },
  LARP_TEXTURE_ALLOC_INFO_CACHE: {
    fps: 'not measured', risk: 'safe', why: 'On: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'Remembers texture size answers from the driver.',
    detail: 'Caches texture size answers from the driver. Risk low. From kit 4, on by default in the build; a "0" line turns it off. Not measured on hardware.',
  },
  LARP_ASYNC_RESIDENT: {
    fps: 'not measured', risk: 'watch', why: 'On: a fix or small saving from upstream.',
    speed: 'meh', picture: 'meh', pictureText: 'pop-in or flicker if wrong',
    simple: 'Makes new textures resident off the frame. Can pop in or flicker if wrong.',
    detail: 'New textures made resident on the paging queue, off the frame. MEDIUM risk: the riskiest of this kit, pop-in or flicker if it goes wrong. From kit 4, on by default in the build; a "0" line turns it off. Not measured on hardware.',
  },
  LARP_GPU_DETILE: {
    fps: 'not measured', risk: 'watch', why: 'On: a fix or small saving from upstream.',
    speed: 'meh', picture: 'meh', pictureText: 'check textures',
    simple: 'Big compressed textures are untiled on the graphics card, not the CPU.',
    detail: 'Big compressed textures detiled on the GPU, not the CPU. Risk medium, needs a visual check. From kit 4, on by default in the build; a "0" line turns it off. Not measured on hardware.',
  },
  LARP_ICACHE_FLUSH: {
    fps: 'not measured', risk: 'safe', why: 'On: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'Flushes the CPU code cache after the layer patches code.',
    detail: 'Flushes the CPU instruction cache after patching code. No stated risk. From kit 4, on by default in the build; a "0" line turns it off. Not measured on hardware.',
  },
  LARP_CRASH_RECORD: {
    fps: 'not measured', risk: 'safe', why: 'Preserves complete reports when several threads fail at the same time.',
    speed: 'meh', ...SAME,
    simple: 'Write each crash report and its header together.',
    detail: 'On Wine, another writer can reuse the same end of the file. The layer tries to coordinate appends for up to 100 ms, then makes a best-effort write. Turning this off restores separate writes.',
  },
  LARP_CRASH_STDERR_SAFE: {
    fps: 'not measured', risk: 'safe', why: 'On: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'A crash report always reaches the crash log.',
    detail: 'The crash report always reaches the crash log. No stated risk. From kit 4, on by default in the build; a "0" line turns it off. Not measured on hardware.',
  },
  LARP_CRASH_REGS: {
    fps: 'not measured', risk: 'safe', why: 'On: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'The crash log shows code bytes and memory near the registers.',
    detail: 'The crash log shows instruction bytes and memory near registers. No stated risk. From kit 4, on by default in the build; a "0" line turns it off. Not measured on hardware.',
  },
  LARP_SETTINGS_BOM: {
    fps: 'not measured', risk: 'safe', why: 'On: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'Settings files saved with a byte order mark read correctly.',
    detail: 'Settings files saved with a BOM read correctly. No stated risk. From kit 4, on by default in the build; a "0" line turns it off. Not measured on hardware.',
  },
  LARP_WHEEL_KEYS_LB: {
    fps: 'not measured', risk: 'safe', why: 'On: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'On keyboard and mouse, tab and q switch the weapon wheel in a car.',
    detail: 'KB/M: Tab + Q switches the weapon wheel in a car. No stated risk. From kit 4, on by default in the build; a "0" line turns it off. Not measured on hardware.',
  },
  LARP_WHEEL_ANCHOR_ACTIVE: {
    fps: 'not measured', risk: 'watch', why: 'On by default: creation of the wheel mappings waits for a live on-foot context (the old code could anchor them to a loading-screen context for the whole session); if INPUT_JUMP is never active in some setup, the wheel mappings are not created there.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'Mouse-wheel weapon switching should work on foot after loading, not stay dead from the loading screen.',
    detail: 'On by default (unset; read once; from VODKA pull request 2840, skuza-oss/vodka, GPL-3.0-or-later): the PC-only INPUT_NEXT_WEAPON / INPUT_PREV_WEAPON mappings for mouse-wheel switching are created once, anchored to an INPUT_JUMP mapping. The old scan took the first inactive INPUT_JUMP mapping when no active one existed, which can be a transient loading-screen context the mappings then never leave. On, only an active INPUT_JUMP mapping anchors creation, so it waits until control is live; 0 or off restores the old scan exactly (first inactive held, a later active one still wins). Needs LARP_NATIVE_ACTIONS with the wheel on. Upstream calls this a likely cause from log timing, not confirmed; not tested in game here yet, no shader-cache impact.',
  },
  LARP_LEAN_GAMEPLAY_CAM: {
    fps: 'not measured', risk: 'safe', why: 'On: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'The lean keys only work in the gameplay camera.',
    detail: 'KB/M: lean keys only in the gameplay camera. Risk low, a matter of feel. From kit 4, on by default in the build; a "0" line turns it off. Not measured on hardware.',
  },
  LARP_PROMPTS_PAD: {
    fps: 'not measured', risk: 'safe', why: 'On: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'Choosing pad for button prompts shows the stock Xbox prompts.',
    detail: 'LARP_PROMPTS=pad means stock Xbox prompts. No stated risk. From kit 4, on by default in the build; a "0" line turns it off. Not measured on hardware.',
  },
  LARP_ACHIEVEMENTS: {
    fps: 'not measured', risk: 'safe', why: 'On: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'Offline achievement progress is kept in a text file.',
    detail: 'Offline achievement progress kept in achievements.txt. No stated risk. From kit 4, on by default in the build; a "0" line turns it off. Not measured on hardware.',
  },
  LARP_ZIPLOGS_DECODE: {
    fps: 'not measured', risk: 'safe', why: 'On: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'The F6 ZIP includes every log and the build info.',
    detail: 'The F6 ZIP (and the _EXTRA ZIP) includes all logs and the build info. No stated risk. From kit 4, on by default in the build; a "0" line turns it off. Not measured on hardware.',
  },
  LARP_VEHICLE_LOG_INFO: {
    fps: 'not measured', risk: 'safe', why: 'On: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'Vehicle seat and camera changes are written to the log.',
    detail: 'Vehicle seat and camera changes logged at info. No stated risk. From kit 4, on by default in the build; a "0" line turns it off. Not measured on hardware.',
  },
  LARP_LIT_TILES: {
    fps: 'not measured', risk: 'safe', why: 'On: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'lighting covers the edge',
    simple: 'Keeps lighting right to the edge of an ultrawide screen at native.',
    detail: 'Native or DLAA at 5120x1440: render width held to 4096 so lighting covers the right edge (DLSS Quality unaffected). From kit 5, on by default in the build; a "0" line turns it off. Not measured on hardware.',
  },
  LARP_DSTORAGE_LEN_ONCE: {
    fps: 'not measured', risk: 'safe', why: 'On: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'Streaming asks for a file\'s length once instead of on every read.',
    detail: 'Streaming asks a file\'s length once, not every read. No stated risk. From kit 5, on by default in the build; a "0" line turns it off. Not measured on hardware.',
  },
  LARP_UPLOAD_EPOCH: {
    fps: 'not measured', risk: 'safe', why: 'On: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'The texture upload byte count stays right when a buffer is released.',
    detail: 'Texture upload byte count stays right across a release. Risk low. From kit 5, on by default in the build; a "0" line turns it off. Not measured on hardware.',
  },
  LARP_PANIC_RECOVER: {
    fps: 'not measured', risk: 'safe', why: 'On: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'A failure while making one shader fails only that shader, not the game.',
    detail: 'A crash inside shader translation or pipeline making fails that one shader instead of hanging the game. Risk low. From kit 5, on by default in the build; a "0" line turns it off. Not measured on hardware.',
  },
  LARP_BLAS_BUFFERS_ONCE: {
    fps: 'not measured', risk: 'safe', why: 'On: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'Fewer reference count calls while building ray tracing data.',
    detail: 'Fewer refcount calls building ray tracing arrays. Risk low. From kit 5, on by default in the build; a "0" line turns it off. Not measured on hardware.',
  },
  LARP_DOT4_I8: {
    fps: 'not measured', risk: 'safe', why: 'On: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'fixes a glitch',
    simple: 'Translates two int8 dot instructions instead of refusing the shader.',
    detail: 'Translates two int8 dot instructions instead of refusing the shader. Risk low, and the shader cache rebuilds. From kit 5, on by default in the build; a "0" line turns it off. Not measured on hardware.',
  },
  LARP_WARM_MANIFEST_LCITY: {
    fps: 'faster starts', risk: 'safe', why: 'On: a fix or small saving from upstream.',
    speed: 'good', picture: 'good', pictureText: 'same',
    simple: 'Changing panel, display or host speed settings no longer throws away the fast start list.',
    detail: 'Launcher and host runtime switches keep the warm manifest. From larpcity 729379e1 and 79b713e0. On by default in the build; a "0" line restores the old behaviour. Ported and type-checked, not measured on hardware yet.',
  },
  LARP_WORLD_LOAD_HIGH_CAP: {
    fps: 'not measured', risk: 'watch', why: 'On: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'On PCs with 32 GiB or more RAM, more world loading pipelines stay ready.',
    detail: 'Raises the world load keep cap to 2048 or 4096 only with enough commit headroom and physical RAM. From larpcity 79b713e0. On by default in the build; a "0" line restores the old 1024 ceiling. Only matters with LARP_KEEP_WORLD_LOAD on. Ported and type-checked, not measured on hardware yet.',
  },
  LARP_CONSOLE_ORDERLY: {
    fps: 'no change', risk: 'safe', why: 'On: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'Pressing Ctrl+C or closing the console saves queued saves before the game ends.',
    detail: 'Console close drains queued saves, then releases the pads. From larpcity 6d00aae1, adapted (this build has no crash marker). On by default in the build; a "0" line restores the pad only release. Ported and type-checked, not measured on hardware yet.',
  },
  LARP_WARM_MANIFEST_ALIAS: {
    fps: 'not measured', risk: 'safe', why: 'On: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'Changing the alias share switch keeps the fast start list.',
    detail: 'Flipping LARP_ALIAS_SHARE keeps the warm manifest. No stated risk. From kit 5, on by default in the build; a "0" line turns it off. Not measured on hardware.',
  },
  LARP_DIRECT_BITCODE: {
    fps: 'not measured', risk: 'safe', why: 'On: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'A faster shader writer that makes the same output.',
    detail: 'Faster shader writer with identical output. No stated risk. From kit 5, on by default in the build; a "0" line turns it off. Not measured on hardware.',
  },
  LARP_FMA_SPLIT: {
    fps: 'not measured', risk: 'safe', why: 'On: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'fixes a glitch',
    simple: 'Fixes hard square blocks in shadows on NVIDIA cards.',
    detail: 'Fixes hard 16x16 shadow blocks on NVIDIA (a fused multiply-add split). Risk low, and the shader cache rebuilds once. From kit 12-13, on by default in the build; a "0" line turns it off. Not measured on hardware.',
  },
  LARP_D3D_BG_IDLE: {
    fps: 'not measured', risk: 'watch', why: 'On: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'The driver\'s background shader threads run at idle priority.',
    detail: 'The driver\'s background shader compile threads at idle priority. MEDIUM risk: Vodka hit a 3.9 s stall when lowering this priority. From kit 12-13, on by default in the build; a "0" line turns it off. Not measured on hardware.',
  },
  LARP_PERMLANE_LANES: {
    fps: 'not measured', risk: 'safe', why: 'On: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'fixes a glitch',
    simple: 'Fixes the permlane lane shuffle step in shaders.',
    detail: 'Translator fix for v_permlane. Risk low, and the shader cache rebuilds. From kit 12-13, on by default in the build; a "0" line turns it off. Not measured on hardware.',
  },
  LARP_MENU_FAST_PAINT: {
    fps: 'not measured', risk: 'safe', why: 'On: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'The F10 menu draws faster.',
    detail: 'The F10 menu paints faster (upstream says 3.5x at 4K, not measured here). No stated risk. From kit 12-13, on by default in the build; a "0" line turns it off. Not measured on hardware.',
  },
  LARP_COMPARE_COALESCE: {
    fps: 'not measured', risk: 'safe', why: 'On: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'Fewer small graphics jobs when a buffer write is split.',
    detail: 'Fewer GPU compare dispatches for split buffer writes. Risk low. From kit 12-13, on by default in the build; a "0" line turns it off. Not measured on hardware.',
  },
  LARP_LOOP_EXIT: {
    fps: 'not measured', risk: 'safe', why: 'On: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'Shader loops end cleanly at their limit on every card.',
    detail: 'Shader loops exit cleanly at their limit on every card (it was AMD only). Risk low, and shaders retranslate once. From kit 6, on by default in the build; a "0" line turns it off. Not measured on hardware.',
  },
  LARP_JOIN_EDGES: {
    fps: 'not measured', risk: 'safe', why: 'On: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'Drops empty blocks from translated shaders.',
    detail: 'Drops empty blocks from translated shaders (it was AMD only). Risk low. From kit 6, on by default in the build; a "0" line turns it off. Not measured on hardware.',
  },
  LARP_VODKA_SHADERS: {
    fps: 'not measured', risk: 'safe', why: 'On: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'Reads replacement shader files when the replace folder has any.',
    detail: 'Reads Vodka replacement shader files if any are in the replace folder. No risk if the folder has none. From kit 6, on by default in the build; a "0" line turns it off. Not measured on hardware.',
  },
  LARP_NARROW_INDIRECT: {
    fps: 'not measured', risk: 'watch', why: 'On: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'Indirect draw waits stop covering all compute work. A speed lever to test.',
    detail: 'Indirect draw barriers stop widening to all compute work. MEDIUM risk, A/B it as an FPS lever. From kit 6, on by default in the build; a "0" line turns it off. Not measured on hardware.',
  },
  LARP_CARDED_FIRST: {
    fps: 'not measured', risk: 'safe', why: 'On: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'Fixes a crash and a race by copying before publishing.',
    detail: 'Crash and race fix: the copy is listed before it is published. Risk low. From kit 6, on by default in the build; a "0" line turns it off. Not measured on hardware.',
  },
  LARP_SPARSE_UNMAP_ORDER: {
    fps: 'not measured', risk: 'safe', why: 'On: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'Fixes a race when streamed geometry is unmapped.',
    detail: 'Race fix for streamed geometry unmaps. Risk low. From kit 6, on by default in the build; a "0" line turns it off. Not measured on hardware.',
  },
  LARP_BARRIER_RANGE: {
    fps: 'not measured', risk: 'safe', why: 'On: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'Fixes a barrier range that could wrap around.',
    detail: 'Barrier subresource range fix (no wrap). Risk low. From kit 6, on by default in the build; a "0" line turns it off. Not measured on hardware.',
  },
  LARP_RECT_PIECE_LIVE: {
    fps: 'not measured', risk: 'safe', why: 'On: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'fixes a glitch',
    simple: 'Fixes rectangles that read from a reused data block.',
    detail: 'Fix for rectangle vertices read from a reused stream block. Risk low. From kit 6, on by default in the build; a "0" line turns it off. Not measured on hardware.',
  },
  LARP_ROOT_CBV_ZEROS: {
    fps: 'not measured', risk: 'safe', why: 'On: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'Unset constant views read zeros instead of old data.',
    detail: 'Unset root constant views read zeros instead of stale data. Risk low. From kit 6, on by default in the build; a "0" line turns it off. Not measured on hardware.',
  },
  LARP_ROOT_BIND_VALID: {
    fps: 'not measured', risk: 'watch', why: 'On: upstream correctness fix; a draw whose backing is missing is dropped instead of reading stale data.',
    speed: 'meh', picture: 'meh', pictureText: 'could hide a draw',
    simple: 'Draws with no live constant backing stop instead of reading old constants.',
    detail: 'Zero or misaligned root constant addresses, a GPU-owned range with no card copy, and a missing stride or shift heap table stop the draw instead of leaving the previous root argument in place. Risk low, but a missing draw is possible where the old build read stale data. From VODKA pull request 2843, on by default in the build; a "0" line turns it off. Not measured on hardware.',
  },
  LARP_PAGER_EPOCH: {
    fps: 'not measured', risk: 'safe', why: 'On: a full memory release counts once for every waiter size.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'Small memory waits are woken by a full release, counted once.',
    detail: 'A release covering every slot size advances every smaller waiter epoch once through the shared last-size counter, instead of counting that release twice for partial-size waiters. Risk low. From VODKA pull request 2858, on by default in the build; a "0" line turns it off. Not measured on hardware.',
  },
  LARP_VIEW_CUT: {
    fps: 'not measured', risk: 'watch', why: 'On: a fix or small saving from upstream.',
    speed: 'meh', picture: 'meh', pictureText: 'could hide a draw',
    simple: 'Vertex and index views are cut to their real size.',
    detail: 'Vertex and index views are cut to their real size, and an empty index view drops the draw. Risk low, but it could hide a draw. From kit 6, on by default in the build; a "0" line turns it off. Not measured on hardware.',
  },
  LARP_RECORD_PRIORITY: {
    fps: 'not measured', risk: 'watch', why: 'On: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'List recording threads run at top priority, may starve other threads.',
    detail: 'List recording threads at top priority (clancy claims +11% in a 4-core mode, not measured here). MEDIUM risk, it may starve other threads. From kit 6, on by default in the build; a "0" line turns it off. Not measured on hardware.',
  },
  LARP_TARGETED_BARRIERS: {
    fps: 'not measured', risk: 'risky', why: 'Off: the game crashed soon after start with it on.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'Copy waits and barriers cover only their own buffers. Off: it crashed the game here.',
    detail: 'Copy waits and UAV barriers scoped to their buffers (larpcity PR 3569 via LarpRTX). On in the build; the usual script turns it off with 0 since 12-13: with it on the game crashed about 18 s after start, 8 of 8 runs. LarpRTX ships it off too.',
  },
  LARP_WINDOW_CLEAR_OF_TAKEN: {
    fps: 'not measured', risk: 'safe', why: 'On: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'Memory windows stay clear of buffers the graphics card owns.',
    detail: 'Memory windows clamped clear of GPU-owned buffers, taken sub-ranges left out of window copies, and windows retired when a buffer is taken over them (larpcity PR 392, CNF Inevitable Build 1.0.17). Risk low. From kit 6, on by default in the build; a "0" line turns it off. Not measured on hardware.',
  },
  LARP_FAST_FP: {
    fps: 'not measured', risk: 'watch', why: 'On: a fix or small saving from upstream.',
    speed: 'meh', picture: 'meh', pictureText: 'may change',
    simple: 'Turns on fast math flags in shaders. The likeliest speed lever of its kit.',
    detail: 'Vodka fast-math flags on shaders (it was the opt-in LARP_SHADER_FAST=1). The comment calls it the likeliest FPS lever in its kit, and it can change the picture. From kit 7a, on by default in the build; a "0" line turns it off. Not measured on hardware.',
  },
  LARP_FEED_OUTSIDE_FAST: {
    fps: 'not measured', risk: 'safe', why: 'On: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'A faster path for heap writes outside card ranges.',
    detail: 'Heap feed fast path for writes outside card ranges (funk-larp). Risk low. From kit 7a, on by default in the build; a "0" line turns it off. Not measured on hardware.',
  },
  LARP_PIPELINE_WAIT_MS: {
    fps: 'not measured', risk: 'safe', why: 'On: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'How long a frame waits for pipelines to build.',
    detail: 'How long a frame may wait for pipeline builds. The script lists it with the other kit 7a defaults (8 in the line\'s note); 0 turns it off. From kit 7a, on by default in the build; see the line in the script. Not measured on hardware.',
  },
  LARP_DSTORAGE_STAGING_MB: {
    fps: 'not measured', risk: 'safe', why: 'On: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'Size of the streaming staging buffer.',
    detail: 'Size of the streaming staging buffer (48 in the line\'s note). 0 turns it off. One of the kit 7a defaults. From kit 7a, on by default in the build; see the line in the script. Not measured on hardware.',
  },
  LARP_XMA_HOLD_MS: {
    fps: 'not measured', risk: 'safe', why: 'On: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'How long the audio decoder holds before it plays.',
    detail: 'How long the XMA audio decoder holds (120 in the line\'s note). 0 turns it off. One of the kit 7a defaults. From kit 7a, on by default in the build; see the line in the script. Not measured on hardware.',
  },
  LARP_HITCH_MS: {
    fps: 'not measured', risk: 'safe', why: 'On: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'Logs what a long frame spent its time on. 0 turns it off.',
    detail: 'Logs what a long frame spent its time on, from 65 ms by default. 0 = off. From kit 4, on by default in the build; see the line in the script. Not measured on hardware.',
  },
  LARP_CRASH_DUMP: {
    fps: 'not measured', risk: 'safe', why: 'On: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'How big a crash dump is. Small by default, full or none.',
    detail: 'Minidump on a crash, small by default (about 250 MB, newest 3 kept). Full = full dump, 0 = none. From kit 5, on by default in the build; see the line in the script. Not measured on hardware.',
  },
  LARP_CRASH_DUMP_OUT_OF_PROCESS: {
    fps: 'not measured', risk: 'watch', why: 'On by default: a crash cannot hang the game while its dump never ends.',
    speed: 'meh', ...SAME,
    simple: 'The crash dump is written by a second copy of the program.',
    detail: 'From larpcity PR #6904 by gamingwithhomie (GPL-3.0-or-later), adapted: at a crash, the parked dump thread starts this same program again with a hidden subcommand and that copy writes the dump from outside, so a lock a stopped thread holds cannot stall the dump forever; the copy serves only another instance of this same program, gives up at the same limits and then ends the crashed process, and the dump is named whole only when the copy ended cleanly with a file. Under Wine, if the copy cannot start, or with a "0" line, the dump is written inside the game as before. The approved fix round gives the copy its own copy of the exception to read, starts no dump it could not end, and keeps a dump file it could not look at instead of deleting it. Unit-tested; not measured on this PC yet, no shader-cache impact.',
  },
  LARP_HEAP: {
    fps: 'not measured', risk: 'safe', why: 'On: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'Which memory allocator the layer uses. mimalloc by default.',
    detail: 'The layer allocator, mimalloc by default. System = the OS heap. From kit 7a, on by default in the build; see the line in the script. Not measured on hardware.',
  },
  LARP_KEY_STRENGTH: {
    fps: 'no change', risk: 'safe', why: 'On at 100: a full press, as before. Lower it for analog throttle and brake.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'Lets keys and mouse buttons press the triggers partway, for analog throttle and brake.',
    detail: 'From Darner (commits 7ddf6d7 and de4dd7a, merged in b60715f; trustno1-coder, GPL-3.0-or-later): LARP_KEY_STRENGTH sets how hard keys and mouse buttons press LT and RT, 1 to 100 percent. 100 is a full press as before; unset, 0 or off is also full. With LARP_KEYBOARD_DRIVING, MoveUp (W) is gas (RT) and MoveDown (S) is brake and reverse (LT), so 60 gives 60 percent throttle. Real pads, menu clicks and the map wheel are not scaled. A taste setting, not measured on hardware; no shader-cache impact.',
  },
  LARP_FULL_REFLECTIONS: {
    fps: 'not measured', risk: 'safe', why: 'Off: an opt-in picture quality setting from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'sharper reflections',
    simple: 'Trace reflections at full detail at every quality level.',
    detail: 'Off by default. Traces ray-traced reflections on the full grid at every quality level, as the title Ultra preset does. Costs GPU time; not measured on this rig yet.',
  },
  LARP_MNK_TOLERANT: {
    fps: 'no change', risk: 'safe', why: 'On: a fix or small saving from upstream.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'Keep keyboard and mouse on past one bad bindings.ini line.',
    detail: 'On by default. At startup one unreadable line in bindings.ini no longer turns the direct keyboard and mouse layout off; readable keys of an action list are kept. A file that says Enabled off stays off. Set to 0 for the old strict parser.',
  },
  LARP_SAMPLER_UPSCALER_BIAS: {
    fps: 'no change', risk: 'safe', why: 'On: keeps the title upscaler bias on material textures.',
    speed: 'meh', picture: 'good', pictureText: 'sharper textures',
    simple: 'Keep the title upscaler LOD bias on material textures.',
    detail: 'On by default. Adds the title second LOD bias word to material samplers, keeping fine detail when upscaling as the title asks. Off ignores that word and looks softer. Runtime-only in the warm manifest; no shader cache change.',
  },
  LARP_RR_CAMERA_RH: {
    fps: 'not measured', risk: 'safe', why: 'Off: an opt-in camera convention A/B check.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'Use a right-handed RR camera matrix sanity check.',
    detail: 'Off by default. Converts the left-handed WorldToView and ViewToClip pair by diag(1, 1, -1, 1), algebraically equivalent, for A/B testing. No title data or shader change.',
  },
  LARP_RR_DECODE_RING: {
    fps: 'not measured', risk: 'safe', why: 'On: bounded RR guide output ring sized by VRAM and render size.',
    speed: 'meh', picture: 'good', pictureText: 'same',
    simple: 'Keep several RR guide output sets sized by VRAM and render size.',
    detail: 'On by default. A VRAM and render-size gated output ring for RR guide decode: one set on 12 GiB or less or 4K on 16 GiB, two on 16 GiB below 4K, three on larger cards below 4K. Transient allocation failures fall back for the frame without latching RR broken. Set to 0 for the old single set.',
  },
  LARP_VRAM_PRESSURE: {
    fps: 'not measured', risk: 'watch', why: 'On: adapts streamed texture detail under sustained VRAM pressure.',
    speed: 'meh', picture: 'meh', pictureText: 'may lower detail under pressure',
    simple: 'Lower streamed texture detail under sustained VRAM pressure.',
    detail: 'On by default. A streaming pressure state machine lowers texture detail under sustained allocation refusals, over-target or over-budget use, with hysteresis and recovery. Off keeps every band at texture detail. Not measured on this rig yet.',
  },
}

/** switches with no measurement: a plain sentence, and a fix where reading the comment alone
 * would grade them wrong. no numbers here. */
export const PLAIN: Record<string, Partial<Impact>> = {
  LARP_RESOLUTION: { simple: 'The output size used on the next launch. A smaller size with the same shape can reduce GPU work.' },
  LARP_CARD_WAIT_WATCH: { simple: 'Writes a log line when the graphics card makes the game wait long. Logging only.' },
  LARP_ALIAS_SHARE: { simple: 'Packs some texture copies together to save video memory.' },
  LARP_KEPT_MIPS_MB: { simple: 'Caps how much texture detail is kept in video memory, so the card does not run out.' },
  LARP_STALL_S: { fps: 'not measured', speed: 'meh', simple: 'Writes a report when the game hangs for a few seconds. Logging only.' },
  LARP_LONG_FRAME_MS: { simple: 'Writes a log line for each very slow frame. Logging only.' },
  LARP_AUDIO_LOCK: { simple: 'Keeps the game\'s sound memory loaded, against crackle in long sessions.' },
  LARP_MEM_ACCOUNT: { simple: 'Logs graphics card memory use while it is over the target. Logging only.' },
  LARP_FULLSCREEN: { simple: 'Runs the game as a borderless window over the whole monitor.' },
  LARP_HDR: { picture: 'good', pictureText: 'HDR', simple: 'Turns on HDR output when Windows HDR is on, for brighter highlights.' },
  LARP_HDR_PAPER_WHITE: { simple: 'How bright menus and the HUD are in HDR.' },
  LARP_RAY_TRACING: { pictureText: 'less ray tracing', simple: 'Off turns all ray tracing off for speed. Lighter turns off ray traced moving shadows and keeps ray traced lighting.' },
  LARP_RT_FAST_TRACE: { simple: 'Builds ray tracing data so it is quicker to trace. Same picture.' },
  LARP_F16_NATIVE: { picture: 'good', pictureText: 'same, bit exact', simple: 'Shorter shader code with the exact same result.' },
  LARP_MESH_EXACT: { simple: 'Mesh shaders tell the card their real sizes instead of the maximum.' },
  LARP_WEATHER_FIX: { simple: 'Makes weather and seasons change again.' },
  LARP_RAIN_FIX: { simple: 'Makes rainy weather actually rain, without a hitch.' },
  LARP_BUFFER_AHEAD: { simple: 'Prepare buffer copies early to reduce work during a draw.' },
  LARP_HEAP_AHEAD: { simple: 'Reserve space for upcoming buffers. Preparing buffer views is a separate setting.' },
  LARP_COPY_SLABS: { simple: 'Part of the extras pack: how memory copies are grouped. Verify is the proven value.' },
  LARP_ONE_MAKER: { simple: 'Part of the extras pack: one thread makes resources. Goes with copy slabs.' },
  LARP_VIEW_SHAPES: { simple: 'Part of the extras pack: reuses resource view shapes.' },
  LARP_RECORD_SIDE: { simple: 'Part of the extras pack: records GPU commands on a side thread.' },
  LARP_RECORD_SIDE_PARTS: { simple: 'Part of the extras pack: which parts the side thread records first.' },
  LARP_VIEW_FINISH_GUARD: { simple: 'Skips a missing entry instead of crashing.' },
  LARP_HEAPFEED_PRUNE: { simple: 'Skips memory copies that a later copy replaces anyway.' },
  LARP_HEAP_LOCK_ALLOC: { simple: 'Heap copies whose views share one range need no tree nodes in span tracking.' },
  LARP_UPSCALER_SCALE: { pictureText: 'upscaled', simple: 'How much the picture is upscaled. 0.5 is the fast Performance choice.' },
  LARP_WIDE_FILLS: { simple: 'Groups small memory fills on the CPU instead of doing them one by one.' },
  LARP_TEXTURE_AT_CACHE: { simple: 'Each thread remembers texture lookups, so the CPU does less work.' },
  LARP_KEEP_DRAWN_PIPELINES: { simple: 'Prepares the shaders the game drew before while you are in the menu.' },
  LARP_QUAD_VARIANT_WAIT: { simple: 'Waits for some special shaders instead of drawing with the basic one meanwhile.' },
  LARP_SHADER_REPLACE: { picture: 'meh', pictureText: 'may change', simple: 'Which set of rewritten shaders the game loads.' },
  LARP_STREAMLINE_DIR: { simple: 'Where the NVIDIA Streamline files are, for frame generation.' },
  LARP_FRAME_GENERATOR: { simple: 'Which path makes the in-between frames. Streamline is the newer one.' },
  LARP_LOG: { simple: 'How much goes into the log file. For finding problems.' },
  LARP_CACHE_DIR: { picture: 'good', pictureText: 'same', simple: 'The folder for the shader cache, so the game starts faster next time.' },
  LARP_DATA_DIR: { simple: 'The folder for your saves and settings.' },
  LARP_FRAME_RATE: { simple: 'The frame rate cap the launcher sets.' },
  LARP_DLSS_PATH: { simple: 'The folder with the DLSS files.' },
  LARP_FSR_PATH: { simple: 'The folder with the FSR files.' },
  LARP_SAVE_WRITER: { risk: 'watch', speed: 'meh', simple: 'Times inline save commits, or writes saves on a layer writer thread. Experimental: back up saves first.' },
  LARP_RT_REFIT_LEASE: { picture: 'good', pictureText: 'RT shadows stay', simple: 'Builds ray-tracing refits that do not fit in place in layer memory, so vehicle RT shadows stay.' },
  LARP_RR_KEEP_LARGER_GBUFFER: { risk: 'watch', picture: 'good', pictureText: 'RR stays on', simple: 'Stops a brief smaller G-buffer bind (like in a pause menu) from knocking Ray Reconstruction back to Super Resolution for a moment.' },
  LARP_SMALL_CARD_HEAPS: { simple: 'Uses 32 MiB card heaps and tighter spares to cut memory churn on 8 GB and smaller cards.' },
  LARP_SOFT_RT: { picture: 'good', pictureText: 'ray correct', simple: 'Runs ray walks in software for cards without hardware ray tracing. Slower, but ray correct.' },
  LARP_ALLOW_NO_RT: { simple: 'Runs on a card below ray-tracing tier 1.1 instead of exiting with code 78; ray-traced programs are skipped.' },
  LARP_WATER_CLEAR: { picture: 'good', pictureText: 'fewer water glitches', simple: 'Clears the water simulation targets where the title clears them, for cleaner water.' },
  LARP_ANISOTROPY: { simple: 'Raises the minimum filtering level for textures that already use anisotropy. Try roads at a shallow angle. Original keeps the settings chosen by the game. Higher values may cost GPU time.' },
  LARP_SAMPLER_POINT_1X: { picture: 'good', pictureText: 'same as console', simple: 'Keeps a console point sampler at 1x anisotropy a true point tap, not a filtered one.' },
  LARP_VIEW_SLACK: { picture: 'good', pictureText: 'fewer sky squares', simple: 'Lets typed buffer views reach 4096 bytes past their count, still clamped to the host copy.' },
  LARP_KEPT_OVER_DROP: { simple: 'Drops kept mip textures oldest first while card use is over target, at most 64 MiB a frame.' },
  LARP_TEX_MEDIUM_KB: { simple: 'Textures up to this size get medium heaps of their own. 0 puts them with the large ones.' },
  LARP_FRAME_WARP: {
    risk: 'watch',
    simple: 'Experimental Reflex 2 Frame Warp: warps the picture to newer look input, also alongside Streamline frame generation (on by default). Needs RTX and your own nvngx_latewarp.dll.',
    detail: 'Off by default. Adapted from Vodka v0.7.2 (GPL-3.0-or-later): NVIDIA Reflex 2 Frame Warp through NGX Feature 15 (nvngx_latewarp.dll), with the runtime DLL user-supplied in bin\\dlss, bin\\streamline or LARP_FRAME_WARP_DLL. Runs alongside Streamline frame generation by default; LARP_FRAME_WARP_WITH_FG=0 rolls back to FG-off only, and the layer\'s own NGX/FSR/MVFG generators do not warp. The layer leaves the picture untouched when the file is missing or the switch is off. Camera look latency only, not an FPS gain; NVIDIA RTX cards only, not AMD.',
  },
  LARP_FRAME_WARP_WITH_FG: {
    risk: 'watch',
    simple: 'Frame Warp also runs when Streamline frame generation is on. On by default; set 0 to roll back to FG off only.',
    detail: 'On by default (unset, read at launch; restart to change): the warped HUD-less picture is what Streamline DLSS-G is tagged with, so warp and generated frames agree on whole frames (menus, centred planes and exposure-active presents stay unwarped). LARP_FRAME_WARP_WITH_FG=0 (or off/false/no) rolls back to warping only with frame generation off; unrecognised values keep it on. The layer\'s own NGX/FSR/MVFG generators do not warp either way. Camera look latency only; nvngx_latewarp.dll still required for Frame Warp itself.',
  },
  LARP_FRAME_WARP_FG_FIELD: {
    risk: 'watch',
    simple: 'On by default: DLSS-G gets the warped picture plus a rotation distortion field.',
    detail: 'On by default (tomk134/vodka-fw build 5; read at launch, restart to change): Streamline DLSS-G receives the warped HUD-less picture plus a rotation distortion field tagged additionally, so its depth, motion vectors and camera agree with the warped picture; a field creation or tag failure leaves DLSS-G unwarped until a resize (Causeway fallback, unchanged). Only for a rotation about the eye: the field path forces the orbit radius to 0, so if you raise LARP_FRAME_WARP_ORBIT above 0 while FG is on, set this to 0 to keep the old orbit warp under FG (0, off, false or no gives the exact old un-fielded warped picture; the direct, non-FG path is unaffected; the default ORBIT 0 does not conflict). Needs Frame Warp with the FG combo on (LARP_FRAME_WARP_WITH_FG); see LARP_FRAME_WARP.',
  },
  LARP_FRAME_WARP_FG_ALIGN: {
    risk: 'watch',
    simple: 'On by default: DLSS-G gets the warped camera depth, motion vectors and constants, so generated frames step evenly through the warp.',
    detail: 'On by default (unset, VODKA pull request 2746 from skuza-oss/vodka, adapted from tomk134/vodka-fw Build 30; GPL-3.0-or-later; read at launch, restart to change): with Streamline DLSS-G and Frame Warp on, the warp is decided before the frame constants (plan_warp) and DLSS-G is given the warped camera: its axes and position, clip matrices against the camera told for the preceding frame, and depth/motion vectors re-projected to that camera by a new compute pass (framewarp/reproject) tagged in place of the title copies, in the same state and extents; no distortion field is tagged on this path and the warp keeps its translation (LARP_FRAME_WARP_ORBIT applies). 0, off, false or no restores the exact old choice: LARP_FRAME_WARP_FG_FIELD decides (rotation field, or the warped picture with unwarped depth, vectors and camera). Unsupported depth/vector formats, pass or texture creation failures fall back to the field path until the next resize (one warning; a busy descriptor slot leaves that frame unwarped). Menus, centred planes, exposure-active and stretched presents stay unwarped, as before. Needs Frame Warp with the FG combo on (LARP_FRAME_WARP_WITH_FG); see LARP_FRAME_WARP. Not measured on this rig yet; no shader-cache change.',
  },
  LARP_FW_UI_PLANE: {
    risk: 'watch',
    simple: 'On by default: at 4K the HUD gets its own plane, so Frame Warp does not drag the HUD along with the camera.',
    detail: 'On by default (unset, read once at launch; restart to change; from VODKA pull request 2808, skuza-oss/vodka, GPL-3.0-or-later): at a 3840x2160 output the title keeps its separate UI overlay plane instead of baking the HUD into the scene back buffer, and the back-buffer budget grows to carry both sets. A present that still arrives as a single plane is never warped -- on the direct path its pending Frame Warp inputs are drained, and under DLSS-G no warp is planned or tagged -- and the F10 status says single-plane present. 0, off, false or no restores the exact old behaviour: one plane at 4K and warping of single-plane presents. Below 4K the picture is unchanged (the plane was already separate there), and outputs at least 2160 high wider than 16:9 keep their old budget. Not measured on this rig yet; no shader-cache change.',
  },
  LARP_FRAME_WARP_ORBIT: {
    risk: 'watch',
    simple: 'How much of the inferred camera orbit the warp follows. 0 (default) turns in place only.',
    detail: 'Default 0 unless set (tomk134/vodka-fw build 5), read at launch; restart to change. At 0 the warp only turns the picture, so no pixel depends on depth and nothing is uncovered inside the picture beside near things; the character leans with a turn by at most the warp angle until the next real frame. 1 moves the eye around the inferred pivot as Vodka does (values between blend); that uncovers a strip beside near things the runtime has no picture for. Prediction only; camera training is unchanged. Needs LARP_FRAME_WARP.',
  },
  LARP_FRAME_WARP_PITCH: {
    risk: 'watch',
    simple: 'How much foretold stick up/down turn the warp makes. 0 (default) is none.',
    detail: 'Default 0 unless set (tomk134/vodka-fw build 5), read at launch; restart to change. A stick pushed sideways is rarely level, and a levelling third-person camera does not follow what is left of it, so foretold stick pitch pushed the picture up or down by a turn the title never makes (a band with no picture at the top or bottom). At 0 the warp makes no such up/down turn from the stick; left/right and the mouse (including mouse pitch) are unaffected, and a newer view of the title own pitch is not scaled. 1 is the full stick pitch. Needs LARP_FRAME_WARP.',
  },
  LARP_FRAME_WARP_EDGE_PAD: {
    risk: 'watch',
    simple: 'Mirrored margin around the warp inputs for revealed edges. 96 px by default.',
    detail: 'Default 96 output pixels per side unless set (tomk134/vodka-fw build 5), read at launch; restart to change. Where the picture moves away from an edge, the warp otherwise repeats the edge scanline and frame generation smears the strip. The margin is a reflection of the picture own edge (not the scene beyond it), so a revealed strip shows mirrored edge texture instead of streaks and can show mirrored edge objects. Clamped to 256 and aligned to 8. Set 0 for no margin (the pre-existing behaviour and rollback). Needs LARP_FRAME_WARP and a margin the layout accepts; a refused margin falls back to the plain warp and is retried at the next resize instead of staying off all session.',
  },
  LARP_FRAME_WARP_PREDICTOR: {
    risk: 'watch',
    simple: 'Adaptive Frame Warp predictor by default. Legacy rolls back to the exact previous predictor, status wording and trace line.',
    detail: 'On by default when Frame Warp runs (VODKA 58888e2, adapted from tomk134/vodka-fw Build 21 0ede3b2 and the chasmlol calibrator; GPL-3.0-or-later; read at launch, restart to change): the stick lead follows the title camera\'s own measured turn rate instead of a fixed stick gain, slow mouse pans lead by their rate while flicks lead by their counts, warp timing is normalized to the even frame pace, sub-visible leads fade out, and stick reversals stop the lead at once. LARP_FRAME_WARP_PREDICTOR=legacy (also v1, 0, off, false or no) restores the exact previous fixed-gain predictor with its uneased calibrator weights; unset or unrecognised values keep the adaptive predictor. Frame Warp defaults are unchanged (ORBIT 0, PITCH 0, EDGE_PAD 96, with-FG and FG field on); needs LARP_FRAME_WARP. No shader-cache change.',
  },
  LARP_FSR_VERSION: {
    risk: 'safe',
    simple: 'Picks which FSR upscaler version runs on the FSR path. Auto uses the newest offered.',
    detail: 'FSR path only, also when DLSS was picked and fell back to FSR on AMD or Intel. Auto uses the newest the runtime offers (FSR 4 where the card has it, else 3.1). 3, 3.1 and 4.0.2 pick by name; a version the card lacks falls back to newest, and the log line "FSR: upscaler version" names what ran. Does not change FSR frame generation; inert under DLSS. Not measured on AMD here.',
  },
  LARP_FSR_AUTO_EXPOSURE: {
    risk: 'safe',
    simple: 'Turns FSR auto exposure off for a fixed exposure; pair with pre-exposure 0.25.',
    detail: 'FSR path only; inert under DLSS. Off is the active value 0, which stops FSR auto exposure. Reported to fix FSR 4 dark half-bright shadows on RDNA 3 and 4, paired with pre-exposure 0.25 (from research shared for this project, not measured here). Any other value leaves the title auto exposure on. Does not change FSR frame generation.',
  },
  LARP_FSR_PRE_EXPOSURE: {
    risk: 'safe',
    simple: 'Sets the fixed pre-exposure FSR uses each frame, replacing the title value.',
    detail: 'FSR path only; inert under DLSS. Applied per dispatch on top of the title pre-exposure; works alone too. Only values above 0 are used and invalid values are ignored by the layer. 0.25 is the documented pair for auto exposure off. Does not change FSR frame generation. Not measured on AMD here.',
  },
  LARP_SUBMIT_EARLY_UNLOCK: { simple: 'Lets other threads send work while one waits. Only matters under heavy load.' },
  LARP_TWIN_SKIP: { simple: 'Skips depth copies nothing reads. Turn it off if depth flickers.' },
  LARP_HDR_METADATA: { simple: 'Tells the monitor about the HDR picture. It may change the tone mapping.' },
  LARP_DEPTH_PSO_WAIT: { fps: 'can stutter cold', speed: 'meh', picture: 'good', pictureText: 'no missing shadows', simple: 'Waits for shadow shaders so shadows are never missing, but can stutter at first.' },
  LARP_RT_BATCH: { simple: 'Uploads ray tracing objects in one batch. On unless set to 0.' },
  LARP_BUFOBJ_DIFF: { risk: 'risky', simple: 'Sends only the changed parts of buffers to the card. Untested, may freeze geometry.' },
  LARP_WATER_TAA_SKIP: { picture: 'good', pictureText: 'no shore streaks', simple: 'Removes the bright blue streaks along shore lines.' },
  LARP_PHOTO: { picture: 'good', pictureText: 'same', simple: 'Photo mode, saving pictures as PNG files.' },
  LARP_CAPTURE_HDR10_PQ: { fps: 'no change', risk: 'safe', why: 'On by default in the build.', speed: 'meh', picture: 'good', pictureText: 'same, HDR colours kept', simple: 'Screenshots and photos taken in HDR keep their colours instead of being dropped or washed out.', detail: 'Capture frames and photos read back in HDR10 (PQ) or scRGB are tone mapped to ordinary sRGB PNGs, so a capture folder gets pictures with HDR on and a photo keeps proper colours. From larpcity PR #6918 by Logan1h (GPL-3.0-or-later), adapted to this tree capture and photo paths. On by default; a "0" line restores the old 8-bit-only capture and untone-mapped photos. CPU cost only while a picture is saved; unit-tested, not measured live yet, no shader-cache impact.' },
  LARP_ULTRAWIDE_HUD: { simple: 'Puts the HUD in the corners of a 32:9 screen.' },
  LARP_PIPELINE_BUDGET_NEWEST: { picture: 'good', pictureText: 'same', simple: 'Gives the shader wait time of each frame to the newest frame.' },
  LARP_FF_DEDUP: { simple: 'Skips sending settings to the card that did not change, so the CPU does less.' },
}

/** a sentence with its first letter capitalised (script comments are written lowercase) */
export function sentence(text: string): string {
  const t = text.trim()
  return /^(?:sixm|mimalloc|ab-\d|larp[._-]|\w+\.(?:exe|log|txt|json|ps1|dll|ini|xml|md)\b)/.test(t) ? t : t.charAt(0).toUpperCase() + t.slice(1)
}

/** the script comment without its "#" marks and extra spaces */
export function cleanNote(note: string): string {
  return note.replace(/\s*#\s*/g, ' ').replace(/\s+/g, ' ').trim()
}

const PICTURE_RX = /picture|quality|shader|hdr|visual|surfaces|flicker|stretched|streaks|tone map|reflection|shadow|depth/

/** the measured part of a script comment, in short: "+16%", "34.3 vs 29.7 base fps", "no fps gain", "crash" */
export function impactFromNote(note: string): Impact | undefined {
  const n = note.toLowerCase()
  const parts: string[] = []
  const pct = /([+-]\d+(?:\.\d+)?)\s*%/.exec(n)?.[1]
  if (pct) parts.push(`${pct}% fps`)
  else {
    const vs = /(\d+(?:\.\d+)?)\s*vs\s*(\d+(?:\.\d+)?)\s*(?:base\s*)?fps/.exec(n)
    if (vs) {
      const d = ((Number(vs[1]) - Number(vs[2])) / Number(vs[2])) * 100
      parts.push(`${d >= 0 ? '+' : ''}${d.toFixed(0)}% fps`)
    }
  }
  if (!parts.length && /no fps gain|neutral|no gain/.test(n)) parts.push('no change')
  const crash = /\bcrash/.test(n) && !/instead of crashing|no crash/.test(n)
  const off = /\boff\b|experimental|untested/.test(n)
  if (!parts.length && !crash && !/\bfps\b|stall|stutter|freeze/.test(n)) return undefined
  const fps = parts[0] ?? (/stall|stutter|freeze/.test(n) ? 'less stutter' : 'not measured')
  const gain = /^\+/.test(fps) || fps === 'less stutter'
  const loss = /^-/.test(fps) || crash || /long frames on/.test(n)
  const pic = PICTURE_RX.test(n) ? 'meh' : 'good'
  return {
    fps,
    risk: crash ? 'risky' : off ? 'watch' : 'safe',
    why: crash ? 'Crashed in tests.' : off ? 'Off for now.' : 'From the usual script.',
    speed: loss ? 'bad' : gain ? 'good' : 'meh',
    picture: pic,
    pictureText: pic === 'good' ? 'same' : 'may change',
    simple: crash ? 'This crashed the game in tests. Leave it off.' : `A tweak from the usual script: ${fps}.`,
    detail: sentence(cleanNote(note)),
  }
}

export function impactOf(name: string, note: string): Impact | undefined {
  return IMPACT[name] ?? impactFromNote(note)
}

/** always an answer: the table, the script comment's numbers, or a "not measured" reading of the
 * comment. `hint` is the switch's short hint from features.ts META, used as the plain sentence. */
export function explain(name: string, note: string, hint = ''): Impact {
  const table = IMPACT[name]
  if (table) return table
  return { ...guess(name, note, hint), ...PLAIN[name] }
}

function guess(name: string, note: string, hint: string): Impact {
  const plain = hint ? sentence(`${hint.replace(/[.\s]+$/, '')}.`) : ''
  const fromNote = impactFromNote(note)
  if (fromNote) return fromNote.risk === 'risky' || !plain ? fromNote : { ...fromNote, simple: plain }
  const clean = cleanNote(note)
  const n = note.toLowerCase()
  const pic = PICTURE_RX.test(n)
  const first = clean.replace(/^(?:[\w-]+:\s*)?(?:ab-\d+\s*(?:\w+\s*)?(?:\([^)]*\))?:?\s*)?/i, '').split(/[;(]/)[0].trim()
  return {
    fps: 'not measured',
    risk: /experimental|picture risk|stutter/.test(n) ? 'watch' : 'safe',
    why: clean ? 'As the usual script has it.' : 'No note in the usual script.',
    speed: 'meh',
    picture: pic ? 'meh' : 'good',
    pictureText: pic ? 'may change' : 'same',
    simple: plain || (first ? sentence(`${first.replace(/[.\s]+$/, '')}.`) : `Sets ${name.replace(/^LARP_/, '').toLowerCase().replace(/_/g, ' ')}.`),
    detail: clean ? `${sentence(clean)} Not measured.` : 'The usual script has no comment for this switch. Not measured.',
  }
}

/** "speed +16%" / "speed not measured" */
export function speedTag(im: Impact): string {
  const f = im.fps ?? 'not measured'
  const pct = /^([+-]?\d+(?:\.\d+)?%)/.exec(f)?.[1]
  return `Speed ${pct ?? f}`
}

export function pictureTag(im: Impact): string {
  return `Picture ${im.pictureText}`
}
