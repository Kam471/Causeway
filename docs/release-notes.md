## Causeway 2.2.2 · Layer v54

**Direct NGX now spaces the first frame in each generated group.** On one RTX 5070 Ti system at 4×, p95 output spacing fell from 19.34 to 10.98 ms across four clean pairs. Reported output averaged 114.15 and 115.40 FPS. These are submission times. They tell us how evenly the application sent frames, with no measurement of the physical display.

**Already using Streamline?** Keep your settings. This release leaves your provider and frame cap alone.

### During play

- In **FPS monitor**, choose **Output gaps** when available. Freeze the graph to check an individual interval. Direct NGX, FSR and MVFG can report separate submissions. Streamline still shows rendered frame times and its reported output count.
- After a run, open the timeline and jump to the longest gap. Match the same mode and multiplier when comparing output intervals.
- Turn off **Space NGX groups** to restore the earlier direct timing. The layer keeps GPU completion checks in both modes.
- In **Graphics**, **Reflex wait** defaults to **On**. With NVIDIA Reflex active, **Adaptive** skips the wait only while the queue is empty. **Skip** can increase input lag. All three keep frame markers enabled.

### Profiles and run history

- When an F10 value takes priority, choose **Review** next to the affected setting. Even if you dismissed the banner, the launcher reopens it with only that row selected. Confirm to hand the setting back to the launcher, or leave it alone. The generator row warns if a saved Streamline choice may fall back to NGX.
- The controller deadzone editor explains the 90% limit and keeps the special XInput default separate from a manual percentage.
- In **Profiles**, open **Details** to see what would change, rename or duplicate a setup, or replace it with current choices. Saving over an entry requires a fresh preview. Unavailable choices stay visible in the review.
- **Share graphics** exports the graphics choices you review. Importing creates a new inactive profile. You can inspect or delete it before changing anything. The file omits personal paths, bindings, add-ons, display settings, and calibration.
- In **Graphics**, see the internal render dimensions before switching scale. **PC setup → Check apps** asks Windows once which other apps may be using video memory. Hide the list or leave the panel to clear it. No process is closed.
- **Compare sessions** shows the requested generation mode and starting cap separately from the provider's last output. It flags dissimilar settings, uneven coverage, and incomplete sessions. Export both results as a CSV without dates, paths or local labels.
- **Quiet while playing** pauses background activity indicators and controller polling. FPS readings and notifications continue. PC setup also keeps focus when a delayed recommendation arrives.
- In a small window, the side menu scrolls independently. The Play button stays in view and the output size has room for the full resolution.

### Setup and recovery

- The first graphics memory layout takes less CPU time with alias packing. Six placement checks matched all original addresses. This change concerns setup and resets.
- The layer can read F10 scale names as well as numbers. Crash headers and details are appended together where possible.
- There is no shader key change in this update. Keep your play folder. Custom launch scripts keep their selected layer until you update it.

[Measurements](https://github.com/Kam471/Causeway/blob/v2.2.2/docs/performance.md#reading-output-gaps) · [Switches](https://github.com/Kam471/Causeway/blob/v2.2.2/docs/switches.md) · [Credits](https://github.com/Kam471/Causeway/blob/v2.2.2/CREDITS.md)
