## Causeway 2.3.0 · Layer v55

**Try a different setup for one run.** In **Profiles → Details**, review the switches and frame cap, then choose **Play once**. Your usual profile is ready for the next start. A trial uses solo play and checks for changes again before launching.

### Play your way

- **Lagoon** adds a painted waterfront and one-click shortcuts to Graphics, Controls, Weather, Co-op and Favorites. **Compact** frees space in small windows. Choose **Classic** for the original view. All three are in **Settings → Appearance**.
- The sunset bridge moves once at startup without holding up Play. Windows and launcher motion preferences both work.
- Undo and redo up to 20 recent switch and frame cap edits with **Ctrl+Z**, **Ctrl+Y** and **Ctrl+Shift+Z**. Text fields keep native undo. If the file has changed elsewhere, Causeway asks you to review the new state.

### Controllers and keyboards

- **Play → Controls → Test and tune** lets you check a controller before starting the game. Rest it flat, measure drift, adjust each stick and the triggers, then preview the response before saving.
- Swap A/B, X/Y or both. Adjust vibration separately from trigger resistance. With the built-in keyboard layout, **Left Alt + WASD** can work as the D-pad.
- **Button prompts** separates **Live** from **At startup**. You can also keep keyboard, Xbox or PlayStation icons. Changing the symbols leaves the input layout alone.

### Layer

- A graphics wait can finish as soon as the requested signal arrives. Urgent reads win equal-service ties. The layer reuses valid placement ranges, avoids repeat upload scans and can merge GPU writeback without building a temporary list.
- A failed allocation no longer wraps the memory counter. Windows text files that start with a UTF-8 marker retain their first pipeline entry.
- Direct NGX at 4× can space the start of each frame group more evenly. The p99 gap fell from 13.09 to 11.58 ms on average across 5 of 12 pairs on one PC. Mean Reflex PC time rose from 104.24 to 105.34 ms. The timing adjustment applies only to Direct NGX 4×. The numbers describe submissions, which may differ from display timing.

Keep your current play folder, saves and settings. This update leaves your frame generator and frame cap alone. The shader cache key is unchanged.

[Measurements](https://github.com/Kam471/Causeway/blob/v2.3.0/docs/performance.md#layer-v55-measured-on-one-pc) · [Switches](https://github.com/Kam471/Causeway/blob/v2.3.0/docs/switches.md) · [Credits](https://github.com/Kam471/Causeway/blob/v2.3.0/CREDITS.md)
