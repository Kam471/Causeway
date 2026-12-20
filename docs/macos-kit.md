# Causeway for Apple Silicon · Test kit

This is a developer build for testing on Macs. It includes an ad hoc signed Mac app,
native command-line tools, an x86_64 Mac test and a separate x64 Windows test guest. The guest contains public
stubs. No games, game assets, private fixes, Wine distribution or translation libraries
are included. Gameplay on Apple Silicon is unverified.

## Start here

Use a kit you built yourself or received from a trusted source. Compare the ZIP with its
original checksum before extraction. In the directory containing both files run

```sh
shasum -a 256 -c Causeway-Mac.zip.sha256
```

Keep the extracted **Causeway Mac** directory together. The local signature checks
integrity. It does not establish a publisher identity or Apple notarization. If macOS
blocks an unfamiliar build, use a local build from the [source repository](https://github.com/Kam471/Causeway/pull/19).
Keep macOS security protections enabled.

1. On macOS 13 or newer, open **Causeway.app** and check the system report in **Mac setup**.
2. Open **Checks → Run checks**. Leave both switches off for the first run. Choose
   **Show summary in Finder** and keep the selected file for comparison with the other
   Mac. This works without a game, Wine or Node. **UI composition** compares
   SDR and HDR10 pixels offscreen. Run `Tools/larp metal-render --planes`
   to repeat that step alone. Expect 20,992 matching pixels in seven passes.
3. For kit integrity, offline shaders and transfer timings, open Terminal in **Causeway Mac**. Use native arm64
   Node 22.18 or later and the Xcode Command Line Tools. Run

```sh
node Tools/verify.mjs --kit
```

The report includes **Offline shaders**. Run `Tools/larp shader-check` to check the
67 synthetic programs separately. This step uses no game, Wine, Metal device or toolkit.

Use the same ZIP on both Macs. The report records the source revision and guest build
profile. It does not measure game performance. A debug guest is for diagnostics only.

## Optional Rosetta check

Choose **Mac setup → Check Rosetta → Run check** to test x64 translation before
setting up Wine. The app checks its signature and runs its own embedded helper.
The Intel test is optional. macOS may offer to install Rosetta if it is missing.
To include the result in a report using the same build, run

```sh
node Tools/verify.mjs --kit --rosetta
```

For a single check without Node, run `ROSETTA_ADVERTISE_AVX=1 Tools/rosetta`. The tool
checks the current process is translated and runs the same arithmetic as the Windows
guest. It installs nothing. If macOS offers to install Rosetta, that is a separate choice.
A pass covers this set of instructions. Wine can expose different CPU features.

## Optional Wine checks

Use a trusted x64-capable Wine installation with a separate test prefix.
Make sure the prefix can see this directory and the Mac user's Application Support and
Caches folders for Causeway. Select **Guest** as the **Causeway folder**, then choose
the Wine app or its executable. Under **Wine prefix**, select a dedicated prefix or
use **New…** to have Wine set up a fresh 64-bit prefix. Wine can map your Mac files.
For CrossOver, choose the app itself, then choose **CrossOver bottle**.
Select a dedicated existing bottle under `~/Library/Application Support/CrossOver/Bottles`.
Choose the folder containing `cxbottle.conf` and `drive_c`. Run **Startup & paths**
and **File access** first. Leave the game folder empty.
Choose **D3DMetal + Rosetta**
only for a runtime already set up with D3DMetal.

Run each test from **Play → Test layer** and read **Console** with ⌘L. To repeat native
and guest checks from Terminal after saving those choices, run

```sh
node Tools/verify.mjs --kit --wine
```

The runtime results show the Wine version and a translator hint. Look at
the graphics profile and the D3D12, D3D12 Core and DXGI library hints
together. If a D3D12 library reports vkd3d when you chose D3DMetal,
check the Wine or CrossOver graphics settings. An unknown label means the
loaded library could not be identified from its version information.

In the graphics results, check D32 and D24 separately. Each needs three shader
reads and three raw copies after a clear, an upload and a texture copy. Include the
graphics runtime version if any of these fail.

With **Settings → D3DMetal → Textures → Texture sample offsets** on,
compare **Sample offsets** in the native results with the guest's 13 programs.
Expect 416 values in each. With **Texture gradient precision** on as well,
look for another 384 gradient values in 12 guest programs and 384 on Metal.
To isolate both native checks, run `Tools/larp metal-textures --sampling`.

Compare the native **Packed lighting** result with the guest. Each needs 24,192 matches on the buffer copy. If the guest
uses a direct view (`lightPath` is `cast`), that view needs the same number.
If only the direct view fails on D3DMetal, turn on **Settings → D3DMetal →
Textures → Copy packed lighting**. Repeat the check and look for `forced`.

Use **Settings → Wine → Keyboard** to choose a layout and **Mouse** for
trackpad scrolling and aim speed. **Audio & input** checks 30 shortcuts
and 240 wheel motions with generated input. Try physical controls separately.

The kit also checks the image loader. The guest maps a small built-in test program
in a fresh temporary folder, checks one import and four worker threads, then removes it.
Eight writers also check 256 paired synthetic reports (`reportPairs`).
The file check exchanges two 131,109-byte files with the Mac. The launcher verifies
the original inputs and the changed bytes, then removes the test folders.
The Apple controller check counts extended gamepads and passes synthetic controls to
the guest. Look for 32 verified `motorReplies`. A count of zero connected or
haptics-capable pads is valid. This test never reads a physical button or plays rumble.
For a paired device, open **Mac setup → Test controllers…** to see live buttons,
trigger levels and stick positions in the app. The readings stay in memory.
Use **Test vibration** for one short pulse on the selected controller.
Add `--audio` for a silent playback clock and buffer test on the default output.
Use `--spatial` to send silence through two static audio objects. You can combine both options.
If only the second check fails, turn on **Settings → Wine → Input and audio → Stereo for spatial audio** and repeat it.
This fallback mixes fixed speakers to stereo. Leave it off when the normal stream works.
If stereo still crackles, try **Extra audio buffer** and repeat **Spatial audio**.
Expect `bufferRestart` to be true. The silent test pauses the producer and checks
that playback resumes. Turn off the option if you notice extra latency.
With it on, **Follow default output** tests a simulated disconnect during the silent run.
Look for `outputRecovery` in the spatial result. Check actual device switching separately.
The Wine checks can update the test prefix and open a temporary window. They never start
a game. Failure on a driver requirement can follow a successful drawing test. Record the
first failing stage and repeat it once. Do not use a personal save folder for testing.

You can leave **Game folder** empty for every kit test. **Check imports…** and
**Prepare shaders…** are separate manual steps for a trusted installation. Run
**D3D12 frame** first and start with **Shaders only**. Keep both logs private.

For a run from the app, choose **Checks → Wine** after configuring the package,
runtime and prefix on **Play**. Select **Image loader** with this kit. Choose
**Silent and spatial audio** to test the output and **D3D12 frame** to open a
temporary graphics window. **Stop** ends just the current Wine test. An active
native check finishes before the sequence stops.

Under **Settings → D3DMetal → Meshes and rays**, leave **Compute mesh fallback**,
**Mesh triangle weights** and **Vertex triangle weights** on for the first
D3D12 check. The graphics report lists the native mesh tier separately from the fallback results.

## Results and source

Results stay in `~/Library/Logs/Causeway/`. Each launcher run has its own
`Checks-…/summary.json`. The terminal verifier uses `check-…/summary.json`.
Review the file before sharing.
Keep `diagnostics.log` and Wine output private. They can include personal paths.

To compare Macs, put the two reviewed summaries in separate folders on one
Mac. Open **Checks → Compare summaries** and choose one file per column.
The app uses your latest check for A when available. Look at **Differences**,
**Failed** and **Comparison notes**. Search by name or value. No Node
installation is needed for the app.

For Markdown output, run this from the extracted kit, substituting the paths.

```sh
node Tools/compare.mjs A/summary.json B/summary.json
```

It prints a Markdown table. Mac A is the first file. A dash means no result was
reported. The rows can include individual matches even when a later check failed.
Transfer times are synthetic measurements. Record the Wine version and power mode
separately.

See `Kit.json` for the source revision, local modification flag and file checksums.
The [source repository](https://github.com/Kam471/Causeway) contains the build scripts.
For an exact checkout, use the recorded revision. If `modified` is true, keep the local
source changes together with your kit. See `LICENSE`, `CREDITS.md` and
`THIRD-PARTY-NOTICES.txt` for licensing and attribution.
