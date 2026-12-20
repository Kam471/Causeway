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

## Reading output gaps

Two runs averaging 115 FPS can feel different. At a steady 115, one frame arrives about every 8.7 ms. A pair of submissions only 1 ms apart followed by a 16 ms gap gives a similar average with a different rhythm.

**More → FPS monitor → Output gaps** charts individual intervals between accepted DXGI submissions. The layer can record them for direct NGX, FSR and MVFG when it submits the pictures itself. Streamline handles the extra pictures internally. In that case the launcher still shows rendered frame times and the provider’s output count. Checking physical display timing requires a separate display trace.

Use **Freeze** to inspect a gap, or open a saved run and jump to the longest one. History pairs each batch with the matching focused, busy sample after the first minute. A target change starts a separate group. The median describes typical spacing. The 95th percentile (p95) is the gap that 95% of the intervals fit within. History needs 20 intervals for p95 and 100 for p99, and rounds to the nearest 0.1 ms.

The counts under 4 ms and over 16.67 ms use fixed thresholds. At 60 FPS, an interval close to 16.67 ms is normal. Compare the same route and multiplier, and check the game’s own frame time too. Turn off **Output intervals** to skip collection.

### Layer v56 measured on one PC

**Keep the standard frame wait on this setup.** We compared the last 250 µs spent yielding with a 2 ms busy wait. The longer spin raised render p99 in each of three retained pairs. The two settings had nearly identical submission p95.

| Streamline · 30 × 4 | Base FPS | Render p95 | Render p99 | Render gaps over 50 ms | Output p95 | Output p99 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Yield for 250 µs | 29.425 | 38.92 ms | 43.60 ms | 8 of 2,549 | 9.58 ms | 11.47 ms |
| Spin for 2 ms | 29.289 | 39.17 ms | 49.24 ms | 26 of 2,531 | 9.57 ms | 11.99 ms |

Six pairs ran with a warm cache and alternating order on an RTX 5070 Ti. Each run followed a 12-second conditioning pass with the same 30-second city flight at 5120 × 1440. We used a 1,500 µs margin with the short-wait switch on and 2,000 µs with it off. The standard path uses the same short yield for every positive margin. The comparison tests the two complete settings together.

Three pairs met the same foreground and background checks as v55. The table averages each run's readings and sums the slow frames. Only one to four complete Reflex windows remained per retained run. One standard run reported 103.7 ms, while the other two were near 62 ms. These samples are too sparse to rank input latency.

#### How often a controller is read

A local diagnostic build recorded the time of each input check. We forced each polling schedule through the same route twice in reverse order on the second pass. For input arriving at a random time, the expected wait until the next sample is the sum of the squared gaps divided by twice the sum of those gaps. A longer gap is more likely to contain a new input.

| Target interval | Estimated wait, first and second run | Time in input work |
| --- | ---: | ---: |
| 8 ms | 4.23 and 4.24 ms | 0.17–0.18% |
| 4 ms | 2.27 and 2.26 ms | 0.30–0.36% |
| 2 ms | 1.26 and 1.28 ms | 0.51–0.54% |

The percentages are the share of elapsed time spent processing samples. They exclude time asleep. These figures cover scheduling only. They exclude the physical button, wireless link and time to display a frame. A controller that reports more slowly may see little benefit. The shipped modes only request more readings during active controller play. Standard stays at 8 ms.

#### Reading the window measurement

With **FPS monitor** and **Window size in reports** enabled, the report tracks the layer's output and the client area of the game window. A smaller width or height counts as a downscaled sample. The report waits for a minute of monitoring and keeps focused samples with at least 85% GPU load. A short run can end before it qualifies. The game can render a large image and show it in a much smaller area. On one remote desktop a 5120 × 1440 output went to a 1024 × 768 window. A present interval describes the application's pacing. The monitor, compositor and remote stream each have their own timing.

#### What a warm start reuses

Two six-start checks changed controls, frame timing, audio, frame generation and output size. The matching settings loaded 8,312 pipeline entries in 11–12 ms. The first visit to the lower resolution in the sequence rejected the other configuration. Returning to the original size could use its existing index. This is the time to read a manifest. Asset loading and pipeline creation still take time, and the short runs showed no reliable reduction in total loading time.

### Layer v55 measured on one PC

