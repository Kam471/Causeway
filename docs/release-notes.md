## Causeway 2.2.0 · Layer v52

**See when frame generation drops to 1×, compare PC latency between runs, and change one setting without losing your previous choice.** The sunset icon marks Causeway in Windows, in the tray and in the launcher.

### Try it on your next run

- Open **FPS monitor** to choose a starting view. Expand **Design the F9 panel** and drag it clear of your HUD. Pick a tint, background shade, size and how many rows you want. Save the layout for your next run. **F9** cycles the in-game panels. **Shift+F9** hides the panel and brings it back. **Ctrl+F9** resets the graph and lows. The monitor shows rendered and reported FPS separately, p95 frame time, remaining VRAM budget and a reason for 1× output when one is available.
- Enable **Reflex PC latency** on supported NVIDIA setups. The F9 monitor shows a recent median as **PC**. The launcher shows the median and p95 for the latest driver report. This interval runs from simulation start to GPU completion. Controller, mouse and display delay are outside it.
- Use **F10 → Controls** to tune mouse speed and aiming separately during play. **Backspace**, **X** on Xbox or **Square** on PlayStation resets an editable row. Press again on that row to undo. Values fixed by the launcher stay protected.
- In **Play → Game settings → Graphics**, choose a base cap and multiplier together. Try 30×4 and 40×3 on a supported card. Both target 120 FPS. A higher base rate can respond faster if the GPU can sustain it. In **Profiles**, include the frame cap to switch it with the rest of your choices. Existing profiles leave the cap alone. **Undo last change** restores the cap and switches together.
- Open your recent sessions to name a run, hide a false start or compare two runs. Scrub the timeline to find 1× intervals and video memory pressure. Export a CSV of the time windows without paths, names or log text. Hiding a run leaves its file intact.

### Displays, add-ons and controllers

- Choose a supported output size, including **3840×1080** and **2560×1080**. Adjust VI-Ultrawide safe areas, camera and HUD in the launcher. Undo restores the previous file if nothing else changed it.

- Manage VISE plugins and script packages individually. A one-time solo launch can skip VISE and native mods without uninstalling them. External graphics proxies such as VI-Ultrawide can still load. Check **PC setup** for those files.
- Managed packages include VISE 0.9.1, Variable Weather Everywhere 0.2.2 and the matched FasterMP p11.201 client and server. Update both ends together. Existing custom voice bindings are preserved.
- The controls guide explains the built-in mouse and keyboard profile and controller shortcuts. Optional **Gyro aim** adds motion input while holding L2 or LT on foot with a compatible SDL3 controller. It starts off. A virtual pad passed input checks. Physical motion aiming still needs play testing. The launcher keeps your draft if a profile or a shared setup fails to save.

### Layer changes since v46

- Repeat starts can warm recently used and drawn pipelines. First starts and sparse histories still use the full list. Choose the full warm-up to favor coverage on a new route.
- Streamline rechecks a refused options change. Under video memory pressure the layer can release idle render targets earlier. These changes target interruptions around pauses and memory pressure. Long-session recovery after extended memory pressure remains unconfirmed.
- This release includes the intervening work on render targets, streaming, ray tracing, texture handling, ultrawide displays, HDR and weather. The launcher's build notes show changes for the version actually installed. The copy planner does less work on long batches in isolated tests. [Frame timing measurements](https://github.com/Kam471/Causeway/blob/v2.2.0/docs/performance.md) describe which combinations were tested. See [the switch guide](https://github.com/Kam471/Causeway/blob/v2.2.0/docs/switches.md) for individual controls.
- Provider output is an estimate of frames submitted or generated. Only a display trace can show how they reached the screen. The history summary uses focused samples at 85% GPU activity or higher after the first minute. Menus can count. Reflex values average the reported windows under sustained load.

### Install or update

Choose one download. The **x64 setup** installs for your Windows account. For the **portable ZIP**, extract to a writable folder, run `play\configure.cmd` once and open `Causeway.cmd`. Keep your existing play folder, saves, profiles and caches.

With automatic updates enabled, Causeway downloads the verified ZIP quietly and installs it on a normal quit when the game and shader preparation are idle. The next start uses the new launcher. Managed layer updates are separate and can ask before rebuilding prepared pipelines. A custom build keeps its own layer. With a recognized v52 build, the launcher can show the new controls even if an older custom script has no lines for them. Your script stays intact.

Bring your own legally obtained Xbox Series build 1.0.2.1. Neither download contains the game, DLSS, Streamline or SDL3. The installer is unsigned. Compare the download's SHA-256 with `SHA256SUMS`. See [installation help](https://github.com/Kam471/Causeway/blob/v2.2.0/docs/install.md) and [credits](https://github.com/Kam471/Causeway/blob/v2.2.0/CREDITS.md).
