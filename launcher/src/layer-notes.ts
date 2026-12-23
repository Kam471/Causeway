// Player-facing guidance for switches without a measured FPS effect.
// Keep these descriptions separate from heuristic parsing of old script
// comments. An isolated CPU test cannot establish a game FPS change.
import type { Impact, Risk } from './impact.ts'

function note(simple: string, detail: string, why: string, risk: Risk = 'safe', pictureText = 'same'): Impact {
  return {
    simple, detail, why, risk, pictureText,
    speed: 'meh', fps: 'not measured', picture: pictureText === 'same' || risk === 'safe' ? 'good' : 'meh',
  }
}

export const layerNotes: Record<string, Impact> = {
  LARP_OPT_CFG_CLEAN: note(
    "Simplify trivial diamond and linear CFG blocks during DXIL translation.",
    "Removes redundant branches left after shader translation. On by default in layer v74; set to 0 to restore the unsimplified graph.",
    "Changes translated shader bitcode, so flipping it rebuilds the shader cache once.",
  ),
  LARP_OPT_SELECT_TREE: note(
    "Fold redundant select trees during DXIL translation.",
    "Simplifies nested identical select chains produced by shader emulation. On by default in layer v74; set to 0 to disable.",
    "Changes translated shader bitcode, so flipping it rebuilds the shader cache once.",
  ),
  LARP_OPT_DEDUP_BARRIERS: note(
    "Remove consecutive identical barriers in translated DXIL shaders.",
    "Keeps the first barrier when an identical barrier immediately follows with no intervening side effect. On by default in layer v74; set to 0 to keep every barrier.",
    "Changes translated shader bitcode, so flipping it rebuilds the shader cache once.",
  ),
  LARP_OPT_HOIST_HANDLES: note(
    "Hoist loop-invariant heap handles out of DXIL shader loops.",
    "Moves unchanged descriptor handle lookups ahead of hot loops to lower per-iteration overhead. On by default in layer v74; set to 0 to disable.",
    "Changes translated shader bitcode, so flipping it rebuilds the shader cache once.",
  ),
  LARP_MESH_FOLD: note(
    "Opt-in NVIDIA wave-32 mesh count fold (from larpcity 5c02896c).",
    "Folds mesh shader vertex and primitive count calculations on NVIDIA wave-32 paths. Off by default in layer v74.",
    "Experimental opt-in; test visual output and performance on your GPU before leaving on.",
  ),
  LARP_F10_SETTLE: note(
    "Apply the last F10 choice once you stop adjusting.",
    "Every step is still saved at once. Live changes that need a picture reset wait for 240 ms without another adjustment or until you release the direction keys. Closing F10 applies them immediately.",
    "Returning to the current value skips the reset. Turn off to request a reset on every step.",
  ),
  LARP_MAP_KEYS: note(
    "Take back map navigation with the keyboard.",
    "After using the mouse on the map, press a movement stick binding or D-pad direction to control the map cursor again.",
    "Held keys and mouse drags do not compete. Turn off to let mouse movement own the cursor until the map closes.",
  ),
  LARP_PANEL_SECONDS: note(
    "Choose a fixed time axis for the F9 graph.",
    "Plot 6, 12 or 30 seconds of rendered frames. Each column averages completed frames and keeps its slowest frame visible. Empty periods stay blank.",
    "P95 still uses the latest 120 rendered frames and the lows and submission gap statistics are unchanged. Unset keeps one point per rendered frame.",
  ),
  LARP_F10_ORDER: note(
    "Review in-game settings without starting the game.",
    "F10, the launch script and the editor honor a final default. Choose an override or hand the row back to the launcher.",
    "Requires a matching launch script. Turn off to restore the older handling of repeated settings.",
  ),
  LARP_DS_RELEASE_RETRY: note(
    "Clear adaptive trigger resistance after a dropped reset.",
    "Check the first and last native DualSense reports. At exit, SDL waits for each pad to accept its release and retries a refused packet once.",
    "Only a failed reset costs an extra write. Native HID needs report retry. SDL needs trigger lifecycle. The exit timeout stays at 200 ms.",
  ),
  LARP_WINDOW_REPORT: note(
    "See when the game window is smaller than the picture.",
    "The FPS monitor records the output size and the window size together. A desktop change or a remote connection can leave the game rendering far more pixels than fit.",
    "The report counts smaller windows under load. This cannot measure display refresh, visible frames or input lag.",
  ),
  LARP_PANEL_SENSORS: note(
    "See temperature and board power in the F9 monitor.",
    "Choose temperature, power or both. The monitor reads the driver once a second. Watts cover the graphics board and can be averaged by the driver.",
    "This needs one matching NVIDIA GPU and the driver's NVML library. Unavailable readings stay hidden. With this off the panel never loads NVML.",
  ),
  LARP_PANEL_PACING: note(
    "See how frame intervals vary in the F9 monitor.",
    "See the median, p95, p99 and maximum in milliseconds. The monitor waits for 100 observations before showing p99.",
    "An optional row, off by default. Streamline reports render intervals only. Submission timing needs Output intervals and a direct provider. Neither measures the display.",
  ),
  LARP_MENU_SHORTCUT: note(
    "Keep F10 free for another menu.",
    "Choose F6 if the VISE Mods Hub and quick settings open together. A key assigned to first person or photos takes priority. F10 remains the fallback if F6 is taken.",
    "A disabled menu leaves the pointer captured. Legacy F10 restores the old cursor handoff and key handling.",
  ),
  LARP_SHORT_SPIN: note(
    "Choose how the frame clock finishes a wait.",
    "With a positive Frame wait margin, the default sleeps until 250 µs before the deadline, then gives other threads a turn. Off uses a busy wait for the chosen margin.",
    "Both modes sleep normally at a zero margin. Busy waiting can use more CPU. This applies to frame starts, independently of frame generation.",
  ),
  LARP_DS_NOTCH: note(
    "Try a distinct throttle point while driving.",
    "For an adaptive R2 trigger, request the existing vehicle effect around 70% of the pull. The Triggers switch must be on.",
    "A controller preference. Off by default. If the vehicle effect is unavailable, the setting has no effect.",
  ),
  LARP_SAMPLER_FILL: note(
    "Keep the fallback filter while loading textures.",
    "Preserve the linear filter on spare slots when a shader chooses its sampler by index. Size the staging block for the descriptors that still need clearing.",
    "Turn off to use point sampling everywhere during initialization and the full 65,536-entry scratch block.",
  ),
  LARP_WHEEL_RELEASE: note(
    "Register each mouse wheel notch after a delayed input check.",
    "Keep a full release between two presses on both keyboard bindings and native actions. Normal wheel timing stays the same.",
    "Turn this off to time the gap from the planned release. A late check can then merge two presses.",
  ),
  LARP_PAD_POLL_MS: note(
    "Choose how often to sample a controller while playing.",
    "Take extra readings between regular input checks while a physical controller is in use. Stop in menus, after a second at rest, when using the keyboard or when the game loses focus.",
    "Choose Standard to keep the original 8 ms interval. Faster checks can use more CPU. They leave vibration and the keyboard and mouse clock unchanged.",
  ),
  LARP_WARM_SESSION: note(
    "Reuse the pipeline index after ordinary settings changes.",
    "Keep a warm index when you adjust the FPS limit, frame generation, Reflex, audio, mouse or controller. Different shader options, game resolutions and drivers still get a separate index.",
    "Turn off to include these settings in the index identity again. The first start with a new index can take longer.",
  ),
  LARP_FENCE_TARGET: note(
    "Resume a blocked thread once its graphics signal arrives.",
    "A published signal releases only its registered waiters. Later GPU work can stay in the queue. Ordinary counter writes still require the usual full wait.",
    "On by default. Turn off to drain the entire queue before resuming.",
  ),
  LARP_URGENT_READS: note(
    "Let urgent reads win a tie between queues.",
    "The scheduler keeps its usual weights. With equal service time it can start the more urgent read before background requests use the remaining space.",
    "On by default. Turn off to use the original tie order.",
  ),
  LARP_STREAMED_RANGES: note(
    "Reuse the range list for contiguous and sparse placements without empty parts.",
    "A placement often lists valid ranges only. In that case registration can borrow the list without allocating a second one.",
    "On by default. Turn off to create a separate filtered copy every time.",
  ),
  LARP_SHADOW_EDGES: note(
    "Save temporary memory when the GPU changes small pieces of a larger buffer.",
    "On processors with AVX2 the merge can visit changed runs directly. It preserves the exact gaps between runs where the game may have made its own edits.",
    "Enabled on supported processors. Turn off to collect the ranges in a list before the merge.",
  ),
  LARP_NGX_OVERLAP: note(
    "Reduce uneven spacing between the first two generated frames in direct NGX 4×.",
    "The timing adjustment accounts for work that finished while the first frame was waiting. It still checks GPU completion and leaves time to paint the next frame.",
    "Needs Space NGX groups. Streamline and other multipliers are unaffected. Switch off to compare with the previous 4× timing.",
  ),
  LARP_UPLOAD_CURSOR: note(
    "Skip texture reads that already finished.",
    "If another upload arrives during a read, check the new part of the list. Start over whenever the queue is replaced.",
    "On by default. Disable to rescan the entire list after every read.",
  ),
  LARP_WC_CHARGES: note(
    "Keep heap counters accurate when a memory request fails.",
    "Windows can refuse a request and grant it on a later attempt. A freed allocation should only subtract bytes that were counted.",
    "On by default. This changes bookkeeping and leaves the memory budget alone.",
  ),
  LARP_HISTORY_BOM: note(
    "Recognize pipeline lists saved by Windows text editors.",
    "Skip a leading UTF-8 byte order mark while reading the first key. Preserve it when repairing incomplete entries.",
    "On by default. The shader cache format stays the same.",
  ),
  LARP_KEY_PROMPTS: note(
    "Show keyboard keys over the standard Xbox labels.",
    "Choose Keyboard in Play → Controls to set both options together. Live only uses this choice before the first input. PlayStation symbols have priority.",
    "Off by default. Review Keyboard icons in F10 if your saved value takes priority.",
  ),
  LARP_DPAD_KEYS: note(
    "Hold left Alt and press W, A, S or D to use the D-pad.",
    "Release a direction to stop. If you release Alt first, lift the direction key before using it to move again.",
    "Off by default. Only the built-in keyboard layout supports this shortcut.",
  ),
  LARP_PAD_TUNE: note(
    "Adjust the two sticks and both triggers independently of your keyboard.",
    "Set the left stick, right stick and shared trigger thresholds from 0 to 90 percent. Smooth starts at zero just beyond the threshold and reaches full travel.",
    "Use Controls to preview a custom filter. Choose Use Pad dead zone to go back to the previous filter.",
  ),
  LARP_PAD_VIBRATION: note(
    "Reduce rumble on sensitive controllers without losing resistance on the triggers.",
    "Applies to both motors and USB or Bluetooth DualSense audio haptics. F10 haptics gain changes the source. This slider caps its output even at high gain.",
    "Choose 100% for full output. At zero, trigger effects and game audio still work. Pad motors in F10 can still turn rumble off.",
  ),
  LARP_PAD_FACE: note(
    "Swap either pair of face buttons on a controller.",
    "A and B are the lower and right buttons. X and Y are left and top. The choice applies to all host controllers. The icons still show the actions the game receives.",
    "Off by default. Choose Standard if the controller software already swaps these buttons.",
  ),
  LARP_NGX_HANDOFF: note(
    "Space the first picture in each direct NGX group.",
    "When the previous real picture was just submitted, the layer can queue the next copy immediately and schedule its flip. Direct NGX pacing must be active. Streamline uses its own timing.",
    "On by default. Turn off to compare against immediate submission. Check latency as well as the gaps.",
  ),
  LARP_PRESENT_GAPS: note(
    "See intervals between output submissions.",
    "FPS monitor and session history can show accepted DXGI calls made by the layer. Streamline handles intermediate pictures internally. Physical scanout timing is unavailable here.",
    "On when FPS monitor is enabled. Turn off to omit the extra local log lines.",
  ),
  LARP_SCALE_NAMES: note(
    "Use mode names or a number for render scale.",
    "The mode words match the F10 menu. The launcher still saves a number, so the same choice can work on an older layer.",
    "On by default. Turn off if a custom script expects numbers only.",
  ),
  LARP_CRASH_RECORD: note(
    "Keep a crash and its timestamp together.",
    "If several threads fail at once, writing each report in one operation makes it easier to find the right one.",
    "On by default. Off restores separate writes. The old writer is also used if memory is too low.",
  ),
  LARP_ALIAS_SWEEP: note(
    "Faster layout when sharing graphics memory.",
    "With Pack alias copies enabled, a conflict rules out several locations at once. This cuts setup work when building a memory layout, including after a reset.",
    "On by default. Off restores the original search. This does not enable memory sharing.",
  ),
  LARP_PAGING_SHED: note(
    "Free idle video memory after a slow texture load.",
    "A long wait near the memory limit can release spare memory sooner. Busy textures stay protected. If textures lose detail too often on a familiar route, try turning this off and compare the same run.",
    "On by default. Check the last run’s memory budget in Graphics.", 'watch', 'check detail',
  ),
  LARP_TRIGGER_KEYS: note(
    "Control trigger pressure with two keys.",
    "With the built-in mouse layout, hold Z for the left trigger or X for the right. Use the main − or + keys to adjust the last one held. Each starts at half pressure and remembers its level this run. Shoulder swap moves to B.",
    "Off by default. Your controller still uses its own triggers.",
  ),
  LARP_GAS_RISE_MS: note(
    "Make gentle starts easier with a keyboard.",
    "Under Mouse + keys, turn on keyboard driving and choose how long W takes to reach full gas. A longer time gives finer control. Let go or brake with S to stop adding gas. This leaves aircraft controls alone.",
    "Off keeps the usual instant response.",
  ),
  LARP_PANEL_CORNER: note(
    "Drag the F9 panel clear of the map or subtitles.",
    "The position uses the space left after the panel and margins. A panel dragged to the right stays there when you change resolution. In Switches a custom position appears as two percentages, such as 80x20.",
    "Choose a corner to return to a fixed edge.",
  ),
  LARP_PANEL_COLOR: note(
    "Choose the background color of the compact strip and monitor.",
    "The theme affects the overlay. It leaves game colors alone. Try Navy or Midnight on bright scenes. Turn up the shade if the background is hard to see.",
    "Black is the original tint.",
  ),
  LARP_PANEL_OPACITY: note(
    "Balance text contrast against the view behind the overlay.",
    "Zero removes the tinted backdrop. The monitor has more small labels, so the same setting produces a darker background than the compact strip. The text stays opaque.",
    "A middle setting keeps both views readable.",
  ),
  LARP_PANEL_SCALE: note(
    "Make the F9 readings larger or smaller.",
    "The compact and monitor views scale with screen height. The monitor also limits the largest and smallest sizes to fit. The full text diagnostics keep their original font size.",
    "Use the layout preview to check placement.",
  ),
  LARP_PANEL_SMALL_DETAIL: note(
    "Keep the compact strip to FPS alone, or include extra timing detail.",
    "When enabled, the strip adds frame time and the 1% low once enough frames arrive. Turn off to make room for HUD elements or a narrow window.",
    "The monitor and its log keep all their measurements.",
  ),
  LARP_PANEL_ROWS: note(
    "Choose how much the F9 monitor covers.",
    "Full includes hardware gauges. Graph keeps the frame trace and lows. Rates leaves the two FPS readings and any enabled footer. The smaller layouts also skip the overlay CPU and GPU load queries.",
    "The log and the launcher still collect their usual data.",
  ),
  LARP_CONTROLS: note(
    "Choose when the mouse controls the camera.",
    "Auto hands control back to the mouse when the pad rests. Mouse + keys selects a PC layout. Pad first releases the pointer and leaves launcher shortcuts available.",
    "Use Pad first if another app needs the pointer.",
  ),
  LARP_NS_LIVE: note(
    "Apply supported pause menu actions while the game is running.",
    "With VISE and NativeSettings, the layer checks the saved choices about once per second. Mouse speed and meter controls can change immediately. Settings marked for restart still need one.",
    "F10 works separately.",
  ),
  LARP_MENU_KEYS: note(
    "Reset one unlocked F10 setting, then press the same key to undo.",
    "Press Backspace, X on an Xbox pad or Square on a PlayStation pad. Press it again on the same item to restore the previous change. Leaving F10 or editing another item ends the undo.",
    "Settings fixed by the launcher stay locked.",
  ),
  LARP_MENU_PAD: note(
    "Open F10 with View and Menu on the same controller.",
    "On a PlayStation pad, try Create and Options. The first press may reach the game before the two buttons register together. F10 on the keyboard works either way.",
    "Leave off if either button interferes with your layout.", 'watch',
  ),
  LARP_PERF_PAD: note(
    "Hold L3 and R3 for a second to change the frame meter.",
    "Both stick clicks can reach the game. Turn this off if a click triggers another action. The F9 key still works.",
    "Handy when the keyboard is out of reach.",
  ),
  LARP_PAD_LOST_NOTICE: note(
    "Show a notice when the controller in use disconnects.",
    "The message leaves gameplay running. If a controller drops out, check battery and connection before changing bindings.",
    "Turn this off for a quieter display.",
  ),
  LARP_CARD_COPY_INDEX: note(
    "Spend less CPU time checking large lists of GPU copies.",
    "Short lists keep up to 24 entries together. Longer lists can look up conflicting reads and writes directly. A synthetic copy test was quicker, but the effect on a full game frame is unknown.",
    "Turn off to compare with the earlier list search.",
  ),
  LARP_DLSS_RR_PRESET: note(
    "Compare reconstruction models without changing regular DLSS.",
    "Choose Default to let the runtime pick a model. To compare D, E and F, keep Ray Reconstruction on and look at moving reflections and thin edges in the same scene. Support depends on the installed runtime.",
    "Leave on Default if the model has no visible benefit.", 'watch', 'varies by scene',
  ),
  LARP_GYRO_AIM: note(
    "Hold L2 or LT on foot and move the pad to fine-tune your aim.",
    "Start with Gentle. A firm right-stick turn takes priority. Release the trigger to stop adjusting. Look in Settings under Controls for the sensor report. An XInput-only connection cannot supply motion.",
    "Off until you choose a sensitivity.", 'watch',
  ),
  LARP_PLACED_RT: note(
    "Let suitable render targets use dedicated heaps.",
    "Auto uses this path on RTX 50 cards. On requests it elsewhere too. If you see allocation errors or a new visual fault, compare Off after restarting with the same scene and output size.",
    "Auto avoids forcing the new layout on other GPUs.", 'watch',
  ),
  LARP_ALIAS_OWN: note(
    "Give scene colors separate storage when texture copies share memory.",
    "With Pack alias copies enabled, Auto separates scene color when there is room. Always requests separate storage even under pressure. Try Auto if that produces memory errors.",
    "Auto can fall back to sharing.", 'watch', 'check color',
  ),
  LARP_ALIAS_HEADROOM: note(
    "Check available VRAM before separating scene color.",
    "Applies to automatic scene color isolation. Without the check the layer can try the larger layout even when memory is tight. Forced isolation follows its own rule.",
    "Keep on when you are close to the Windows video memory budget.",
  ),
  LARP_RT_DECODE_POOL: note(
    "Keep reusable geometry buffers for ray tracing.",
    "Keeps up to eight spare pages and reduces the pool under pressure. Only idle pages can be released. Try Off if memory stays high after changing scenes.",
    "Reusing buffers trades some spare VRAM for fewer allocations.",
  ),
  LARP_MIPS_CPU_DETILE_ONCE: note(
    "Unpack the largest level of a texture only once.",
    "During streaming the layer can reuse work for the highest detail level. If a texture looks wrong on arrival, compare the same route with this off.",
    "Fewer duplicate texture conversions on the CPU.",
  ),
  LARP_DSTORAGE_DIRECT_MIP: note(
    "Read an uncompressed texture directly into its destination.",
    "Eligible file reads skip an intermediate CPU copy. Compressed textures still take their usual path. Turn off if new texture faults coincide with loading.",
    "Reduces temporary copying during streaming.",
  ),
  LARP_BUFFER_SEQ_ISOLATE: note(
    "Track buffer changes separately from texture updates.",
    "A texture update alone no longer makes the layer check every unchanged buffer again. If a model flickers during streaming, use Off to compare the original tracking.",
    "Useful in scenes where many textures change.",
  ),
  LARP_IA_DEDUP: note(
    "Skip repeated vertex and index buffer settings during a draw.",
    "If the required buffer views are already active, the layer avoids setting them again. A different binding still needs a real update. Turn off if geometry goes missing.",
    "Reduces redundant graphics commands.",
  ),
  LARP_RR_FEATURE_RESET: note(
    "Clear old reconstruction history after a mode change.",
    "A new Ray Reconstruction session starts without images from the previous setup. It may take a few frames to regain detail. Compare with Off if a transition looks worse.",
    "Helps avoid trails from the previous mode.", 'safe', 'cleaner transitions',
  ),
  LARP_RT_INSTANCE_SANITIZE: note(
    "Keep invalid scene transforms away from the ray tracing hardware.",
    "A bad object transform can disrupt a whole ray tracing pass. The guard filters invalid input before submitting the scene. Turn it off only to diagnose a missing reflection or shadow.",
    "Helps protect the rest of the scene.", 'watch', 'invalid geometry filtered',
  ),
  LARP_NGX_RELEASE_ASYNC: note(
    "Move cleanup of old NVIDIA features away from the render thread.",
    "Replacing a DLSS feature can require a slow release. The layer lets eligible cleanup finish in the background. Try Off to compare transition delays or memory use.",
    "Only affects replaced features.",
  ),
  LARP_RAIN_ATMOSPHERE_SYNC: note(
    "Match haze and sky color to the current rainfall.",
    "Works with Rain Fix. When rain changes, the layer uses the corresponding atmosphere settings as well as precipitation. Disable if another weather add-on already handles this.",
    "Applies to rainy conditions.", 'safe', 'changes the sky',
  ),
  LARP_MENU_SIDES: note(
    "Extend menu effects into the margins on a wide display.",
    "With a centered 16:9 interface, the extra areas can follow the blur, darkening or fade. Turn off if another ultrawide add-on already handles those margins.",
    "Check the edges of pause screens and cutscenes.", 'safe', 'wider menu effects',
  ),
  LARP_COPY_SLABS_LATE_FIX: note(
    "Avoid waiting indefinitely for a background upload buffer.",
    "The layer watches whether the requested pool can actually be refilled. A slow response can recover without treating every overlapping upload as a missed refill. Try Off to isolate a new upload issue.",
    "Helps keep rare upload sizes from blocking a load.",
  ),
  LARP_RR_KEEP_USABLE_GBUFFER: note(
    "Keep full-size surface information during a brief switch to a smaller pass.",
    "Ray Reconstruction needs depth and material information. A small temporary pass can replace the last usable set. The layer holds the valid set until the main view returns.",
    "If moving surfaces leave trails, compare with Off.", 'watch', 'check moving surfaces',
  ),
  LARP_RR_GBUFFER_LOG_MS: note(
    "Space out repeated messages about reconstruction inputs.",
    "The normal wait is five seconds for each repeated size change. Set zero for every change while diagnosing a flicker, then restore the default to limit log growth.",
    "Only changes the log.",
  ),
  LARP_CARDMEM_REPORT: note(
    "Include graphics memory pressure in the game log.",
    "The report separates local video memory from shared memory and tracks retained textures. Look for a rising total across comparable scenes before blaming a particular add-on.",
    "Useful when a long session behaves differently.",
  ),
  LARP_HITCH_UNATTRIBUTED: note(
    "Flag slow frames that none of the measured stages explain.",
    "The log flags a gap when each timed layer stage stayed under five milliseconds. It leaves the cause unknown. Compare with a system trace before changing CPU or GPU settings.",
    "Helps tell which stalls still need investigation.",
  ),
  LARP_SL_TOKEN_CACHE: note(
    "Keep each Streamline frame paired with its own tracking token.",
    "Several frames can be in progress at the same time. This keeps a recently issued token available to later work on that frame. Try Off to compare with a fresh lookup.",
    "Applies on the Streamline path.",
  ),
  LARP_RR_HOLD_FRAMES: note(
    "Set how long reconstruction can reuse missing surface information.",
    "The normal limit is eight reconstruction passes. Longer holds can hide a brief gap but leave trails. Zero disables the hold. For a fair test, repeat the same turn with the same reconstruction model.",
    "Use the smallest hold that restores a stable picture.", 'watch', 'can leave trails',
  ),
  LARP_UI_AREA_FILTER: note(
    "Filter the interface when it is larger than the displayed picture.",
    "Downsampling can make thin lines or text sparkle. This averages the covered area when shrinking the interface. Turn it off if small text looks too soft.",
    "Only affects interface planes that need shrinking.", 'safe', 'smoother small text',
  ),
  LARP_SL_STALL_RESTART: note(
    "Try to restart silent Streamline stalls sooner.",
    "After 90 consecutive single-frame presents the layer can retry up to three times. Off waits for 600 presents and makes one early attempt. Both then wait 6,000 presents between attempts. VRAM refusals follow separate rules.",
    "Check focus and VRAM if 1× persists.",
  ),
  LARP_DSTORAGE_SPLIT_RETRY: note(
    "Retry a large file read in smaller pieces when Windows is busy.",
    "If Windows reports insufficient resources during a large read, the layer halves the request. Small requests get a brief bounded retry. Persistent errors still end the read.",
    "Only affects reads that would otherwise have failed.",
  ),
  LARP_DRIVER_CACHE_WARM: note(
    "Prepare the NVIDIA driver cache during loading.",
    "Auto starts a tiny test pipeline near the end of loading on native Windows with NVIDIA. This moves work earlier. Try Off if loading slows down or the driver reports a problem.",
    "Auto leaves other platforms alone.", 'watch',
  ),
  LARP_NVPROFILE_PRESERVE_HEAP: note(
    "Respect an existing enlarged shader heap in the NVIDIA profile.",
    "If profile updates are enabled and the heap already has a recognized larger size, the layer leaves it alone. This option does not request a profile update by itself.",
    "Keeps an existing driver choice.",
  ),
  LARP_WORKER_STACK_MB: note(
    "Choose how much stack space each worker can use.",
    "Auto uses 8 MiB on native Windows or 64 MiB under Wine. Zero asks the operating system to choose. A large value multiplies across workers and a very small value can cause a crash.",
    "Keep Auto unless diagnosing stack space.", 'watch',
  ),
  LARP_HDR_UI_PREMULT: note(
    "Blend translucent interface edges correctly over an HDR image.",
    "HDR and standard interface colors use different brightness ranges. The layer handles transparency during conversion. Compare a bright menu on a dark background if the edges look wrong.",
    "Used for the HDR interface path.", 'safe', 'check text edges',
  ),
  LARP_MIPS_COMPLETE_REPAIR: note(
    "Restore missing detail after a texture finishes loading.",
    "A complete texture read can replace levels left incomplete during streaming. A texture already shown complete now stays on screen when a later growth misses a level or slice, and a volume change asks for its whole missing suffix when a gap is possible. Compare with Off if a surface changes unexpectedly.",
    "Keeps available detail when a full read arrives.", 'safe', 'restores texture detail',
  ),
  LARP_WATCH_AFTER_WRITE: note(
    "Notify texture tracking only after a write finishes.",
    "This keeps another part of streaming from treating a write as complete too early. Turn off to compare the old ordering if texture updates look delayed.",
    "Avoids reading a partially updated texture.",
  ),
  LARP_PIECES_OVERLAP_REPORT: note(
    "Check the pieces of a texture upload for overlapping regions.",
    "This is an extra diagnostic scan. Enable it only while collecting a log for a suspected texture fault. It adds CPU work while creating pieces.",
    "Leave off when measuring frame times.", 'watch',
  ),
  LARP_BUDGET_FIT: note(
    "Allow a small planning margin above the Windows video memory budget.",
    "The extra allowance is capped at 768 MiB. It changes planning and creates no physical memory. Disable it to compare a stricter limit if frame generation drops or textures reload often.",
    "The live Windows budget is still the pressure threshold.", 'watch',
  ),
  LARP_LAYOUT_CACHE: note(
    "Remember how each texture is laid out in memory.",
    "Repeated requests for the same layout can reuse an earlier calculation. Texture content still comes from the current load. Compare with Off if texture placement looks incorrect.",
    "Avoids repeating layout calculations.",
  ),
  LARP_SHARPEN_HDR_HIGHLIGHTS: note(
    "Experiment with extra detail in the brightest parts of HDR.",
    "Bright window frames can develop halos with this enabled. Try a dark interior with a bright view outside and leave it off if an outline appears. Standard sharpening is separate.",
    "Off because halos appeared in testing.", 'watch', 'can create halos',
  ),
  LARP_PAGER_SLOT_REST: note(
    "Wait for the previous upload before reusing its slot.",
    "Reusing a slot while the GPU still needs its data can corrupt an upload. The layer waits until the slot is free. Compare with Off only if you suspect extra stalls while loading.",
    "Helps keep uploads separate.",
  ),
  LARP_QUAD_FAINT_HIDE: note(
    "Hide tiny stray shapes during fades.",
    "A mostly hidden draw can leave an isolated pixel on screen. The cleanup suppresses that fragment while preserving required writes. Turn off to compare a missing effect.",
    "Applies only to a narrow class of faded draws.", 'safe', 'cleaner fades',
  ),
  LARP_KEPT_HOLE_CREDIT: note(
    "Avoid counting unusable texture gaps as free VRAM on smaller cards.",
    "Below 15 GiB, empty spaces between retained textures may be too small to reuse. The planner discounts them. Turning the guard off lets those spaces count as available again.",
    "Conservative accounting can release fine detail sooner.", 'watch', 'detail can load later',
  ),
  LARP_DROP_HOLD_MS: note(
    "Hold texture detail briefly to reduce flicker when changing views.",
    "Auto holds detail for two seconds with at least 15 GiB of dedicated memory. Other cards get no hold unless you set one. Zero disables it. Pressure relief can release detail sooner at the Windows budget.",
    "Longer holds save reloading but cost more VRAM.", 'watch', 'steadier texture detail',
  ),
  LARP_TITLE_WINDOW: note(
    "Prefer the actual game window over helper windows.",
    "This reduces the chance that a transparent tool window or an add-on receives the picture. Try Off if the wrong window stays active with a custom setup.",
    "Useful with overlays and multiple windows.",
  ),
  LARP_ALIAS_SYNC: note(
    "Let shared alias textures wait for earlier work.",
    "Only active while shared alias copies are on. A texture taken into use out of the undefined layout with no wait now waits for all earlier work, so a pass cannot draw into memory another pass still reads. Turn off to compare shadow flicker.",
    "Only affects shared alias copies.", 'safe', 'steadier shadows',
  ),
  LARP_FG_RESET_KEPT: note(
    "Show the game's own picture at a camera cut.",
    "On direct NGX, FSR and MVFG, a reset frame shows the game's picture instead of a generated one that may hold the old shot. Streamline presents its own way and is unchanged. Turn off for the old behaviour.",
    "One generated picture fewer at each reset.", 'safe', 'no stale reset frame',
  ),
  LARP_PAGER_SMALL_BUDGETS: note(
    "Keep small stream budgets when the pool is lowered.",
    "When the streamed memory pool is lowered for a smaller card, categories of 64 MiB or less keep the game's own budgets and larger ones take the difference. Turn off to scale every category in the pool's ratio.",
    "Keeps the map and interface loading screens moving.", 'safe', 'same',
  ),
  LARP_MVFG_GRID_SCALE: note(
    "Match MVFG history motion after a scale change.",
    "When the render scale changes, the first generated frame compares motion vectors from the old grid. The history multiplier is converted to the new render grid. Turn off for the old constants.",
    "Affects MVFG only, on the first frame after a scale change.", 'safe', 'steadier motion',
  ),
  LARP_DEFER_UPSCALER_RESET: note(
    "Keep upscaler changes for the next start.",
    "Turn on to save Upscaler and Upscaler mode changes in F10 without resetting the picture live. Frame generation and other live options still switch at once. Useful if a live upscaler change loses the GPU device or hits the memory spike.",
    "An opt-in workaround, not a default.", 'watch', 'same',
  ),
  LARP_ALIAS_LET_GO: note(
    "Let go of old alias pool memory after a reset.",
    "When the title rebuilds its alias pool on a live render-scale or upscaler change, the mirrored descriptor slots the layer kept alive for old pool textures are made null again once earlier submissions have finished. The old pool layout is freed about a second later instead of lingering beside the new one. Turn off for the old keeping.",
    "Less video memory and shorter stalls at live render-scale or upscaler resets.", 'safe', 'less VRAM at resets',
  ),
  LARP_REFLEX_FIRST_FLIP: note(
    "End the Reflex simulation at the first heap flip.",
    "The layer tells Reflex when the game's simulation ends. It now does so at the frame heap flip, before the render wait, and still at tick return for a tick that builds no frame. Turn off to end every tick at tick return as before.",
    "May reduce measured latency; all markers stay active.", 'safe', 'steadier latency',
  ),
  LARP_XMEM_STALE_RESERVATIONS: note(
    "Prune stale XMem reservation entries.",
    "When the game reuses an address or releases a 32-bit reservation, stale bookkeeping entries for it are forgotten so physical page placement does not follow an old range. Turn off for the old bookkeeping.",
    "Affects the layer's own memory bookkeeping only.", 'safe', 'safer memory reuse',
  ),
  LARP_DESC_READ_YIELD: note(
    "Give descriptor readers four brief yields.",
    "When a descriptor record read is contested, the layer now yields to preempted writers every 16 retries from 64 to 128 spins before sleeping for a millisecond. Turn off to restore the single yield at 64 spins.",
    "May reduce short recording stalls under contention.", 'safe', 'steadier recording',
  ),
  LARP_D16_BIAS: note(
    "Scale the console's 16-bit depth bias to the host's 24-bit depth.",
    "The game sets depth bias for shadow passes in 16-bit depth units. On PC the layer holds that depth as 24-bit, so the bias is multiplied by 256 to keep the same offset and avoid ripple patterns around headlights. Turn off to pass the title's value unchanged.",
    "Fixes shadow bias units; no effect on passes without a 16-bit depth target.", 'safe', 'cleaner shadow bias',
  ),
  LARP_BARRIER_COMPUTE_WRITES: note(
    "Count the compute queue's write layouts as written.",
    "Barriers that leave a texture in an unordered-access or copy-destination layout on the compute queue now count as writing it when the layer orders work between its queues. Turn off for the older list that only knew the graphics and direct-queue layouts.",
    "Barrier ordering bookkeeping only.", 'safe', 'steadier barrier order',
  ),
  LARP_REFLEX_SLEEP_GUARD: note(
    "Give up the driver's Reflex sleep if it keeps hanging.",
    "If five pre-tick sleeps in a row each take longer than 250 ms, the layer stops asking the driver to sleep before game ticks until the mode or frame generation changes. Single long sleeps and normal pacing are untouched. Turn off to keep asking on every tick.",
    "Guards against repeated driver sleep stalls; markers stay active.", 'safe', 'fewer long stalls',
  ),
  LARP_RT_SHORT_SCRATCH: note(
    "Use the layer's scratch when the title gave too little.",
    "A ray-tracing build whose title scratch range is smaller than the host needs now runs in a range of the layer's shared scratch buffer instead of being dropped. If that buffer cannot be made, only the builds that need it are taken out this time. Turn off for the old refusal.",
    "Affects ray-tracing structure builds only.", 'safe', 'fewer dropped RT builds',
  ),
  LARP_MFG_BUILTIN: note(
    "Offer up to 5 generated frames on newer NVIDIA cards.",
    "On by default. The built-in Multi Frame Generation unlocker patches loaded DLSS-G providers in memory on Ada and newer NVIDIA cards so the game offers up to 5 generated frames (6x). Turn off to restore the old 4x cap of 3 generated frames; the external unlocker DLL path is unchanged.",
    "Affects offered frame generation modes only.",
  ),
  LARP_D3D12_BG_MODE: note(
    "Choose the D3D12 background processing mode.",
    "Unset or no-work disables driver background work after pipelines drain, default keeps the driver's mode, allowed permits background work and no-profiling disables profiling by the system. Windows requires Developer Mode for no-work and no-profiling.",
    "Changes background driver work only; nothing changes when Windows refuses the mode.",
  ),
  LARP_SAVE_RETRY: note(
    "Retry a save read that is busy.",
    "On by default. A save read that fails because a file is busy now retries four times over about 0.4 seconds with a log line before failing. Turn off to restore a single try.",
    "Only affects saves when another program briefly holds the file.",
  ),
  LARP_STORE_MIN_FREE_GB: note(
    "Keep 50 GB free on the texture cache drive.",
    "The DirectStorage texture cache store leaves this many GB free on its drive before it stops storing. Default 50; set 0 to turn the floor off.",
    "Protects disk space; lower it only if the drive is small.",
  ),
  LARP_LOW_RAM_GUARD: note(
    "Free memory when the PC runs low on RAM.",
    "When free RAM is low, the layer gives back its decoded DirectStorage cache and takes the driver's shader cache out of its working set. Turn off to disable the guard.",
    "Acts only under memory pressure; may cost a short reload of decoded data.",
  ),
  LARP_FRAME_PACING: note(
    "Block on picture flips for steadier frame timing.",
    "On by default. An adaptive pacer waits on picture flips and resets its history after a gap over 250 ms, and pauses while frame generation is active. Turn off for the old pacing.",
    "May steady frame delivery; not measured on every setup.",
  ),
  LARP_FRAME_WAITABLE_TIMER: note(
    "Wait on a reusable high-resolution frame timer.",
    "On by default. Frame waits use a reusable per-thread high-resolution Windows waitable timer instead of the old sleep and spin path. Turn off to restore the old wait path.",
    "Timer wait only; no change to game work.",
  ),
  LARP_VSYNC: note(
    "Present with VSync and exact refresh divisors.",
    "Off by default. When enabled, presents use VSync interval 1 with exact refresh-divisor holding for native caps and bounded flip draining. Leave off to keep interval-0 presents and tearing flags.",
    "Optional; turn on only if you want VSync.",
  ),
  LARP_ROAD_NORMAL_GRADIENTS: note(
    "Fix road normal gradients in translated shaders.",
    "A translator rule rewrites road material normal gradients with fine derivatives at the coordinate join and SampleGrad reads. It uses a local by-hash list; turn off to disable. Rebuilds the shader cache.",
    "Only affects the listed road shader programs.",
  ),
  LARP_READBACK_BOX: note(
    "Copy only the requested box in texture read-backs.",
    "On by default. Texture read-backs honor the destination corner and the source box or selected mip footprint, landing only the copied rows so untouched destination bytes survive. Turn off for the old whole-footprint path.",
    "Fixes read-back edge cases; no change to ordinary draws.",
  ),
  LARP_TEX_SHAPE_CACHE: note(
    "Bound the texture shape cache.",
    "On by default. Cached texture shapes are bounded with FIFO eviction and evicted footprints release outside the lock. Turn off for the old unbounded map.",
    "Memory bound only; the same shapes are answered.",
  ),
  LARP_DS_PS5_FEEL: note(
    "Apply the PS5 haptic feel when a PlayStation pad is connected.",
    "Auto installs the PS5 gain mixes, vehicle engine haptics and pad shake levels when a PlayStation pad is open; 1 forces it and 0 disables it. Actuator gain defaults to 0 dB with the PS5 gain patch, otherwise 8 dB.",
    "Only acts while a PlayStation pad is connected.",
  ),
  LARP_DSTORAGE_INFLATE_RECLAIM: note(
    "Recover from decode memory shortfalls.",
    "On by default. When a decode-buffer allocation fails, optional queued store copies are shed and the allocation retries once. Turn off to restore the old allocation path.",
    "Only acts when streaming memory runs short.",
  ),
  LARP_PANEL_KEY: note(
    "Choose the key that cycles the performance overlay.",
    "Any function key except F10, Insert, Home, End, Page Up, Page Down, Pause, Scroll Lock or Print Screen. F10 stays the settings menu key and off disables the shortcut. Also in the in-game settings.",
    "Shortcut only.",
  ),
  LARP_SWAPCHAIN_BUFFERS: note(
    "Choose how many native swap chain buffers to use.",
    "Native (non-Streamline) swap chains default to three buffers. Set 2 to restore the old count, or 3 to 4 to tune latency and smoothness. Streamline DLSS-G keeps four buffers.",
    "Display pipeline setting; change it if you see pacing trouble.",
  ),
  LARP_PRESENT_MAX_INFLIGHT: note(
    "Limit how many presents wait in flight.",
    "Auto keeps at most buffers minus two presents in the air when frame generation is off and no Reflex present frame is open. Set 1 to 8 to choose a limit, or 0 to disable it.",
    "Pacing only.",
  ),
  LARP_SL_PRELOAD: note(
    "Load Streamline at startup even with frame generation off.",
    "Off by default. Streamline normally loads only when DLSS frame generation or the Streamline generator is chosen. Turn on to preload it anyway.",
    "Startup time only.",
  ),
  LARP_HAIR_TABLES: note(
    "Snapshot hair colour uploads at recording time.",
    "On by default. Hair colour-table uploads are captured when recorded, the hair resolve is classified once per pipeline and its table views are tracked on direct and indirect dispatches. Turn off for deferred fills.",
    "Rendering correctness; no change when hair tables are not used.",
  ),
  LARP_FED_CBV_SNAPSHOT: note(
    "Snapshot fed frame-heap constant buffers.",
    "On by default. Unaligned fed constant buffers copy from the fed card buffer, CPU-written ranges snapshot in list preludes, GPU-written ranges stay inline and recycled scratch tails are zeroed. Turn off for deferred fills.",
    "Rendering correctness.",
  ),
  LARP_PROMOTED_CBV_BOUNDS: note(
    "Bind table constants to their real descriptor size.",
    "On by default. Table constant views use the actual descriptor size instead of a 256-byte-rounded window, and entries read at computed offsets or past their size stay out of the unbounded title heap view. Turn off for the old window.",
    "Descriptor binding safety.",
  ),
  LARP_DRIVER_CACHE_PRESSURE_TRIM: note(
    "Trim mapped driver cache views under RAM pressure.",
    "On by default. Once a second the layer samples commit and physical RAM headroom with hysteresis and takes mapped driver-cache views out of the working set once at pressure onset. Turn off to disable; the driver cache trim switch is respected.",
    "Memory pressure only.",
  ),
  LARP_FINITE_BLOOM: note(
    "Clamp image reads in bloom and composite programs.",
    "Off by default. When enabled, float image reads of the two bloom and composite programs are clamped finite. Keep off unless testing: clamping every read of the first program brings a dark rectangle artifact.",
    "Experimental; known artifact on one program.",
  ),
  LARP_DECAL_FINITE_MATH: note(
    "Guard decal roots and reciprocals against bad input.",
    "On by default. Roots and reciprocals in the projected-decal classification and resolve programs return zero for zero or non-finite input instead of producing NaN. Turn off to restore unguarded math.",
    "Shader math safety.",
  ),

  LARP_HEAP_PASS_PARALLEL: note(
    "Build the per-frame heap pass in parallel.",
    "On by default. The per-frame GPU heap view pass is built by a persistent work-stealing pool in 32-slot chunks, with workers boosted off EcoQoS. Turn off to restore the serial pass.",
    "Cuts frame recording time on busy frames; serial fallback keeps the old behaviour.",
  ),
  LARP_COPY_MEMO: note(
    "Remember shadow-copy lookups within a list.",
    "On by default. A thread-local weak memo of 8,192 slots remembers shadow-copy lookups for draw binds and the heap pass, invalidated when the list, stage or frame changes. Turn off for uncached lookups.",
    "Reduces repeated descriptor and copy lookups while recording.",
  ),
  LARP_HEAP_PASS_TRACE_MS: note(
    "Log slow heap passes with their counts.",
    "When a heap pass takes at least this many milliseconds, a line records elapsed time, slots, written, released, changed and all and parallel flags. Zero turns the log off.",
    "Diagnostic only; helps find slow recording frames.",
  ),
  LARP_WAVEC_BARRIERS: note(
    "Remove redundant shared-memory barriers in shaders.",
    "On by default. The shader optimizer merges or removes redundant thread-group shared-memory barriers in translated compute shaders. Turn off to keep every barrier. Rebuilds the shader cache.",
    "Shader optimizer pass; output stays deterministic.",
  ),
  LARP_FINITE_LEGACY_MUL: note(
    "Prune legacy multiplies that cannot affect finite output.",
    "On by default on NVIDIA and Intel. Legacy multiply sequences proven to produce finite output are shortened; on AMD the pass stays off unless enabled. Turn off to keep the original sequence. Rebuilds the shader cache.",
    "Smaller shader code; off on AMD for safety.",
  ),
  LARP_REG_OPT: note(
    "Relieve shader register pressure.",
    "On by default. The optimizer sinks inputs, rematerializes constant-buffer loads and promotes uniform values to uniform registers to lower register pressure. Turn off to disable. Rebuilds the shader cache.",
    "Shader optimizer pass.",
  ),
  LARP_EXCHANGE_BANKS: note(
    "Double-buffer wave exchange in split compute shaders.",
    "On by default. Wave64 compute split across two Wave32 halves alternates two exchange banks instead of reusing one. Turn off for the old exchange. Rebuilds the shader cache.",
    "May reduce exchange stalls in split compute shaders.",
  ),
  LARP_TILE_BALANCE_CLAMP: note(
    "Clamp the shadow tile balance cost.",
    "On by default. The ray-traced shadow tile balance cost is clamped to its valid range, matching the upstream shader rule. Turn off to disable. Rebuilds the shader cache.",
    "Shader rule for ray-traced shadow tiles.",
  ),
  LARP_SOUND_LEGACY_MULS: note(
    "Fix legacy sound multiplies in translated shaders.",
    "A local by-hash list under LARP_BY_HASH_DIR rewrites legacy sound multiply sequences for the listed programs. Turn off to disable. Rebuilds the shader cache.",
    "Only affects listed sound programs.",
  ),
  LARP_COLD_PSO_EVICT: note(
    "Let cold host pipelines go and rebuild them later.",
    "Off by default. A host pipeline unused for a while is let go and made again from its saved blob on the next draw. Turn on to save memory on long sessions; keep off for the old retention.",
    "Memory saving only; default off as upstream.",
  ),
  LARP_COLD_PSO_AFTER_S: note(
    "Choose how long a cold pipeline is kept.",
    "With cold pipeline eviction on, a host pipeline not used for this many seconds is let go. Unset uses 120 seconds, or 90 seconds on cards of 12 GB or less; values below 30 are raised to 30.",
    "Only matters when cold pipeline eviction is enabled.",
  ),
  LARP_DSTORAGE_LOW_IO_PRIO: note(
    "Give bulk streaming reads low I/O priority.",
    "Off by default. Reopened DirectStorage reader handles used for bulk reads are hinted as low I/O priority so foreground mip reads go first. Turn on to try it; Wine ignores the hint.",
    "May steady foreground streaming under heavy I/O; default off.",
  ),
  LARP_DSTORAGE_MIP_NORMAL_PRIO: note(
    "Keep foreground mip reads at normal priority.",
    "On by default. Mip reads and high-priority streaming requests use a normal-priority reader handle instead of sharing the bulk handle. Turn off to keep them on the bulk handle.",
    "Priority separation for streaming reads.",
  ),
  LARP_LOG_HITCH_DETAIL: note(
    "Log where a long frame spent its submission time.",
    "When a hitch report is made, a line shows the lock, prep, refresh, send, async submit, sync submit and relay wait breakdown. Needs a non-zero hitch threshold. Off by default.",
    "Diagnostic only.",
  ),
  LARP_FG_F9_ACCEPTED_PRESENT: note(
    "Count generated frames only after an accepted Present.",
    "On by default. The F9 monitor adds generated frames only when the preceding Present returned success, so a refused present does not inflate the count. Turn off for the old unconditional count.",
    "Monitor accounting only.",
  ),
  LARP_CARD_CBV_ZERO_PAD: note(
    "Zero-pad short card constant-buffer copies.",
    "On by default. Card constant buffers copied from a host copy that is not a multiple of 256 bytes get a zero pad to the end of their aligned slot, so stale bytes cannot be read. Turn off for the old copy.",
    "Rendering safety for short constant buffers.",
  ),
  LARP_DISPLAY_MODE_ROW: note(
    "Use one display mode row in F10.",
    "On by default. F10 shows Windowed, Borderless and Fullscreen in one row, migrates the old fullscreen option once and keeps Alt+Enter in sync. Turn off for the old Fullscreen row and switching.",
    "Display settings only.",
  ),
  LARP_WINDOW_MODE: note(
    "Choose windowed, borderless or fullscreen at launch.",
    "Windowed, borderless or fullscreen (fullscreen and borderless both cover the monitor through the layer window). Unset lets the F10 display mode row or the old fullscreen setting decide. An explicit row in settings.ini wins over this variable.",
    "Display mode only; takes effect at startup.",
  ),
  LARP_GEOMETRY_CHUNK_MB: note(
    "Choose 1 or 2 MiB chunks for streamed geometry.",
    "Streamed geometry large reserved buffers get their card memory in 1 or 2 MiB chunks instead of 4 MiB. Unset keeps 4 MiB; other values warn and keep 4 MiB.",
    "Memory layout only; may change how much geometry memory is held.",
  ),
  LARP_SHADER_CACHE_FAST_WRITE: note(
    "Write shader cache entries without a flush per entry.",
    "Off by default. Cache entries are written with a checksum trailer and no per-entry flush; torn entries are detected, removed and rebuilt. Upstream measured no speed gain, so it stays off.",
    "Cache durability option; default off.",
  ),
  LARP_REFLEX_CPU_SLEEP: note(
    "Adapt Reflex pre-tick sleep to CPU load.",
    "Auto (unset) watches NVAPI latency reports and skips or resumes the pre-tick sleep as the CPU load changes, keeping markers active. Always restores the old sleep every tick; never skips sleep unless frame generation or a frame limit holds.",
    "May reduce input latency when the CPU is the limit.",
  ),
  LARP_CS_SPIN_FLOOR: note(
    "Set a minimum spin time for critical sections.",
    "When enabled with a value from 1 to 16384 cycles, the layer raises the critical-section spin count floor (halved on Intel long-PAUSE hosts). Zero or unset leaves it off.",
    "Opt-in timing experiment; default off.",
  ),
  LARP_SHARPEN_IDLE_TRIM: note(
    "Free sharpening scratch when idle.",
    "On by default. Sharpen scratch and copy targets are released after 240 idle frames and when sharpening is disabled. Turn off to keep them allocated.",
    "Saves memory while sharpening is idle.",
  ),
  LARP_WARP_IDLE_TRIM: note(
    "Free Frame Warp targets when idle.",
    "On by default. Frame Warp margin targets and the output copy are released when Frame Warp is disabled or idle. Turn off to keep them allocated.",
    "Saves memory when Frame Warp is not in use.",
  ),
  LARP_RR_IDLE_GUIDES: note(
    "Free decoded RR guides when Ray Reconstruction is not used.",
    "On by default. Decoded guide target textures are released when Ray Reconstruction is refused, falls back or is inactive, and made again on the next RR frame. Turn off to keep them cached.",
    "Saves memory when RR is off or refused.",
  ),
  LARP_CREATED_HINTS_SPLIT: note(
    "Keep draw hints apart from creation records.",
    "On by default. Draw hint lists are split from creation records and use their own fast set and lock, reducing contention on first draws. Turn off for the old shared lock.",
    "Recording contention only.",
  ),
  LARP_PIPELINE_LOOKUP_FAST: note(
    "Reuse root-signature lookup buffers.",
    "On by default. Root-signature lookups reuse thread-local key storage and format the shader name once per pipeline instead of allocating and formatting on every use. Turn off for fresh allocations.",
    "Reduces allocation during pipeline creation.",
  ),
  LARP_RESIDENCY_FAST_SETTLE: note(
    "Query only the matching paging fence when settling.",
    "On by default. During normal publication, residency settlement checks only the fence that matches the request instead of pruning every pending fence first. Turn off for the old prune-all path.",
    "Reduces bookkeeping on texture residency.",
  ),
  LARP_CORES: note(
    "Choose which CPU cores run the game and the layer workers.",
    "Auto keeps the game on its preferred AMD L3 domain and runs layer workers on the other CCD when at least eight fastest-class processors remain; fast restores the earlier core binding, title passes the console masks through and free binds nothing.",
    "Split CCDs is the default on multi-CCD AMD hosts; fast restores the old placement.",
  ),
  LARP_RR_RAW: note(
    "Use Beer RR raw reflections with DLSS Ray Reconstruction.",
    "Off by default. Needs an NVIDIA RTX card and DLSS Ray Reconstruction, plus LARP_RR_RAW_TITLE set to beer for the title hooks. Raw reflections override LARP_RR_RT_BLEND while enabled.",
    "Experimental raw reflection path. Leave off unless testing Beer RR.",
    'watch', 'check reflections',
  ),
  LARP_RR_RAW_TITLE: note(
    "Choose how Beer RR prepares the title for raw reflections.",
    "Beer applies the standard raw-reflection title mode, hooks installs only the title hooks, and full applies both. Beer needs LARP_RR_RAW set to 1 and DLSS Ray Reconstruction ready at boot.",
    "Leave off unless using Beer RR raw reflections.",
    'watch', 'check reflections',
  ),
  LARP_RR_RAW_KEEP: note(
    "Choose which ray tracing programs keep their original shaders.",
    "A hexadecimal mask of up to three digits. 0x444 is the tested default. Other masks are diagnostics only and can change or break reflections.",
    "Only change this when diagnosing a raw reflection fault.",
    'watch', 'check reflections',
  ),
  LARP_RR_RAW_GUIDES: note(
    "Keep the water and glass reflection guide layers.",
    "On by default. Raw reflections restore the guide layers used for water and glass reflections. Turn guide layers off only to test without them.",
    "Helps reflections stay stable around water and glass.",
    'watch', 'restores guide layers',
  ),
  LARP_RR_RAW_SPECMV: note(
    "Enable experimental specular motion vectors for Beer RR.",
    "Off by default. Diagnostics builds use this experimental specular motion vector path. Normal play should leave it off.",
    "Diagnostic experiment only.",
    'watch', 'check moving reflections',
  ),
  LARP_RR_RAW_PROBE: note(
    "Log reflection probe details while Beer RR runs.",
    "Off by default. Sparse records occasional probe frames; Full logs every reflection probe frame and needs diagnostics. Leave off unless collecting a log.",
    "Diagnostic logging only.",
  ),
  LARP_RR_HIT_DISTANCE: note(
    "Give DLSS Ray Reconstruction the reflection hit-distance guide.",
    "On by default. Supplies the specular hit-distance guide so reflections move with their own depth. Set to 0 or off to omit the guide. Needs a compatible Ray Reconstruction setup to matter.",
    "Turn off only to compare reflection stability or diagnose a fault.",
    'safe', 'steadier reflections',
  ),
  LARP_RR_HIT_SOURCE: note(
    "Choose where the hit-distance guide is read from.",
    "Post-spatial is the default snapshot at the reflection temporal resolve. Pre-spatial reads the earlier spatial filter buffer instead for comparison.",
    "Only change this for A/B comparison of reflection trails.",
    'watch', 'varies by scene',
  ),
  LARP_RR_HIT_FILTER: note(
    "Choose how hit distance is decoded and filtered.",
    "Bilateral is the default decode filter. Nearest keeps raw rows and Legacy uses the older filter. Switch only while comparing reflection stability or diagnosing faults.",
    "Leave on the preferred filter unless testing.",
    'watch', 'varies by scene',
  ),
  LARP_RR_DENOISER: note(
    "Choose how ray-traced reflections are denoised.",
    "Stock uses the default reflection denoiser, Light uses a lighter pass and Raw bypasses reflection denoising. Compare still scenes before keeping another choice.",
    "Stock is the safest choice for most players.",
    'watch', 'check reflection noise',
  ),
  LARP_RR_RT_BLEND: note(
    "Choose how opaque ray-traced reflections blend history.",
    "Off keeps stock denoising. Strip and Raw change the opaque reflection history blend and accept 0 to 1 numeric weights. Raw reflections override this switch while LARP_RR_RAW is on.",
    "Leave off unless testing reflection denoising.",
    'watch', 'check opaque reflections',
  ),
  LARP_RT_ULTRA: note(
    "Choose the RT Ultra denoiser tuning preset.",
    "Off keeps stock tuning. Auto, crisp, max and raw select the available live denoiser presets. Crisp is the usual starting point for testing.",
    "Leave off unless using RT Ultra tuning.",
    'watch', 'varies by scene',
  ),
  LARP_RT_EXPERIMENTAL: note(
    "Enable experimental Q2 and newer ray tracing paths.",
    "Off by default. Only an explicit 1 turns on experimental ray tracing beyond the tested guard paths. Expect visual faults and possible crashes on unsupported hardware.",
    "Testing only; can break ray tracing output.",
    'risky', 'may show artifacts',
  ),
  LARP_RT_GI_ULTRA: note(
    "Allow Ultra global illumination when Q3 is ready.",
    "Off by default. When Q3 ray tracing is ready, Ultra global illumination is allowed above High. Without that condition it has no effect.",
    "Leave off unless testing Ultra GI.",
    'watch', 'check lighting',
  ),
  LARP_RT_Q3_PROBES: note(
    "Choose the ray tracing Q3 probe count.",
    "32 probes is the default. 16 and 8 lower the probe count for comparison. Other values warn and fall back to 32.",
    "Only change this while comparing Q3 lighting.",
    'watch', 'varies by scene',
  ),
  LARP_RT_PROBE_ATLAS_32: note(
    "Raise the radiance probe atlas from 16 to 32 cells.",
    "Off by default. The larger atlas can improve radiance probes but breaks interior mirror reflections with bright colour blowouts. Turn it off if mirrors look wrong.",
    "Known artifact risk in interior mirrors.",
    'risky', 'can break mirrors',
  ),
  LARP_FULL_REFLECTIONS: note(
    "Trace reflections at full detail at every quality level.",
    "Off by default. Uses the full reflection grid at every quality level, as the title's Ultra preset does. Costs some GPU time.",
    "Opt-in picture quality; not measured on this rig yet.",
  ),
  LARP_MNK_TOLERANT: note(
    "Keep keyboard and mouse on past one bad bindings line.",
    "On by default. One unreadable line in bindings.ini no longer turns the direct layout off at startup; readable keys of an action list stay. A file saying Enabled off stays off.",
    "Turn off for the old strict parser.",
  ),
  LARP_SAMPLER_UPSCALER_BIAS: note(
    "Add the title's extra upscaler LOD bias to material textures.",
    "Off by default. Adds the title's second LOD bias word to dynamic samplers. Can sharpen distant textures under upscaling, or add shimmer and moire with DLSS Ray Reconstruction.",
    "Default off; opt in if you want sharper mip selection.",
  ),
  LARP_RR_CAMERA_RH: note(
    "Use a right-handed RR camera matrix sanity check.",
    "Off by default. An opt-in algebraically equivalent right-handed camera pair for A/B testing of DLSS Ray Reconstruction cameras.",
    "A/B only; leave off for normal play.",
  ),
  LARP_RR_DECODE_RING: note(
    "Keep several RR guide output sets sized by VRAM and render size.",
    "On by default. A VRAM and render-size gated output ring for RR guide decode; transient allocation misses fall back for the frame without latching RR broken.",
    "Turn off to restore the old single output set.",
  ),
  LARP_VRAM_PRESSURE: note(
    "Lower streamed texture detail under sustained VRAM pressure.",
    "On by default. Adapts streamed texture detail under sustained allocation refusals, over-target or over-budget card use, with hysteresis and recovery.",
    "Not measured on this rig yet; turn off to keep fixed texture detail.",
  ),
  LARP_RR_SANITIZE_COLOR: note(
    "Clamp NaN, Inf and extreme HDR pixels before DLSS Ray Reconstruction.",
    "On by default. Sanitizes the HDR color buffer before NGX so invalid raw-reflection pixels cannot poison temporal history into bright noisy blobs.",
    "Turn off only for A/B debugging.",
  ),
  LARP_DLSS_RR_MASK: note(
    "Feed combined reactive, transparency and HDR firefly masks to DLSS Ray Reconstruction.",
    "Defaults to bias mode. Combines the title's reactive and transparency masks with a 3x3 HDR firefly guard into DLSS-RR's bias mask.",
    "Set off to disable the mask pass, or responsivity for alternate binding.",
  ),
  LARP_DLSS_JITTER_32: note(
    "Use at least 32 jitter phases for DLSS Ray Reconstruction.",
    "On by default. Keeps a 32-phase minimum jitter sequence for Ray Reconstruction even at higher render scales.",
    "Turn off to restore the older 8-phase minimum.",
  ),
  LARP_VRAM_TRIM: note(
    "Trim idle video memory proactively in the background.",
    "Age-tiered background trimmer releases stale caches, cold shadow buffers, cold textures and spare ray tracing slabs before VRAM reaches hard budget limits.",
    "Reduces spikes during long sessions on 12 to 16 GB cards; turn off to compare older eviction timing.",
  ),
  LARP_MID_TIER_COMPACT: note(
    "Compact fragmented 32 MiB streamed texture heaps on cards under 16 GiB.",
    "On by default on 8 to 16 GB cards. Relocates textures out of sparse 32 MiB heaps into fuller ones so emptied heaps return to the driver.",
    "Reclaims hundreds of megabytes of stranded texture-heap holes during long drives; turn off to compare.",
  ),
  LARP_COMMIT_GIVE_BACK: note(
    "Reclaim spare pools and retry once after an out-of-memory refusal.",
    "When a GPU heap allocation is refused, the layer reclaims spare cached memory once and retries the allocation before failing.",
    "Helps avoid spurious out-of-memory refusals under transient spikes; turn off to fail immediately.",
  ),
  LARP_CARD_POOL: note(
    "Pack small device-local buffers into shared 4 MiB heaps.",
    "On by default. Places small overwrite-before-read UAV buffers into shared 4 MiB heaps so individual allocations do not waste VRAM or kernel handles.",
    "Turn off to fall back to individual committed buffers for comparison.",
  ),
  LARP_UPSCALER_ROOM_MB: note(
    "Reserve VRAM headroom for upscaler and frame generation under the placement cap.",
    "Sets how many megabytes of headroom to keep below the card placement cap for frame generation and upscaler working sets.",
    "Auto reserves room on smaller budgets under 16 GiB; set explicitly to tune headroom on any card.",
  ),
  LARP_DLSS_SR_IDLE_RELEASE: note(
    "Release the idle DLSS Super Resolution feature while Ray Reconstruction runs.",
    "Frees the unused Super Resolution working set when Ray Reconstruction is active so both denoisers do not sit in VRAM together.",
    "Saves VRAM under DLSS-RR; turn off to keep SR allocated for faster toggling.",
  ),
  LARP_LOW_MEMORY: note(
    "Enable low-memory VRAM guards and tighter feature retention.",
    "Treats the session as memory-constrained so optional upscaler and cache headroom checks act conservatively.",
    "Leave off unless diagnosing or playing on a tight VRAM budget.",
  ),
  LARP_KEPT_FLOOR_MB: note(
    "Keep a small retained mip cache floor even over the VRAM budget.",
    "Sets the minimum megabytes of kept texture mips preserved during over-budget eviction. Default 0 allows full eviction under pressure.",
    "Raising the floor trades VRAM headroom against repeated texture reloads.",
  ),
  LARP_KEPT_RAM_GATE: note(
    "Gate the large kept texture mip cache on free system RAM and commit.",
    "On by default. Scales down or skips large kept-mip caches when system RAM or commit headroom is tight.",
    "Turn off to ignore host RAM headroom when sizing the kept mip cache.",
  ),
  LARP_RT_OWN_COMPACTION: note(
    "Compact static ray-tracing BLAS structures to save VRAM.",
    "On by default on supported GPUs. Compacts static acceleration structures after build, reducing BLAS VRAM substantially.",
    "Turn off to keep uncompacted static BLAS allocations for comparison.",
  ),
  LARP_RT_SPARE_SLABS: note(
    "Cap how many spare ray-tracing slabs stay pooled.",
    "Limits retained spare RT slabs and lets the VRAM trimmer release idle ones when pressure rises. Default 4, capped at 32.",
    "Lower values save VRAM; higher values reduce slab reallocations during heavy streaming.",
  ),
  LARP_RT_TRANSIENT_POOL: note(
    "Reuse transient UAV scratch buffers across ray-tracing recording calls.",
    "Pools temporary ray-tracing UAV buffers between recording passes instead of creating and dropping them each frame.",
    "Reduces allocation churn and transient VRAM spikes.",
  ),
  LARP_GATHER_BARRIERS: note(
    "Choose barrier grouping for BVH gather dispatches.",
    "Accepts auto, on or off. Auto enables extra gather barriers on non-NVIDIA GPUs for safe synchronization.",
    "Leave on auto unless comparing synchronization behavior on your GPU.",
  ),
  LARP_LOAD_VEC: note(
    "Align and coalesce scalar raw-buffer shader loads.",
    "On by default. Propagates proven 8/16-byte alignment and coalesces contiguous float raw-buffer loads into v2/v3/v4 vectors during DXIL translation.",
    "Turn off for A/B testing; changing this switch rebuilds the shader cache once.",
  ),
  LARP_PHI_FORWARDERS: note(
    "Fold trivial empty PHI forwarders during DXIL optimization.",
    "On by default. Removes 0-ULP empty pass-through PHI blocks to simplify control flow and shrink translated shaders.",
    "Turn off for A/B testing; changing this switch rebuilds the shader cache once.",
  ),
  LARP_CBV_REMAT: note(
    "Rematerialize host CBV loads in high-register-pressure shaders.",
    "On by default. Reduces register spills in heavy shaders (>= 120 live registers) by rematerializing host constant-buffer reads near their uses.",
    "Turn off for A/B testing; changing this switch rebuilds the shader cache once.",
  ),
  LARP_LOCAL_SCHED: note(
    "Schedule intra-block loads and ALU work for lower GPU latency.",
    "On by default. Runs latency-aware local instruction scheduling and narrowing sinks on large DXIL blocks (>= 64 instructions).",
    "Turn off for A/B testing; changing this switch rebuilds the shader cache once.",
  ),
  LARP_FUSE_CBV_ROWS: note(
    "Fuse adjacent scalar constant-buffer rows into vector reads.",
    "On by default. Combines matching scalar cbuffer row reads during DXIL optimization across all shaders.",
    "Turn off for A/B testing; changing this switch rebuilds the shader cache once.",
  ),
  LARP_BUFFER_RADIX: note(
    "Use a lock-free 2-level radix page table for GPU buffer lookups.",
    "On by default. Replaces contended map locks on the draw/compute hot path with an atomic 64 KiB page table and thread-local cache.",
    "Turn off to fall back to the legacy locked buffer map.",
  ),
  LARP_FED_DIRECT: note(
    "Sub-allocate small fed buffers in ReBAR GPU_UPLOAD slabs.",
    "Auto (default) enables 4 MiB GPU_UPLOAD slabs on cards under 16 GiB VRAM (including 16 GB GPUs reporting just under 16 GiB) to reduce copy-slab traffic and VRAM overhead.",
    "Set to all to force on 24 GB+ GPUs, or 0 to disable.",
  ),
  LARP_REBAR_UPLOADED: note(
    "Back uploaded buffers directly in ReBAR GPU_UPLOAD memory.",
    "Off by default. Experimental opt-in for resizable-BAR GPUs to place uploaded buffers directly in GPU_UPLOAD heaps.",
    "Leave off unless testing ReBAR upload behavior.",
  ),
  LARP_RAM_TRIM: note(
    "Incrementally trim cold mapped NVIDIA shader-cache pages from RAM.",
    "Off by default. Periodically unlocks cold shader-cache working-set slices in 4 MiB chunks (<= 2 ms budget) once pipelines finish compiling.",
    "Turn on to lower system RAM footprint on 16-32 GB PCs.",
  ),
  LARP_CAS_SHARPEN: note(
    "Default upscaler sharpening to AMD FidelityFX CAS.",
    "On by default when LARP_SHARPEN_MODE is unset. Uses AMD CAS for cleaner edge sharpening with less ringing than NIS.",
    "Turn off (0) to default back to NVIDIA Image Scaling (NIS). LARP_SHARPEN_MODE always overrides this switch.",
  ),
  LARP_HDR_AUTO: note(
    "Automatically switch Windows HDR on for the game monitor.",
    "On by default when HDR is enabled (LARP_HDR=1). Turns Windows HDR on for the chosen monitor if supported and restores SDR when the game exits.",
    "Turn off (0) to leave Windows HDR unchanged.",
  ),
  LARP_DLSS_REACTIVE: note(
    "Bind title reactive and transparency masks on DLSS Super Resolution.",
    "Off by default. Set to 1 for DLSS Preset F (per NVIDIA Programming Guide §3.15) or force to test on any SR preset. Independent of Ray Reconstruction masks.",
    "Leave off for modern transformer presets unless A/B testing ghosting.",
  ),
  LARP_TITLE_PRIORITY_MAX: note(
    "Cap title job thread priority on smaller CPU pools.",
    "Defaults to 0 (Normal) on 6-core/12-thread and smaller pools so layer threads keep headroom; audio threads at TIME_CRITICAL are always preserved. Set to 1 for Above Normal or off/none to unclamp.",
    "On larger CPUs this is unclamped unless set explicitly.",
  ),
  LARP_GPU_COUNTERS: note(
    "Warn when other apps use substantial video memory during play.",
    "Off by default. Polls Windows GPU counters every 10 seconds and logs a warning if another process holds 300 MiB or more of VRAM.",
    "Helpful for spotting browser tabs, recorders or overlays eating headroom.",
  ),
  LARP_DS_BT_BUFFER_MS: note(
    "Set the wireless DualSense Bluetooth haptics buffer size.",
    "Defaults to 64 ms (range 8 to 255 ms; previously 255 ms). Lower values cut haptics latency over Bluetooth; raise if audio crackles on weak links.",
    "Applies only when DualSense haptics run over Bluetooth.",
  ),
  LARP_DS_BT_MIN_RATE: note(
    "Pause Bluetooth haptics if the wireless report rate drops too low.",
    "Defaults to 100 Hz with a 10-second recovery window so a congested Bluetooth radio does not stall input. Set 0 to disable the guard.",
    "Wired USB connections are unaffected.",
  ),
  LARP_DS_RUMBLE_SYNTH: note(
    "Blend synthesized rumble without muting game audio haptics.",
    "Off by default. Uses ducked USB/Bluetooth rumble synthesis so standard motor rumble events layer gently under DualSense audio haptics instead of muting them.",
    "Turn on for richer tactile feedback in games mixing rumble and audio haptics.",
  ),
  LARP_DS_LOW_BATTERY_PULSE: note(
    "Pulse the lightbar gently when wireless DualSense battery is low.",
    "On by default. Flashes a subtle lightbar pulse when an uncharged Bluetooth DualSense drops to 15% battery or below. Set 0 to turn it off.",
    "Has no effect while plugged in over USB.",
  ),
  LARP_DS_IDLE_MINUTES: note(
    "Auto-power-off an idle wireless DualSense controller.",
    "Off by default (0). Powers off a Bluetooth DualSense after N idle minutes (up to 240), ignoring tiny gyro drift.",
    "Helps preserve battery between sessions.",
  ),
  LARP_PRELUDE_COPIES: note(
    "Record small plain buffer drains inline on the graphics submission.",
    "Off by default. Opt-in (v73) path that records plain buffer drains under 2 MiB (32 MiB on NVIDIA) inline on the graphics submission instead of a prelude list.",
    "Experimental CPU-overhead optimization; leave off unless testing.",
  ),
  LARP_GLOBAL_TABLE_STRIPES: note(
    "Use a 64-stripe lock on the global descriptor table.",
    "Off by default. Opt-in (v73) per-block 64-stripe lock for the global descriptor table to reduce contention across concurrent recording threads.",
    "Experimental contention optimization; leave off unless testing.",
  ),
}
