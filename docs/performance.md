# Frame delivery in Causeway

## 2.2 · 30 × 4 or 40 × 3 on Streamline?

A higher cap helps when the GPU can render frames fast enough. **Changing the cap and multiplier alone** on a 5120×1440 RTX 5070 Ti setup raised the base rate from 29.1 to 31.2 FPS. Streamline output fell from 116.4 to 93.7 FPS. Those results come from two matched pairs with Ray Reconstruction (RR) at 50% render scale.

**Trading some detail for faster response** made a larger difference. The following tests switch between RR at 50% and Super Resolution (SR) at 40%. These are whole profiles, so the results cannot isolate the effect of any one setting.

| Profile | Rendered FPS | Reported FPS | Render time p95 | Reflex PC | Rendered frames over 50 ms |
| --- | ---: | ---: | ---: | ---: | ---: |
| 30 × 4, RR at 2560×720 | 29.30 | 117.18 | 39.7 ms | 62.0 ms | 18 |
| 40 × 3, SR at 2048×576 | 36.47 | 109.41 | 34.4 ms | 52.8 ms | 1 |

Choose RR if the cleaner picture matters more. Try SR if you prefer quicker response and can accept softer reflections and detail. Neither profile sustained its 120 FPS target throughout the pass. To compare your own setup, save a profile with its cap, repeat a familiar route and compare the sessions. Keep the game in front and use **Ctrl+F9** after loading to start a fresh measurement on the panel.

### How to read these results

- Two v52 development builds each contributed one matched pair. One ran SR first and the other ran RR first. The same 30-second daytime city flight ran with a warm cache, fast ray tracing, Streamline, two buffers and Reflex. The test excluded pairs with a failed route or detected background interference. Two clean pairs out of seven leave considerable uncertainty. A longer drive or a different GPU can give different results.
- The rates and p95 values average the two runs per setting. Render time p95 is the interval that 95% of **rendered frames** stayed at or below. The last column sums both runs. The Reflex figure averages each run’s median of complete 64-report window medians after the first four seconds. It covers simulation start through GPU completion. Mouse, controller and display delays are outside that interval.
- Reported FPS is the output rate seen by the provider. The test desktop was remote and a display trace was unavailable. This test cannot establish the spacing of frames on a physical monitor. The earlier v46 display captures below measured a different quantity.

### Follow-up with add-ons

Two further clean pairs on the same flight included the managed plugins, the ultrawide bridge and variable weather. The 30 × 4 profile averaged **28.76 rendered and 115.05 reported FPS**. The 40 × 3 profile with SR at 40% averaged **35.17 rendered and 105.51 reported FPS**. The lighter profile reduced the p95 render interval from 41.9 to 35.0 ms and typical Reflex PC time from 67.1 to 56.3 ms. Across these two pairs, 19 rendered intervals exceeded 50 ms with RR and none did with SR. Provider output intervals at p95 favored RR, about 10.1 versus 11.9 ms. Both results matter when choosing between response and output cadence.

The two pairs used a v52 release candidate, RR first in each pair. Background load affected a third pair, which was excluded. Four longer day-to-night drives on a v53 candidate stayed at their selected 3× or 4× multiplier during the recorded samples. All four had background interference, so we excluded their timing from the comparison. A short run cannot establish long-session stability.

### Reading the VRAM gauge in 2.2.1

The gauge shows the lowest measured local budget minus usage during focused, busy samples after the first minute. Windows can change the budget during play. Subtracting the largest usage and smallest budget from separate samples would exaggerate the pressure. **Find in chart** selects the time window containing the lowest paired margin. Compare that section with the frame interval and generation count. No paired readings means no gauge.

A separate launcher timing check used a local 12-run history with a large current log. With warm file caches, sharing the latest read reduced the median time for the pair of history requests from 194.5 to 97.4 ms across five alternating pairs. This measures the history reader alone. It excludes application startup, WebView rendering and gameplay.

## 2.1 · Direct NGX compared with Streamline

**Keep Streamline if it works well on your PC.** It delivered the steadiest frame spacing on the heavier night drive here and supports Frame Warp. Layer v46 brings direct NGX much closer, especially downtown.

### What changed in v46

A fast counter can hide an uneven sequence of pictures. The original direct NGX path could present a burst of generated pictures and then leave one on screen for most of a rendered frame. At a 30 FPS cap, a single frame takes about 33 ms. A perfectly even 4× sequence would show one picture every 8.3 ms.

On the supported path, a dedicated queue delivers the finished pictures. A GPU signal anchors the first picture. The pacer spaces the rest using the recent time between groups. At 4× it limits how much a late frame can move the next group. This switch affects direct NGX. Streamline keeps its own scheduling.

### Results on one PC