Direct NGX at 4× now accounts for time already spent on the copy before a group starts. A slow source frame can leave too much time between the first two submissions. The new path shares some of the delay between the two gaps. Switch off **LARP_NGX_OVERLAP** to compare with v54. Keep **LARP_NGX_HANDOFF** on for that comparison. This timing change leaves direct 2×, direct 3× and Streamline alone.

The same 30-second city flight ran on an RTX 5070 Ti at 5120 × 1440 with Ray Reconstruction at 50%, a cap of 30 and the usual single-player add-ons. Both sides had a warm shader cache. The numbers are means of the per-run readings. Output p95 and p99 refer to gaps reported by the presentation hook. Render p95 and p99 describe the time between base frames. PC time is the median of complete Reflex report windows after the first four seconds. The tests exclude whole pairs with background activity flagged by the recorder, foreground time below 98%, a failed run or mismatched preparation.

| Direct NGX 4× | Pairs retained | Rendered FPS | Reported FPS | Render p95 | Output p95 | Output p99 | Reflex PC |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Development build | 3 of 15 | 28.76 → 28.86 | 115.04 → 115.45 | 37.61 → 37.59 ms | 10.54 → 10.16 ms | 12.21 → 10.89 ms | 103.24 → 102.72 ms |
| Release build | 5 of 12 | 28.42 → 28.45 | 113.67 → 113.81 | 38.44 → 38.48 ms | 11.04 → 10.44 ms | 13.09 → 11.58 ms | 104.24 → 105.34 ms |

On the release build, the p99 gap fell in 5 of 5 retained pairs. Output p95 fell in 4 of 5. Reflex PC time fell in 1 of 5. The sample is small. The recorder measures time between submissions. Physical display timing and button-to-screen delay require separate equipment. Gaps longer than 12.5 ms (1.5 times the 120 FPS target interval) fell from 271 of 16,408 to 51 of 16,320. Average Reflex PC time rose by 1.10 ms.

Seven pairs were excluded. In two of them the old-timing run failed, once with an early title breakpoint and once when the scripted camera could not start. The other five pairs had background activity. Eight attempts after the breakpoint reached the camera stage without a second breakpoint. The cause is unresolved.

Four longer tests on a 172-second scripted road camera path kept the game in front and recorded 4× generation across all 670 busy samples. The recorder flagged background activity on all four. They count as functional checks only.

A second test used Streamline with the same 30 FPS cap, 4× generation and Ray Reconstruction. It turned **LARP_FENCE_TARGET**, **LARP_URGENT_READS**, **LARP_STREAMED_RANGES** and **LARP_UPLOAD_CURSOR** off and on together. 3 of 18 pairs passed the same filters.

| Streamline 4× | Rendered FPS | Reported FPS | Render p95 | Render p99 | Reflex PC |
| --- | ---: | ---: | ---: | ---: | ---: |
| Four switches off → on | 29.08 → 29.07 | 116.34 → 116.28 | 40.41 → 40.68 ms | 46.15 → 48.55 ms | 64.39 → 65.31 ms |

Render p95 fell in 1 of the 3 retained pairs. Render p99 fell in 1 of 3. This comparison cannot separate the contribution of each switch. Rendered frames over 50 ms rose from 9 of 2,544 to 21 of 2,487. Three pairs had a failed camera or route setup. Background activity ruled out twelve more.

A separate check added a 12-second conditioning flight before each 30-second recording. Both passes had to finish. The second pass had to meet the original recording limits. The first five seconds of that pass still count. Each row changes only the switches named, with all other v55 changes enabled.

| Streamline after conditioning, off → on | Pairs retained | Rendered FPS | Render p95 | Render p99 | Frames over 50 ms |
| --- | ---: | ---: | ---: | ---: | ---: |
| All four | 4 of 6 | 29.15 → 29.17 | 38.65 → 39.34 ms | 41.96 → 45.05 ms | 2 of 3,352 → 12 of 3,351 |
| Urgent reads | 2 of 6 | 29.27 → 29.42 | 39.71 → 38.24 ms | 44.84 → 41.42 ms | 6 of 1,726 → 1 of 1,736 |
| Placement ranges and upload scans | 2 of 4 | 29.03 → 28.98 | 39.18 → 39.59 ms | 42.04 → 42.51 ms | 0 of 1,714 → 2 of 1,659 |

