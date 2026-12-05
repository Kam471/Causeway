# Play-Wide: the game at 5120x1440 (32:9) with DLSS Performance, the frame generation saved in F1 and the settings measured here
# (docs/rig-launcher.md, the nights of 2026-12-02 and 12-03). The saved DLSS and frame generation settings and the
# launcher's remembered victory.exe are put back when the game closes, so Play-MyRig.cmd stays the normal game. -FrameGen 0
# turns frame generation off; -Extra adds switches and wins over the ones here. -Safe (Play-Wide-Safe.cmd) is the build
# and the switches of the last clean long drive, plus VICTORY_QUIET_WAITS=0 (not driven), without what is newer. ASCII only.
param([string]$Size = '5120x1440', [ValidateSet('quality', 'balanced', 'performance')][string]$Dlss = 'performance', [ValidateSet(-1, 0, 2, 3, 4)][int]$FrameGen = -1, [string]$Extra = '', [ValidateSet('auto', 'yes', 'no')][string]$Preload = 'no', [switch]$Safe, [switch]$Experimental, [switch]$KeepHdr, [switch]$NoSaveBackup)
$g = Split-Path $PSScriptRoot -Parent; $h = "$env:LOCALAPPDATA\victory"; $utf8 = New-Object System.Text.UTF8Encoding($false)
$set = "$h\victory-settings.txt"; $json = "$h\rig-launcher.json"
if (Get-Process victory -ErrorAction SilentlyContinue) { 'The game is already running. Close it first.'; return }
function Get-Saved([string]$name) { if ([IO.File]::ReadAllText($set) -match "(?m)^VICTORY_MENU_$name=([a-z0-9]+)") { $Matches[1] } else { '' } }
function Set-Saved([string]$name, [string]$from, [string]$to) {
    # Only while it still holds what this script (or the start) left there: a change made in the F1 menu is kept.
    $t = [IO.File]::ReadAllText($set)
    if ($from -and $t -match "(?m)^VICTORY_MENU_$name=$from\r?$") { [IO.File]::WriteAllText($set, ($t -replace "(?m)^VICTORY_MENU_$name=[a-z0-9]+", "VICTORY_MENU_$name=$to"), $utf8) }
}
# Says which other programs hold the graphics card's memory: past the limit Windows leaves, every frame waits for moves
# (2026-12-03: 2.3 GB in one program, 8 frames a second). Only a message; nothing is closed.
function Show-CardMemory {
    try {
        $own = 'dwm', 'csrss', 'explorer', 'victory', 'system'; $sum = @{}
        foreach ($x in (Get-Counter '\GPU Process Memory(*)\Dedicated Usage' -ErrorAction Stop).CounterSamples) {
            if ($x.CookedValue -lt 30MB -or $x.InstanceName -notmatch 'pid_(\d+)') { continue }
            $n = (Get-Process -Id ([int]$Matches[1]) -ErrorAction SilentlyContinue).ProcessName
            if ($n -and $own -notcontains $n) { $sum[$n] = [double]$sum[$n] + $x.CookedValue }
        }
        foreach ($e in $sum.GetEnumerator() | Where-Object Value -ge 300MB | Sort-Object Value -Descending) {
            Write-Host ("{0} holds {1:N1} GB of the graphics card's memory. Close it before playing, or the game can lag badly." -f $e.Key, ($e.Value / 1GB)) -ForegroundColor Yellow
        }
    } catch { }
}
Show-CardMemory
# Windows HDR off while the game runs. With HDR on, Windows keeps a second, HDR copy of every screen buffer of a game that
# shows normal (SDR) colours, as this one does: 1,267 MB for the swap chain against 426 MB, about 2 GB in all
# (every session of 2026-12-03 was over the card's limit; 125 logs, two states). What the first game run with HDR off says
# in its log decides: if the swap chain is as big as before, HDR is not the reason and is left alone from then on
# (rig-hdr.txt: no). It is turned on again when the game closes; Win+Alt+B does the same by hand.
$hdrFile = "$h\rig-hdr.txt"; $hdrOff = $false
try {
    Add-Type -TypeDefinition @'
using System; using System.Runtime.InteropServices;
public static class RigHdr {
  [StructLayout(LayoutKind.Sequential)] public struct Luid { public uint Low; public int High; }
  [StructLayout(LayoutKind.Sequential)] public struct Path { public Luid sa; public uint sid, smode, sflags; public Luid ta; public uint tid, tmode, tech, rot, scaling, rn, rd, scan; public int avail; public uint tflags, flags; }
  [StructLayout(LayoutKind.Sequential, Size = 64)] public struct Mode { public uint type; }
  [StructLayout(LayoutKind.Sequential)] public struct Info { public uint type, size; public Luid a; public uint id, value, enc, bpc, active; }
  [StructLayout(LayoutKind.Sequential)] public struct State { public uint type, size; public Luid a; public uint id, value; }
  [DllImport("user32.dll")] static extern int GetDisplayConfigBufferSizes(uint f, out uint p, out uint m);
  [DllImport("user32.dll")] static extern int QueryDisplayConfig(uint f, ref uint p, [Out] Path[] pa, ref uint m, [Out] Mode[] mo, IntPtr t);
  [DllImport("user32.dll")] static extern int DisplayConfigGetDeviceInfo(ref Info i);
  [DllImport("user32.dll")] static extern int DisplayConfigSetDeviceInfo(ref State s);
  static Path[] Paths() { uint p, m; GetDisplayConfigBufferSizes(2, out p, out m); var a = new Path[p]; var b = new Mode[m]; if (QueryDisplayConfig(2, ref p, a, ref m, b, IntPtr.Zero) != 0) return new Path[0]; Array.Resize(ref a, (int)p); return a; }
  static Info Ask(Path p) { var i = new Info(); i.type = 15; i.size = 36; i.a = p.ta; i.id = p.tid; if (DisplayConfigGetDeviceInfo(ref i) != 0) i.active = 0; return i; }
  // How many screens show HDR now.
  public static int On() { int n = 0; foreach (var p in Paths()) if (Ask(p).active == 2) n++; return n; }
  // Turns HDR on or off on every screen that can; how many took it.
  public static int Set(bool on) {
    int n = 0;
    foreach (var p in Paths()) {
      if ((Ask(p).active == 2) == on) continue;
      var s = new State(); s.type = 16; s.size = 24; s.a = p.ta; s.id = p.tid; s.value = on ? 1u : 0u;
      if (DisplayConfigSetDeviceInfo(ref s) == 0) n++;
    }
    return n;
  }
}
'@
    $known = if (Test-Path $hdrFile) { ([IO.File]::ReadAllText($hdrFile)).Trim() } else { '' }
    if (-not $KeepHdr -and $known -ne 'no' -and [RigHdr]::On() -gt 0 -and [RigHdr]::Set($false) -gt 0) {
        $hdrOff = $true; Start-Sleep -Milliseconds 2500
        Write-Host "Windows HDR is off while the game runs (about 2 GB less of the graphics card's memory); it comes back on when the game closes. Play-Wide.cmd -KeepHdr leaves it on." -ForegroundColor Cyan
    }
} catch { }
# After a game that ran with HDR off: was the swap chain small? (With frame generation 426 MB small and 1,267 big, without 240 and 720.)
function Save-HdrAnswer([datetime]$since) {
    try {
        $log = Get-ChildItem "$h\logs\victory-sandbar-play-*.log" | Where-Object LastWriteTime -gt $since | Sort-Object LastWriteTime -Descending | Select-Object -First 1
        if (-not $log) { return }
        $t = Get-Content $log.FullName -TotalCount 4000 | Select-String -Pattern 'right (before|after) the swap chain is made: .*?in use (\d+) MB'
        if (@($t).Count -lt 2) { return }
        $mb = [int]$t[1].Matches[0].Groups[2].Value - [int]$t[0].Matches[0].Groups[2].Value
        [IO.File]::WriteAllText($hdrFile, $(if ($mb -gt 600) { 'no' } else { 'yes' }), $utf8)
        [IO.File]::AppendAllText("$h\rig-hdr-log.txt", ("{0:yyyy-MM-dd HH:mm} HDR off: the swap chain took {1} MB`r`n" -f (Get-Date), $mb), $utf8)
    } catch { }
}
# A copy of the saves when the game starts and when it closes (scripts\save-backup.ps1, %LOCALAPPDATA%\victory\save-backups).
# -NoSaveBackup turns it off.
function Save-Backup([string]$tag) { if (-not $NoSaveBackup) { try { & "$PSScriptRoot\save-backup.ps1" -Tag $tag } catch { "save backup failed: $_" } } }
Save-Backup 'start'
$began = Get-Date
$dlssWas = Get-Saved 'DLSS'; $fgWas = Get-Saved 'FRAMEGEN'; if ($FrameGen -lt 0 -and $fgWas) { $FrameGen = [int]$fgWas } elseif ($FrameGen -lt 0) { $FrameGen = 2 } $jsonWas = [IO.File]::ReadAllText($json)
try {
    Set-Saved 'DLSS' $dlssWas $Dlss; Set-Saved 'FRAMEGEN' $fgWas "$FrameGen"
    $sets = "VICTORY_NATIVE_SIZE=$Size,VICTORY_PRESSURE_RELATIVE=1,VICTORY_POOL_TIGHTEST=1,VICTORY_SCREEN_EARLY=1"
    # More of the card for geometry, and the mirror's changed words as one dispatch.
    $sets += ",VICTORY_TEXTURE_ROOM_PERCENT=92,VICTORY_CARD_WINDOWS_PERCENT=97,VICTORY_CARD_WINDOWS_MB=5120,VICTORY_POOL_WORDS=1"
    # The submitting thread's work split over two threads; no freezes when the camera turns (windows kept 30 s); the present
    # called by the sending thread; copies of aliased textures taken straight.
    $sets += ",VICTORY_ARENA_AHEAD=1,VICTORY_SUBMIT_SPLIT=1,VICTORY_OFF_LINE=1,VICTORY_COMING_AT_SUBMIT=0,VICTORY_WINDOW_STICKY_S=30,VICTORY_PRESENT_SENT=1,VICTORY_ALIAS_DIRECT=1"
    # The streamed 3D data once on the card, only its changed parts sent, the pages the title keeps writing left open, and
    # the preludes recorded by the sending thread.
    $sets += ",VICTORY_ARENA_MIRROR=1,VICTORY_ARENA_MIRROR_MAX_MB=64,VICTORY_ARENA_MIRROR_MB=3584,VICTORY_ARENA_DUE_DIFF=1,VICTORY_ARENA_HOT=1,VICTORY_PRELUDES_SENT=1"
    $exe = "$g\victory.exe"
    # The safe build does not know VICTORY_CLAMP_WAITS_NARROW, so it gets no quiet waits at all: with them the wait before an
    # argument check let the title's next full wait be left out (the strongest suspect for the 0x887A0006 hang).
    if ($Safe) { $exe = "$g\safe\victory.exe"; $sets += ",VICTORY_QUIET_WAITS=0" } else {
        # The next group looked at beside the current one, the mirror's sweep and the present's copy off the submitting
        # thread (driven in q19 to q22).
        $sets += ",VICTORY_ASK_NEXT=1,VICTORY_SWEEP_BESIDE=1,VICTORY_PRESENT_COPY_SENT=1,VICTORY_ARENA_MIRROR_MB=2560,VICTORY_CARD_WINDOWS_MB=4096"
        # Fewer argument checks: mode 4 (which counts the waits before them narrow), 16 sources and up to 4,096 records a pass,
        # the checks recorded at the front of their list, calls whose count is known left out. q22: 27.3 and 27.1 fps against
        # 26.5 and 26.4 with mode 2, 1.5 ms less card time, no hang, no record ran empty.
        $sets += ",VICTORY_INDIRECT_BATCH=4,VICTORY_INDIRECT_BATCH_WIDE=2,VICTORY_INDIRECT_BATCH_FRONT=1,VICTORY_BATCH_CALLS_KNOWN=1"
        # Texture blocks of 32 MB with tighter spares: less free room held in half-used blocks when the card is full.
        $sets += ",VICTORY_TEXTURE_BLOCK_MB=32,VICTORY_SPARE_TIGHT=1"
        # The streamed 3D data's copy on the card packed together, so emptied heaps go back to the card. soak5 (40 min, 94 % of
        # the budget): 38 heaps given back, its free tiles 244 MB at the end, no hang, no more long frames than soak4 without
        # it. -Extra VICTORY_ARENA_MIRROR_COMPACT=0 turns it off.
        $sets += ",VICTORY_ARENA_MIRROR_COMPACT=1"
        # Hardware ray tracing on (the player's choice, 2026-12-04: real reflections on glass and the title's own RT light in
        # place of the stand-ins), with SandBar's RT fixes pinned so a saved file cannot undo them. Big RT shading programs are
        # set aside while their pipelines build (no 2-5 s freezes; their light is missing for those frames). It wins over the
        # saved F1 RAY TRACING row. Costs card time and about 1 GB of card memory; VICTORY_INDIRECT_BATCH_FRONT turns itself
        # off with it. -Extra VICTORY_HW_RT=0 turns it off.
        $sets += ",VICTORY_HW_RT=1,VICTORY_HWRT_CARD_DECODE=1,VICTORY_HW_RT_REFIT=0,VICTORY_HWRT_TX_COPY=1,VICTORY_HWRT_TX_MISSING_OUT=1,VICTORY_HWRT_MESHLET_CHECK=1,VICTORY_RT_BIG_ASIDE=40000"
        # DualSense adaptive triggers (the player's ask, 2026-12-04; -Extra VICTORY_DS_TRIGGERS=0 turns them off). They only act
        # with a DualSense connected at the start (or CONTROLS DUALSENSE); Xbox pads and keys and mouse play as without them.
        $sets += ",VICTORY_DS_TRIGGERS=1"
        # DLSS's transformer model (preset K) in place of the default: sharper at DLSS Performance on 5120x1440. Measured
        # 2026-12-04 (q37, x-n10, RT on): 23.9 and 24.3 fps against 24.5, 24.1 and 23.6 without, so no measurable cost.
        # -Extra VICTORY_DLSS_PRESET= (empty) goes back to the default model; the F1 menu's DLSS MODEL row shows it.
        $sets += ",VICTORY_DLSS_PRESET=k"
        # The card's memory filled after about 20 minutes of the owner's first hour on x-n11 (15 GB of a 14.5 GB budget);
        # card time went from 30 to 55 ms. The budget guard frees our own copies and windows first when the card nears its
        # budget (nothing below 97 %), and residency priority keeps the title's textures above our copies. On at the
        # owner's request on 2026-12-04 for the owner's own test; not measured here. -Extra VICTORY_BUDGET_GUARD=0,VICTORY_RESIDENCY_PRIORITY=0 turns them off.
        $sets += ",VICTORY_BUDGET_GUARD=1,VICTORY_RESIDENCY_PRIORITY=1"
        # NVIDIA's own float forms for max, min, med3 and the legacy products in the translated shaders (VIctory-RTX 9bc4ee5,
        # see rig-launcher.md). On at the owner's request on 2026-12-05; not measured on this card. It changes the shader
        # cache's key: the first start translates every shader again. -Extra VICTORY_HOST_FLOAT=0 turns it off.
        $sets += ",VICTORY_HOST_FLOAT=1"
        # -Experimental (Play-Experimental.cmd): the build in experimental\ with every fix not yet measured on this PC on, at the
        # owner's request on 2026-12-05 (instability accepted): the arena mirror takes only the levels read (SandBar c6fe5a38),
        # the BLAS budget shrinks over the card budget guard's line, and that build's own defaults: the CPU occlusion image's
        # far-plane stand-in (Darner PR 335) and 4 GiB left free beside the CPU mirror files (Darner PR 339). See rig-launcher.md.
        if ($Experimental) { $exe = "$g\experimental\victory.exe"; $sets += ",VICTORY_ARENA_MIRROR_READ=1,VICTORY_HW_RT_BLAS_GUARD=1,VICTORY_SHADER_FIXED_READS=1" }
    }
    # SandBar's automatic RAM keeping off (VICTORY_KEEP_RAM_GB=0, the behaviour before it). With it on, x-n9 lost the card while
    # loading in 3 of 4 starts (0x887A0007 about a minute in, the PC down to 0.4-0.7 GB free); with it off (q31, 2026-12-04) 3 of
    # 3 starts reached the world in 72 s with no loss, 23.5-23.8 fps. -Extra VICTORY_KEEP_RAM_GB=<n> sets a fixed minimum instead.
    $sets += ",VICTORY_KEEP_RAM_GB=0"
    [string[]]$quiet = @(); if ($Extra) { $sets += ",$Extra"; $quiet += '-Yes' }
    & powershell -NoProfile -ExecutionPolicy Bypass -File "$PSScriptRoot\play-rig.ps1" -Exe "$g\game_scarlett_master.exe" -Victory $exe -Res 1440 -Dlss $Dlss -FrameGen 2 -Preload $Preload @quiet -Set $sets
} finally {
    if ($dlssWas) { Set-Saved 'DLSS' $Dlss $dlssWas }
    if ($fgWas) { Set-Saved 'FRAMEGEN' "$FrameGen" $fgWas }
    [IO.File]::WriteAllText($json, $jsonWas, $utf8)
    if ($hdrOff) { try { [void][RigHdr]::Set($true) } catch { }; Save-HdrAnswer $began }
    Save-Backup 'end'
}
