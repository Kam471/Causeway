## Causeway 2.4.0 · Layer v56

**Change a game setting before you launch.** Press **Ctrl+K**, search for **F10** and open the editor. You can search 35 settings, review the effect on frame timing and undo the last save. Your profile stays in place.

### See where frames slow down

- **FPS monitor** now has an optional timing row. Check the median, p95, p99 and longest interval. The row says whether it measures rendered frames or submissions. With Streamline it shows rendered frames.
- Add **temperature**, **board power** or both on supported NVIDIA systems. Readings come from the driver and stay hidden if the game GPU cannot be identified.
- Open **Session history** to compare runs, check video memory headroom and preview a PNG to copy or save. The report uses numbers and preset labels. File paths and log messages stay out of it.
- **Output and window size** in the report can reveal downscaling, including on a remote desktop. VI-Ultrawide shows what sets your resolution. **Center 16∶9** adjusts the HUD to suit the selected aspect ratio.

### Controls and startup

- Switch the game settings key to **F6** if a mod uses F10. Try **Quick** or **Fast** controller polling in Controls. **Standard** remains the default.
- DualSense trigger resets get a second chance if the first report fails. An optional throttle notch adds a bump around 70% of R2 travel. Fast mouse wheel steps remain separate after a late input check.
- Sampler slots beyond the requested count keep linear filtering. **Yield at frame start** keeps the short wait enabled by default. A longer spin made the slowest frames worse in our local tests.
- Changes to frame timing, audio and controls can reuse a warm startup index. A different rendering configuration still gets its own check. The shader cache key stays the same.
- If a download finishes while you are playing or preparing shaders, the launcher can resume the update when idle. A successful shader clear also clears the ready message. Background file and cache checks ignore stale results.

Keep your current play folder. The update preserves your profiles, settings and saves. To try a different frame cap for one run, choose **Play once** from a profile.

[Measurements](https://github.com/Kam471/Causeway/blob/v2.4.0/docs/performance.md#layer-v56-measured-on-one-pc) · [Switches](https://github.com/Kam471/Causeway/blob/v2.4.0/docs/switches.md) · [Credits](https://github.com/Kam471/Causeway/blob/v2.4.0/CREDITS.md)
