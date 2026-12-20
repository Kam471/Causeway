## Causeway 2.2.1 · Layer v53

**Find the moment video memory ran short, choose which F10 settings take priority, and ease into the throttle with a keyboard.** If you are moving from 2.1, this also includes [2.2's frame monitor, session comparisons, add-on manager and new sunset icon](https://github.com/Kam471/Causeway/releases/tag/v2.2.0).

### On your next run

- In **Play → Game settings → Graphics**, look for the last run's VRAM reading. Choose **Inspect run → Find in chart** to see where headroom was lowest. Usage and the Windows budget come from the same sample. The chart and CSV show time spent over budget. If a session has no suitable measurements, the launcher leaves the reading out.
- See an in-game override on **Play**? Close the game, choose **Review** and check the rows you want the launcher to control. Keep the others with F10. **Undo** restores the previous file during this launcher session if it is still safe to do so. Each change keeps a backup beside `settings.ini`.
- Select **Mouse + keys** under **Controls** to try two optional settings with the built-in layout. **Progressive throttle** lets W reach full gas in 250, 500 or 900 ms while driving. Let go or brake with S to cut that input immediately.
- With **Adjustable trigger keys** on, hold Z for LT or X for RT. Press − or + on the main keyboard to change the last one held. Two bars show the levels. Each key starts at 50% and remembers its level for that run. Shoulder swap moves to B.

### Under the hood

- After a long wait for a texture near the video memory limit, the layer can release idle caches sooner. GPU work must still finish before the layer uses the texture. This is aimed at stalls under pressure. It does not raise the frame cap.
- Notices stay readable when a remote display and the game use different aspect ratios. The default controller layout stays the same.
- Play and session history can share the latest log read. Profiles and Undo keep pinned shader choices. Solo weather on recognized custom builds now uses the dedicated solo path.

[Performance and limitations](https://github.com/Kam471/Causeway/blob/v2.2.1/docs/performance.md) · [Switches](https://github.com/Kam471/Causeway/blob/v2.2.1/docs/switches.md) · [Credits](https://github.com/Kam471/Causeway/blob/v2.2.1/CREDITS.md)

### Install or update

Keep your current play folder. With automatic updates enabled, the launcher verifies the ZIP and installs on a normal quit while the game and shader preparation are idle. The next start uses the new launcher. Automatic layer updates are separate and can ask before rebuilding prepared pipelines. Custom scripts retain their own layer.

For a new installation, use the **x64 setup** for your Windows account, or extract the **portable ZIP** to a writable folder, run `play\configure.cmd` once and open `Causeway.cmd`. The installer is unsigned. Compare the download's SHA-256 with `SHA256SUMS`. [Installation help](https://github.com/Kam471/Causeway/blob/v2.2.1/docs/install.md)

Bring your own legally obtained Xbox Series build 1.0.2.1. The downloads exclude the game, DLSS, Streamline and SDL3.