One pair accounts for all ten additional slow frames in the first row. Reflex results were variable. One run had just one valid latency window, so this test cannot establish a latency benefit. The logs confirm the placement and upload choices. They show no entry into the optional fence wait on these routes. Unit tests cover the publication condition. The two retained upload pairs both ran with the changes enabled first. The two opposite-order pairs were flagged. That leaves order and impact hard to separate.

When read priority was the only change, render p99 fell in both clean pairs and rose in all four flagged pairs. Across all six pairs the absolute difference between mean p99 values was under 0.02 ms.

These short routes do not establish a frame rate or latency gain from the storage or wait switches. If a run regresses, compare with **LARP_URGENT_READS**, **LARP_UPLOAD_CURSOR**, **LARP_STREAMED_RANGES** and **LARP_FENCE_TARGET** set to `0`, then re-enable one at a time.

### Layer v54 measured on one PC

The same warm 30-second flight ran with the new group handoff disabled and enabled. The test used a 5120 × 1440 render target on a GeForce RTX 5070 Ti, with the regular single-player add-ons active. The 3× test used DLSS Super Resolution at 40% with a 40 FPS cap. The others used Ray Reconstruction at 50% with a 30 FPS cap. Read **across** a row. The 3× and 4× rows use different settings.

Each cell shows the original value followed by the spaced value. These are means across completed pairs, with the order reversed in some pairs. Any foreground coverage below 98%, load interference reported by the recorder, errors or incomplete timing records ruled out the whole pair. Each run had the same warm preparation choice as its partner. The first cache-building run was separate.

| Target | Clean pairs | Rendered FPS | Reported output FPS | Rendered p95 | Output p95 | Output p99 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| 4× | 4 | 28.54 → 28.85 | 114.15 → 115.40 | 38.25 → 37.47 ms | **19.34 → 10.98 ms** | 21.33 → 12.45 ms |
| 3× | 3 | 35.96 → 36.16 | 107.87 → 108.46 | 31.20 → 30.92 ms | **20.63 → 11.77 ms** | 22.36 → 13.00 ms |
| 2× | 3 | 29.97 → 29.99 | 59.94 → 59.96 | 34.10 → 33.76 ms | **30.49 → 18.46 ms** | 32.49 → 20.51 ms |

One pair was excluded at each multiplier. The 2× row is the final repeat after an earlier series had too much background load. In that earlier series, only two of nine pairs qualified. Their output p95 fell from 28.47 to 18.19 ms while the rendered p95 increased by 0.34 ms.

The table uses the recorder's presentation hook for output p95 and p99. The layer also measured its own calls in complete batches, omitting the first partial second and the trailing batch. At 4×, intervals shorter than 4 ms fell from 3,043 of 13,128 to 9 of 13,264. At 3×, they fell from 3,134 of 9,420 to zero of 9,228. At 2×, they fell from 332 of 5,240 to zero of 5,194. A cross-check against 3,344 consecutive PresentMon intervals on a separate direct 4× run gave a median absolute difference under 0.01 ms.

**Keep Streamline as the starting point on this setup.** Its output p95 was around 10 ms with the quality profile. Frame Warp also depends on Streamline. The direct NGX change targets uneven groups. It cannot guarantee a faster game or lower input latency. The 3× Reflex readings moved from 77.3 to 81.5 ms in this sample, even as the output intervals tightened. At 2×, they fell from 95.9 to 71.5 ms. These tests recorded application submissions through a remote desktop. Physical display intervals, visible artifacts and controller-to-display delay need separate checks.

### First graphics memory layout

The revised search placed all 639 allocations at the original addresses in each of six checks. In two clean runs with the timing order reversed, the original search took 5.82–7.21 ms and the new search 0.26–0.41 ms. This is a first-layout operation, separate from the per-frame work. It does not explain a change in game FPS.

### Reflex on Streamline

The driver can use Reflex markers to tune its timing. With this hint on, the average reported PC latency was 62.2 ms and output p95 was 9.75 ms. With it off the readings were 65.5 and 9.83 ms. Three matched runs of each setting qualified at 30 × 4. Three more pairs were excluded for background load. Disabling the hint did not improve this workload, so Causeway keeps it on.

**Graphics → Reflex wait** controls a separate step before each simulation tick on NVIDIA systems. **On** keeps the usual driver wait. **Adaptive** skips it when no frame is queued. **Skip** bypasses that wait on every tick. All three leave the driver's timing markers in place. Watch both the rendered frame time and reported PC latency when testing.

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