Each row combines two warm 30-second passes. **Rendered** measures the game’s own frame rate. **Displayed** measures all pictures that reached the display, including generated ones. **p99** gives the interval that 99% of displayed frames stayed at or below. **Change** measures how much the interval typically moved from one picture to the next. Both are in milliseconds. Smaller values indicate steadier delivery. The final column counts gaps across the two passes together.

#### 4× generation

| Route | Path | Rendered FPS | Displayed FPS | p99 | Change | Over 25 ms |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| City 4× | Original NGX | 26.49 | 84.01 | 41.30 | 11.50 | 915 |
| City 4× | Paced NGX | 28.57 | 114.53 | 14.53 | 2.15 | 1 |
| City 4× | Streamline | 28.57 | 114.79 | 11.70 | 0.50 | 0 |
| Night 4× | Original NGX | 22.67 | 72.00 | 53.56 | 12.10 | 1140 |
| Night 4× | Paced NGX | 26.50 | 105.88 | 22.61 | 2.34 | 46 |
| Night 4× | Streamline | 26.42 | 107.26 | 14.26 | 0.92 | 2 |

In the night drive, direct NGX reduced the 99th-percentile gap from 53.6 to 22.6 ms. Streamline recorded 14.3 ms. Across the two passes the longest single gap was 37.5 ms on paced NGX and 31.9 ms on Streamline.

#### 2× and 3× generation

| Route | Path | Rendered FPS | Displayed FPS | p99 | Change | Over 25 ms |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| City 2× | Original NGX | 30.00 | 59.96 | 26.98 | 9.05 | 81 |
| City 2× | Paced NGX | 29.98 | 59.95 | 20.78 | 2.63 | 10 |
| City 3× | Original NGX | 26.97 | 80.93 | 33.54 | 12.53 | 942 |
| City 3× | Paced NGX | 29.72 | 88.96 | 15.15 | 2.08 | 0 |

At 2×, an even sequence under the same cap has a 16.7 ms interval. At 3× it has an 11.1 ms interval. Compare each setting against its own baseline. At 2×, the new path cut the count of intervals over 25 ms from 81 to 10. The longest individual gap increased from 31.4 to 41.6 ms, so the improvement in typical spacing still leaves occasional hitches.

<details>
<summary>Show all 20 foreground passes</summary>

| Route | Path | Pass | Rendered FPS | Displayed FPS | p99 | Longest | Over 25 ms |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| City 4× | Original NGX | 1 | 26.24 | 84.25 | 41.54 | 45.23 | 471 |
| City 4× | Original NGX | 2 | 26.74 | 83.77 | 41.07 | 43.91 | 444 |
| City 4× | Paced NGX | 1 | 28.38 | 114.13 | 14.18 | 18.29 | 0 |
| City 4× | Paced NGX | 2 | 28.76 | 114.92 | 14.87 | 31.13 | 1 |
| City 4× | Streamline | 1 | 28.48 | 114.78 | 11.84 | 18.83 | 0 |
| City 4× | Streamline | 2 | 28.66 | 114.81 | 11.55 | 19.11 | 0 |
| Night 4× | Original NGX | 1 | 22.66 | 72.03 | 53.67 | 62.52 | 572 |
| Night 4× | Original NGX | 2 | 22.68 | 71.97 | 53.45 | 61.46 | 568 |
| Night 4× | Paced NGX | 1 | 26.43 | 106.31 | 21.86 | 37.54 | 23 |
| Night 4× | Paced NGX | 2 | 26.57 | 105.45 | 23.37 | 31.82 | 23 |
| Night 4× | Streamline | 1 | 26.00 | 107.48 | 13.87 | 27.69 | 1 |
| Night 4× | Streamline | 2 | 26.83 | 107.05 | 14.65 | 31.86 | 1 |
| City 2× | Original NGX | 1 | 30.00 | 59.96 | 26.90 | 31.37 | 41 |
| City 2× | Original NGX | 2 | 30.00 | 59.96 | 27.06 | 31.25 | 40 |
| City 2× | Paced NGX | 1 | 29.97 | 59.93 | 20.84 | 41.63 | 6 |
| City 2× | Paced NGX | 2 | 30.00 | 59.97 | 20.72 | 41.30 | 4 |
| City 3× | Original NGX | 1 | 26.62 | 80.10 | 34.19 | 39.65 | 507 |
| City 3× | Original NGX | 2 | 27.32 | 81.75 | 32.90 | 39.71 | 435 |
| City 3× | Paced NGX | 1 | 29.66 | 88.78 | 15.17 | 20.03 | 0 |
| City 3× | Paced NGX | 2 | 29.78 | 89.14 | 15.12 | 18.42 | 0 |

</details>

## How to repeat this comparison

1. Pick a repeatable route. Keep the resolution, upscaler, quality, render cap, generation multiplier and add-ons fixed. Warm the route before measuring.
2. In **Play → Game settings → Graphics**, select **NGX**. Search **Ctrl+K** for **Direct NGX pacing**. Off sets `LARP_NGX_PACING=0` and restores the old path. On uses the new path when supported. Restart the game between changes.
3. Keep the game in focus. Alternate off, on, off, on. For the three-way test, add Streamline after each pair. Check the selected provider and multiplier in the log. A 1× reading throughout a run cannot demonstrate generated output.
4. Record the full route with a display-timing tool. Compare both the long gaps and the spacing of consecutive frames. Repeat any run interrupted by a build, change of focus or unrelated system load.

The **FPS monitor** and **F9** are useful for spotting a spike while you play. They distinguish rendered FPS from output reported by the provider. A display trace is still needed to measure how long each picture stayed on screen.

### Test conditions

- Windows 11, Core i7-14700KF, 32 GB RAM, GeForce RTX 5070 Ti 16 GB, driver 621.24. Output at 5120 × 1440 HDR, internal 2560 × 720 with DLSS Ray Reconstruction, 30 FPS render cap. Streamline used Frame Warp. Direct NGX does not offer it during generation.
- The same locally optimized v46 executable for all 20 rows, using the project’s Raptor Lake build configuration. The downloadable layer targets a wider range of CPUs. The Windows launcher does not participate in the timing loop.
- VIrage 0.7.2 city and night drives, local only. No game overlay, screenshots, add-on comparisons, builds or cache preparation during measured sections. The entire comparison was restarted after a power outage. Warm-up runs, incomplete captures and trials without continuous game focus are excluded. Foreground state was sampled about four times per second, including the edges of each timed section.
- Intel PresentMon 2.6.1, filtered to the game process and the recorder’s main swap chain. The display time starts at `CPUStartQPC` converted to milliseconds plus `DisplayLatency`. Only positive, complete `DisplayedTime` intervals inside the recorded window count. Coverage reached at least 98% in every retained pass. The 95th-percentile difference between the reported duration and the next display timestamp was at most 0.01 ms.
- Per pass, displayed FPS is 1000 divided by the mean displayed interval in milliseconds. Rendered FPS averages periodic game readings after the first 2.45 seconds, to avoid carrying the previous section into the rate. Change is the median absolute difference between adjacent intervals. Percentiles use linear interpolation. The summary gives the median of the two pass values, except for counts.
- These captures measure delivery. They do not measure input latency, reconstruction quality or the feel of a controller. Other routes, cards and drivers can behave differently.

## When a map closes at 1×

We also opened the pause map and returned to the same indoor scene on four alternating runs with Streamline 4×. The window stayed in focus. The game had been generating frames before opening the map. These separate checks included VI-Ultrawide, VISE and the installed plug-ins. They used the game log, without a display trace.

With Frame Warp on, Streamline refused to restart generation on both returns (result 39). During the two runs with Frame Warp off, it resumed 4×. The Windows video memory budget changed between runs, and memory use was close to the limit. This makes turning Frame Warp off a useful test on a constrained PC. It does not establish a universal fix. If the game still reports 1× during play, free up video memory or try a lower output resolution. Generation normally pauses in menus.

## Earlier experiments

- Keeping **two groups of generated frames** in flight increased memory use by about 260 MiB and made night pacing worse in the prototype. Two passes produced 12 intervals over 25 ms with one group, 57 with two and 340 with two and a fixed upper limit. That variant was removed.
- With fixed experimental timing, two and three swap-chain buffers both produced 28 gaps over 25 ms across two night passes. The release keeps two buffers by default.
- In an earlier v45 test with Streamline at 4×, the baseline city runs recorded 115.7 and 114.9 displayed FPS. With VI-Ultrawide 0.1.11, they recorded 116.2 and 115.8. These four runs show no clear penalty on this display.

### Isolated code measurements

These synthetic tests isolate CPU work. They do not establish a change in game FPS or loading time.

| Operation | Earlier | v46 |
| --- | ---: | ---: |
| 128 contiguous decoded audio samples, copy and refill | 99.2 ns | 10.5 ns |
| 128 samples across the end of the ring | 113.9 ns | 10.6 ns |
| Four cleanup records, no lag, per submission | 58.7 ns | 40.4 ns |
| 64 cleanup records, three submissions of lag | 927 ns | 267 ns |
| Empty cleanup queue | 6.02 ns | 6.21 ns |
| 70,496 warm index lookups, one worker | 19.1 ms | 7.5 ms |
| 70,496 warm index lookups, 21 workers | 26.0 ms | 6.1 ms |

Audio and cleanup timings use nine alternating rounds. The audio check also compared all 65,536 possible signed 16-bit samples at normal gain. The index results use the median of 15 rounds and exclude disk access. The new index holds fixed-size names and allows shared reads. It can keep four warm configurations with separate identities. Shader cache keys are unchanged.

[Back to the guide](../README.md) · [Runtime switches](switches.md) · [Port notes](port-notes.md)
