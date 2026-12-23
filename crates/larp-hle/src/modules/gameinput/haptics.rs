//! DualSense audio haptics (`LARP_DS_HAPTICS=1`, default off): the PS5
//! build's haptic sounds, played on the controller's actuators. Ported from
//! Darner (git.gtahub.st/TrustNo1/Darner, commit 8758f2b,
//! `crates/darner-hle/src/modules/gameinput/haptics.rs`), itself ported from
//! lobomfz/VIctory-xmem#273 (`crates/victory-loader/src/haptics.rs`,
//! f9b5585); GPL-3.0-or-later, like this crate. Windows only.
//!
//! Sounds meant for the pad's actuators carry effect route 7, which the
//! title's mixer sends to the `PadHaptics` mix group. A mix group is one of
//! the title's software submixes: per channel, a buffer of 256 floats each
//! mixer frame (pointers at group+0x670, channel count at group+0x7d0). The
//! PS5 build hands that stereo submix to its pad's haptics port; the Xbox
//! build makes the same group but gives it no output (no sends, nothing at
//! group+0x7b0), so it reaches no speaker.
//!
//! A hook in front of the mixer's per-group output step (run on
//! the title's mixer thread once per frame for each live group) copies that
//! group's two channels into a ring; a thread of ours plays the ring on
//! channels 3 and 4 (the actuators) of the controller's 4-channel USB audio
//! endpoint, "Speakers (DualSense Wireless Controller)", through WASAPI in
//! shared mode. Channels 1 and 2 (the pad's speaker) stay silent.
//!
//! Gain: the default is +8 dB (in play the group peaks around -5 dBFS, so
//! the title's +14 would clip the loudest events). With the PS5 feel
//! (`super::feel`) the title mixes at the PS5's gain and ours defaults to
//! 0 dB. `LARP_HAPTICS_GAIN_DB` overrides either. `LARP_HAPTICS_LOG=1` logs
//! the group's state once and the levels and frame counts every few seconds.
//! If the USB endpoint goes away, the existing output thread can stream the
//! same ring to a wireless DualSense. Only one transport consumes frames at
//! any time. See `super::feel` for the PS5 feel (`LARP_DS_PS5_FEEL`,
//! auto with a PlayStation pad attached at startup).
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};

pub(super) mod bluetooth;
pub(super) mod link;
pub(super) mod synth;

// The mixer's output step and its first 17 bytes, the mix group manager and the `PadHaptics` group's index: title data (`larp_title`).
larp_title::items!("crates-larp-hle-src-modules-gameinput-haptics");
/// In the manager: group count (u32) and the groups (pointer).
const GROUP_COUNT: usize = 0x14;
const GROUPS: usize = 0x18;
const GROUP_SIZE: usize = 0x820;
/// In a group: channel buffer pointers, channel count, output object,
/// output (send) count.
const GROUP_BUFFERS: usize = 0x670;
const GROUP_CHANNELS: usize = 0x7d0;
const GROUP_OUTPUT: usize = 0x7b0;
const GROUP_SENDS: usize = 0x7cc;

/// Samples per channel in a mixer frame.
const FRAME: usize = 256;
/// The mixer's and the controller's rate.
const RATE: u32 = 48_000;
/// Ring capacity in stereo frames (~85 ms); older audio is dropped beyond it.
const RING: usize = 4096;
/// Most frames kept waiting for the player (~43 ms).
const BACKLOG: usize = 2048;
const DEFAULT_GAIN_DB: f32 = 8.0;

fn default_gain_db(ps5_gain: bool) -> f32 {
    if ps5_gain { 0.0 } else { DEFAULT_GAIN_DB }
}

static IMAGE: AtomicUsize = AtomicUsize::new(0);
static TRAMPOLINE: AtomicUsize = AtomicUsize::new(0);
static LOG: AtomicBool = AtomicBool::new(false);
static DESCRIBED: AtomicBool = AtomicBool::new(false);
/// The mixer's output step is hooked: the player can be turned on and off.
static HOOKED: AtomicBool = AtomicBool::new(false);
/// The PadHaptics group's frames go to the pad now (`LARP_DS_HAPTICS`, or the
/// F10 row): off, the hook copies nothing. Under `LARP_PAD_HAPTICS_REARM`
/// `set_capture` keeps it in step with the capture generation.
static ACTIVE: AtomicBool = AtomicBool::new(false);
/// Serializes player start, capture suspend/resume, F10 mode changes, the
/// player thread's exit and shutdown. Take this before the ring lock; the
/// mixer and the playback loop only take the ring lock. The latch says the
/// player thread is alive: the exit guard clears it.
#[cfg(windows)]
static PLAYER_STARTED: Mutex<bool> = Mutex::new(false);
/// Odd generations capture, even ones are suspended. The atomic lets the
/// mixer skip inactive groups without locking; the ring lock serializes
/// generation changes with the final check and push, so Relaxed suffices.
static CAPTURE_GENERATION: AtomicU64 = AtomicU64::new(0);
/// The F10 row turned the haptics off: a pad connecting must not turn them
/// back on.
#[cfg(windows)]
static LIVE_DISABLED: AtomicBool = AtomicBool::new(false);
/// Linear gain, as f32 bits.
static GAIN: AtomicU32 = AtomicU32::new(0);
/// The title's haptics gain was patched by the PS5 feel (it mixes at the
/// PS5's gain), so our default gain is unity instead of +8 dB.
static FEEL_GAIN: AtomicBool = AtomicBool::new(false);
/// The gain was set explicitly (settings file, F10 row or environment), not
/// left at the layer default.
static GAIN_EXPLICIT: AtomicBool = AtomicBool::new(false);
/// The player should stop: the game is ending, or the endpoint was absent
/// and it disabled itself.
static STOP: AtomicBool = AtomicBool::new(false);
/// The player thread is alive; `end` waits briefly for it to go.
static PLAYER_RUNNING: AtomicBool = AtomicBool::new(false);
/// The player's last look found no 4-channel DualSense endpoint.
static NO_ENDPOINT: AtomicBool = AtomicBool::new(false);
static USB_PLAYING: AtomicBool = AtomicBool::new(false);
static BT_OUTPUT: AtomicBool = AtomicBool::new(false);
/// Latest rumble speeds packed as `(high << 16) | low` for `LARP_DS_RUMBLE_SYNTH`.
static RUMBLE_FOR_SYNTH: AtomicU32 = AtomicU32::new(0);
// Resolve the switch before installing the mixer callback. That thread must
// not initialize an environment lookup or wait for a player draining audio.
static MIXER_GUARD: AtomicBool = AtomicBool::new(true);

pub(super) fn set_rumble_for_synth(low: u16, high: u16) {
    let packed = u32::from(low) | (u32::from(high) << 16);
    RUMBLE_FOR_SYNTH.store(packed, Ordering::Relaxed);
}

pub(super) fn rumble_levels_for_synth() -> (f32, f32) {
    let packed = RUMBLE_FOR_SYNTH.load(Ordering::Relaxed);
    let low = (packed & 0xFFFF) as f32 / 65535.0;
    let high = (packed >> 16) as f32 / 65535.0;
    (low, high)
}

fn capture_needed(guard: bool, usb: bool, bluetooth: bool) -> bool {
    !guard || usb || bluetooth
}

// Use the existing output enumeration. No HID, MMDevice or COM calls are
// made by the title mixer. Keep a slow fallback for pads hidden from HID.
#[cfg(windows)]
static USB_LINK: AtomicBool = AtomicBool::new(false);
#[cfg(windows)]
static PROBE: (Mutex<bool>, std::sync::Condvar) = (Mutex::new(false), std::sync::Condvar::new());

#[cfg(windows)]
fn wake_probe() {
    if MIXER_GUARD.load(Ordering::Relaxed) {
        *PROBE.0.lock().unwrap_or_else(|e| e.into_inner()) = true;
        PROBE.1.notify_one();
    }
}

#[cfg(windows)]
pub(super) fn note_usb_link(connected: bool) {
    if !USB_LINK.swap(connected, Ordering::AcqRel) && connected {
        wake_probe();
    }
}

#[cfg(windows)]
fn probe_seconds(guard: bool, usb: bool) -> u64 {
    if guard && !usb { 30 } else { 3 }
}

#[cfg(windows)]
fn wait_for_probe() {
    let guard = MIXER_GUARD.load(Ordering::Relaxed);
    let delay = std::time::Duration::from_secs(probe_seconds(guard, USB_LINK.load(Ordering::Acquire)));
    if !guard {
        std::thread::sleep(delay);
        return;
    }
    let pending = PROBE.0.lock().unwrap_or_else(|e| e.into_inner());
    let (mut pending, _) = PROBE.1
        .wait_timeout_while(pending, delay, |v| !*v && !STOP.load(Ordering::Acquire))
        .unwrap_or_else(|e| e.into_inner());
    *pending = false;
}

/// A single consumer for the shared pad mix. Change ownership under the
/// same lock as ring reads. A reconnect must never replay an old effect.
#[cfg(windows)]
pub(super) fn set_bluetooth_output(open: bool) {
    let mut ring = lock();
    if BT_OUTPUT.swap(open, Ordering::AcqRel) != open
        && !USB_PLAYING.load(Ordering::Acquire)
        && let Some(ring) = ring.as_mut()
    {
        ring.clear();
    }
}

pub(super) fn bluetooth_output() -> bool {
    BT_OUTPUT.load(Ordering::Acquire) && !USB_PLAYING.load(Ordering::Acquire)
}

pub(super) fn bluetooth_enabled() -> bool {
    static ENABLED: std::sync::LazyLock<bool> =
        std::sync::LazyLock::new(|| larp_core::switch_on("LARP_DS_BT_HAPTICS"));
    *ENABLED
}

#[cfg(windows)]
struct Wired;

#[cfg(windows)]
impl Wired {
    fn enter() -> Self {
        let _ring = lock();
        USB_PLAYING.store(true, Ordering::Release);
        Self
    }
}

#[cfg(windows)]
impl Drop for Wired {
    fn drop(&mut self) {
        let mut ring = lock();
        if BT_OUTPUT.load(Ordering::Acquire)
            && let Some(ring) = ring.as_mut()
        {
            ring.clear();
        }
        USB_PLAYING.store(false, Ordering::Release);
    }
}

/// The mixer can run while USB is unplugged. Bound the backlog so a
/// delayed reader gets recent effects. Do no HID I/O under this lock.
#[cfg(windows)]
pub(super) fn take_for_bluetooth(out: &mut [[f32; 2]]) -> Option<(usize, f32)> {
    let mut guard = lock();
    if !bluetooth_output() || !ACTIVE.load(Ordering::Acquire)
        || LIVE_DISABLED.load(Ordering::Acquire) || STOP.load(Ordering::Acquire)
        || super::playstation::external_mod().streaming
    {
        return None;
    }
    let ring = guard.as_mut()?;
    if !super::rumble_enabled() {
        ring.clear();
        return None;
    }
    ring.trim(BACKLOG);
    Some((ring.pop_into(out), f32::from_bits(GAIN.load(Ordering::Relaxed))))
}

/// Stereo frames from the mixer to the player.
struct Ring {
    data: Box<[[f32; 2]]>,
    start: usize,
    len: usize,
    /// For the log: mixer frames seen, frames dropped, peak before gain.
    frames: u64,
    dropped: u64,
    peak: f32,
}

impl Ring {
    fn new(capacity: usize) -> Self {
        Self {
            data: vec![[0.0; 2]; capacity].into_boxed_slice(),
            start: 0,
            len: 0,
            frames: 0,
            dropped: 0,
            peak: 0.0,
        }
    }

    fn push(&mut self, left: &[f32], right: &[f32]) {
        let cap = self.data.len();
        for (&l, &r) in left.iter().zip(right) {
            if self.len == cap {
                self.start = (self.start + 1) % cap;
                self.len -= 1;
                self.dropped += 1;
            }
            self.data[(self.start + self.len) % cap] = [l, r];
            self.len += 1;
            self.peak = self.peak.max(l.abs()).max(r.abs());
        }
        self.frames += 1;
    }

    /// Takes up to `out.len()` frames; returns how many.
    fn pop_into(&mut self, out: &mut [[f32; 2]]) -> usize {
        let n = out.len().min(self.len);
        let cap = self.data.len();
        for (i, o) in out[..n].iter_mut().enumerate() {
            *o = self.data[(self.start + i) % cap];
        }
        self.start = (self.start + n) % cap;
        self.len -= n;
        n
    }

    /// Drops the oldest frames beyond `max`, so latency stays bounded when
    /// the mixer runs a little faster than the controller.
    fn trim(&mut self, max: usize) {
        if self.len > max {
            let extra = self.len - max;
            self.start = (self.start + extra) % self.data.len();
            self.len = max;
            self.dropped += extra as u64;
        }
    }

    fn clear(&mut self) {
        self.start = 0;
        self.len = 0;
    }
}

static RING_STATE: Mutex<Option<Ring>> = Mutex::new(None);

fn lock() -> std::sync::MutexGuard<'static, Option<Ring>> {
    RING_STATE.lock().unwrap_or_else(|e| e.into_inner())
}

/// Inspired by GIMZZY #90. Lose one pad packet on contention rather than
/// waiting for a controller while mixing the game's main audio.
fn mixer_ring() -> Option<std::sync::MutexGuard<'static, Option<Ring>>> {
    if !MIXER_GUARD.load(Ordering::Relaxed) {
        return Some(lock());
    }
    match RING_STATE.try_lock() {
        Ok(ring) => Some(ring),
        Err(std::sync::TryLockError::Poisoned(e)) => Some(e.into_inner()),
        Err(std::sync::TryLockError::WouldBlock) => None,
    }
}

/// `LARP_PAD_HAPTICS_REARM`: on unless `0` or `off` (trimmed, any case),
/// in which case every path below is the old one exactly. From
/// larpcity/larp PR #6861 (ExzoTikStyle, GPL-3.0-or-later), adapted: this
/// tree reads `auto` in the serialized mode setter. Endpoint wake-ups
/// happen independently of the capture latch and generation.
fn rearm() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        rearm_enabled_value(std::env::var("LARP_PAD_HAPTICS_REARM").ok().as_deref())
    })
}

fn rearm_enabled_value(value: Option<&str>) -> bool {
    value.is_none_or(|v| {
        let v = v.trim();
        v != "0" && !v.eq_ignore_ascii_case("off")
    })
}

/// A live PadHaptics mode, as the F10 menu and the environment spell it.
#[derive(Debug, PartialEq, Eq)]
enum HapticsSetting {
    Off,
    Auto,
    ForceOn,
}

fn parse_haptics_setting(mode: Option<&str>) -> HapticsSetting {
    match mode {
        Some(m)
            if matches!(
                m.trim().to_ascii_lowercase().as_str(),
                "0" | "off" | "false" | "no"
            ) =>
        {
            HapticsSetting::Off
        }
        Some(m) if m.trim().eq_ignore_ascii_case("auto") => HapticsSetting::Auto,
        _ => HapticsSetting::ForceOn,
    }
}

/// Writes `frames` (stereo, before gain) into `out`, an interleaved buffer of
/// `channels` channels, on channels 3 and 4; every other channel is zero.
fn interleave(frames: &[[f32; 2]], gain: f32, level: f32, channels: usize, out: &mut [f32]) {
    out.fill(0.0);
    if channels < 4 {
        return;
    }
    for (frame, o) in frames.iter().zip(out.chunks_exact_mut(channels)) {
        // Attenuate after clipping so even a high source gain respects the
        // chosen vibration level. Leave the speaker channels alone.
        o[2] = (frame[0] * gain).clamp(-1.0, 1.0) * level;
        o[3] = (frame[1] * gain).clamp(-1.0, 1.0) * level;
    }
}

fn gain_from_env() -> Option<f32> {
    let db = std::env::var("LARP_HAPTICS_GAIN_DB")
        .ok()?
        .trim()
        .parse::<f32>()
        .ok()?;
    (db.is_finite() && (-24.0..=24.0).contains(&db)).then(|| 10f32.powf(db / 20.0))
}

/// The `PadHaptics` group, once the title has made it.
///
/// # Safety
/// The title's image is mapped at `base`.
unsafe fn pad_haptics_group(base: usize) -> Option<usize> {
    // SAFETY: globals of the mapped image; the manager and its groups are the
    // title's, alive while its mixer runs.
    unsafe {
        let manager = std::ptr::read_volatile((base + MANAGER) as *const usize);
        if manager == 0 {
            return None;
        }
        let id = std::ptr::read_volatile((base + PAD_HAPTICS_ID) as *const u16);
        let count = std::ptr::read_volatile((manager + GROUP_COUNT) as *const u32);
        let groups = std::ptr::read_volatile((manager + GROUPS) as *const usize);
        (id != 0xffff && u32::from(id) < count && groups != 0)
            .then(|| groups + usize::from(id) * GROUP_SIZE)
    }
}

#[derive(PartialEq, Eq)]
struct Capture(u64);

impl Capture {
    fn current() -> Option<Self> {
        let generation = CAPTURE_GENERATION.load(Ordering::Relaxed);
        (generation & 1 != 0).then_some(Self(generation))
    }

    fn push(self, left: &[f32], right: &[f32]) {
        // Recheck the generation after acquiring the ring.
        if let Some(mut guard) = mixer_ring()
            && let Some(ring) = guard.as_mut()
            && Self::current() == Some(self)
        {
            ring.push(left, right);
        }
    }
}

/// In front of the mixer's per-group output step.
unsafe extern "system" fn output_step(group: usize) -> usize {
    let base = IMAGE.load(Ordering::Relaxed);
    // SAFETY: the title's group, on its mixer thread, after the frame's mix and effects.
    unsafe {
        if capture_needed(
            MIXER_GUARD.load(Ordering::Relaxed),
            USB_PLAYING.load(Ordering::Acquire),
            BT_OUTPUT.load(Ordering::Acquire),
        ) {
            if rearm() {
                if let Some(capture) = Capture::current()
                    && pad_haptics_group(base) == Some(group)
                {
                    take(group, Some(capture));
                }
            } else if ACTIVE.load(Ordering::Relaxed) && pad_haptics_group(base) == Some(group) {
                take(group, None);
            }
        }
        let original = TRAMPOLINE.load(Ordering::Relaxed);
        std::mem::transmute::<usize, unsafe extern "system" fn(usize) -> usize>(original)(group)
    }
}

/// Copies the group's frame into the ring.
///
/// # Safety
/// `group` is the title's `PadHaptics` group, during its output step.
unsafe fn take(group: usize, capture: Option<Capture>) {
    // SAFETY: fields of the title's group; its buffers hold FRAME floats each.
    unsafe {
        let channels = std::ptr::read_volatile((group + GROUP_CHANNELS) as *const u32) as usize;
        let buffers = (group + GROUP_BUFFERS) as *const *const f32;
        if LOG.load(Ordering::Relaxed) && !DESCRIBED.swap(true, Ordering::Relaxed) {
            tracing::info!(
                group = format_args!("{group:#x}"),
                channels,
                output = format_args!(
                    "{:#x}",
                    std::ptr::read_volatile((group + GROUP_OUTPUT) as *const usize)
                ),
                sends = std::ptr::read_volatile((group + GROUP_SENDS) as *const u32),
                "haptics: first PadHaptics frame"
            );
        }
        if channels == 0 {
            return;
        }
        let left = *buffers;
        let right = if channels >= 2 { *buffers.add(1) } else { left };
        if left.is_null() || right.is_null() {
            return;
        }
        let left = std::slice::from_raw_parts(left, FRAME);
        let right = std::slice::from_raw_parts(right, FRAME);
        match capture {
            Some(capture) => capture.push(left, right),
            None => {
                if let Some(mut guard) = mixer_ring()
                    && let Some(ring) = guard.as_mut()
                {
                    ring.push(left, right);
                }
            }
        }
    }
}

#[cfg(windows)]
fn player_started() -> std::sync::MutexGuard<'static, bool> {
    PLAYER_STARTED
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Suspends or resumes capture. Called with PLAYER_STARTED held. A
/// repeated connection must keep both queued samples and in-flight frames
/// from the current session, so an unchanged state is a no-op; a real
/// change clears the ring and advances the generation under the ring lock,
/// which drops mixer frames captured before the change.
#[cfg(windows)]
fn set_capture(active: bool) {
    ACTIVE.store(active, Ordering::Release);
    if Capture::current().is_some() == active {
        return;
    }
    let mut ring = lock();
    if let Some(ring) = ring.as_mut() {
        ring.clear();
    }
    let generation = CAPTURE_GENERATION.load(Ordering::Relaxed);
    CAPTURE_GENERATION.store(generation.wrapping_add(1), Ordering::Relaxed);
}

#[cfg(windows)]
fn player_exited() {
    if !rearm() {
        return;
    }
    // COM initialization can fail before the retry loop, and a panic in
    // the loop skips the running flag's clear. Release capture and the
    // latch here so the next connection or mode change starts a new
    // thread instead of pushing into a ring nobody drains.
    let mut started = player_started();
    set_capture(false);
    *started = false;
    PLAYER_RUNNING.store(false, Ordering::Release);
}

#[cfg(windows)]
struct PlayerExit;

#[cfg(windows)]
impl Drop for PlayerExit {
    fn drop(&mut self) {
        player_exited();
    }
}

/// Starts the player thread if it is not alive, or resumes capture if it
/// is. Called with PLAYER_STARTED held; false when the thread could not
/// start (the latch stays clear, so a later call retries).
#[cfg(windows)]
fn activate_player(started: &mut bool) -> bool {
    if *started {
        set_capture(true);
        wake_probe();
        return true;
    }
    lock().get_or_insert_with(|| Ring::new(RING));
    if let Err(e) = std::thread::Builder::new()
        .name("larp-haptics".into())
        .spawn(|| {
            let _exit = PlayerExit;
            player::run();
        })
    {
        tracing::warn!(error = %e, "haptics: the player thread did not start");
        return false;
    }
    *started = true;
    set_capture(true);
    tracing::info!(
        gain_db = format_args!(
            "{:.1}",
            20.0 * f32::from_bits(GAIN.load(Ordering::Relaxed)).log10()
        ),
        log = LOG.load(Ordering::Relaxed),
        "haptics: the PadHaptics submix goes to the DualSense's actuators (LARP_DS_HAPTICS, LARP_HAPTICS_GAIN_DB, LARP_HAPTICS_LOG)"
    );
    true
}

/// Starts or resumes capture on connection unless the F10 row or shutdown
/// disabled it. A dead player's latch was cleared by its exit guard.
#[cfg(windows)]
fn start_player() -> bool {
    let mut started = player_started();
    !STOP.load(Ordering::Relaxed)
        && !LIVE_DISABLED.load(Ordering::Relaxed)
        && activate_player(&mut started)
}

/// A PlayStation pad connected: rearms capture suspended by an absent pad
/// ('auto') or left by a dead player thread. A no-op when
/// LARP_PAD_HAPTICS_REARM=0, exactly as before (there was no such call).
#[cfg(windows)]
pub(super) fn on_playstation_connected() {
    // Acquire pairs with hook installation in apply_asked.
    if rearm() && HOOKED.load(Ordering::Acquire) {
        start_player();
    }
}

#[cfg(not(windows))]
pub(super) fn on_playstation_connected() {}

/// Applies a live PadHaptics mode under the latch. False if the hook is
/// unavailable, shutdown has begun or the player thread could not start.
#[cfg(windows)]
fn set_live_mode_serialized(mode: &str) -> bool {
    // Serialize the presence check with hotplug so an absent result cannot
    // suspend capture after a concurrent connection has already resumed it.
    let mut started = player_started();
    // Acquire pairs with hook installation in apply_asked.
    if !HOOKED.load(Ordering::Acquire) || STOP.load(Ordering::Relaxed) {
        return false;
    }
    let setting = parse_haptics_setting(Some(mode));
    LIVE_DISABLED.store(setting == HapticsSetting::Off, Ordering::Relaxed);
    if setting == HapticsSetting::ForceOn
        || (setting == HapticsSetting::Auto && (bluetooth_output() || super::playstation::present()))
    {
        return activate_player(&mut started);
    }
    set_capture(false);
    true
}

/// Shutdown's capture half: stop the player and suspend capture under the
/// latch, so no connection or mode change can respawn either afterwards.
/// Safe and idempotent when haptics was never started.
#[cfg(windows)]
fn stop_haptics() {
    if rearm() {
        let started = player_started();
        // Release pairs with the player's loads in its retry and playback loops.
        STOP.store(true, Ordering::Release);
        set_capture(false);
        drop(started);
    } else {
        STOP.store(true, Ordering::Release);
    }
}

#[cfg(not(windows))]
fn stop_haptics() {
    STOP.store(true, Ordering::Release);
}

#[cfg(windows)]
fn ps5_feel_enabled(
    mode: super::playstation::Mode,
    setting: Option<&str>,
    sony_present: impl FnOnce() -> bool,
) -> bool {
    mode != super::playstation::Mode::Off && super::feel::wanted(setting, sony_present)
}

/// Puts the PS5 feel in the title when a PlayStation pad is present at startup
/// (`LARP_DS_PS5_FEEL`, default auto; `0`/`off` disables), then hooks the
/// mixer when the haptics are wanted this run (the F10 "Pad haptics" row, or
/// `LARP_DS_HAPTICS=1`).
///
/// # Safety
/// The image of `size` bytes at `base` stays mapped and nothing of it runs yet.
#[cfg(windows)]
unsafe fn apply_asked(base: usize, size: usize) {
    use windows_sys::Win32::System::Memory::{
        MEM_COMMIT, MEM_RESERVE, PAGE_EXECUTE_READWRITE, VirtualAlloc, VirtualProtect,
    };
    let pad_mode = super::playstation::mode();
    let ps5_feel = ps5_feel_enabled(
        pad_mode,
        std::env::var("LARP_DS_PS5_FEEL").ok().as_deref(),
        super::playstation::present,
    );
    let feel = if ps5_feel {
        // SAFETY: the title is mapped and has yet to start.
        unsafe { super::feel::install(base, size) }
    } else {
        super::feel::Placed::default()
    };
    tracing::info!(
        ps5_gain = feel.gain,
        engine_haptics = feel.engine,
        shake_levels = feel.shake,
        "haptics: DualSense PS5 feel"
    );
    FEEL_GAIN.store(feel.gain, Ordering::Relaxed);
    if !crate::settings::haptics_wanted() {
        if !GAIN_EXPLICIT.load(Ordering::Relaxed) {
            GAIN.store(10f32.powf(default_gain_db(feel.gain) / 20.0).to_bits(), Ordering::Relaxed);
        }
        return;
    }
    MIXER_GUARD.store(larp_core::switch_on("LARP_PAD_MIXER_GUARD"), Ordering::Relaxed);
    // Rumble has to leave SDL for the pad's motors to stay compatible with
    // the haptics channel; this link only writes, SDL keeps the reads.
    super::playstation::start_native_rumble();
    let on = |name: &str| std::env::var_os(name).is_some_and(|v| v == "1");
    LOG.store(on("LARP_HAPTICS_LOG"), Ordering::Relaxed);
    if OUTPUT_STEP + OUTPUT_PROLOGUE.len() > size {
        return;
    }
    let at = base + OUTPUT_STEP;
    // SAFETY: inside the mapped image (checked above); nothing runs yet.
    let found = unsafe { std::slice::from_raw_parts(at as *const u8, OUTPUT_PROLOGUE.len()) };
    if found != OUTPUT_PROLOGUE {
        tracing::warn!(
            "haptics: not hooked, the mixer's output step is not the expected code (another build?)"
        );
        return;
    }
    let jump = |to: usize| -> [u8; 14] {
        let mut j = [0xff, 0x25, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
        j[6..].copy_from_slice(&(to as u64).to_le_bytes());
        j
    };
    // SAFETY: a fresh page of our own for the trampoline.
    let trampoline = unsafe {
        VirtualAlloc(
            std::ptr::null(),
            64,
            MEM_COMMIT | MEM_RESERVE,
            PAGE_EXECUTE_READWRITE,
        )
    }
    .cast::<u8>();
    if trampoline.is_null() {
        return;
    }
    // SAFETY: our page: the displaced prologue, then a jump back after it.
    unsafe {
        std::ptr::copy_nonoverlapping(OUTPUT_PROLOGUE.as_ptr(), trampoline, OUTPUT_PROLOGUE.len());
        let back = jump(at + OUTPUT_PROLOGUE.len());
        std::ptr::copy_nonoverlapping(
            back.as_ptr(),
            trampoline.add(OUTPUT_PROLOGUE.len()),
            back.len(),
        );
    }
    *lock() = Some(Ring::new(RING));
    // The F10 row's gain came with the settings; the environment's wins over
    // it, and the default is unity with the PS5 gain in the title, else +8 dB.
    match gain_from_env() {
        Some(gain) => {
            GAIN.store(gain.to_bits(), Ordering::Relaxed);
            GAIN_EXPLICIT.store(true, Ordering::Relaxed);
        }
        None if !GAIN_EXPLICIT.load(Ordering::Relaxed)
            || f32::from_bits(GAIN.load(Ordering::Relaxed)) <= 0.0 =>
        {
            GAIN.store(10f32.powf(default_gain_db(feel.gain) / 20.0).to_bits(), Ordering::Relaxed);
        }
        None => {}
    }
    TRAMPOLINE.store(trampoline as usize, Ordering::Relaxed);
    IMAGE.store(base, Ordering::Relaxed);
    let mut patch = [0x90u8; OUTPUT_PROLOGUE.len()];
    patch[..14].copy_from_slice(&jump(
        output_step as unsafe extern "system" fn(usize) -> usize as usize,
    ));
    let mut old = 0;
    // SAFETY: the title's function head (checked above), made writable for the write and put back.
    unsafe {
        if VirtualProtect(
            at as *const _,
            patch.len(),
            PAGE_EXECUTE_READWRITE,
            &mut old,
        ) == 0
        {
            tracing::warn!("haptics: not hooked, the mixer's code would not become writable");
            return;
        }
        std::ptr::copy_nonoverlapping(patch.as_ptr(), at as *mut u8, patch.len());
        VirtualProtect(at as *const _, patch.len(), old, &mut old);
    }
    let mut started = player_started();
    if let Err(e) = std::thread::Builder::new()
        .name("larp-haptics".into())
        .spawn(|| {
            let _exit = PlayerExit;
            player::run();
        })
    {
        tracing::warn!(error = %e, "haptics: the player thread did not start");
        return;
    }
    *started = true;
    if rearm() {
        set_capture(true);
    }
    drop(started);
    HOOKED.store(true, Ordering::Release);
    ACTIVE.store(true, Ordering::Release);
    tracing::info!(
        gain_db = format_args!(
            "{:.1}",
            20.0 * f32::from_bits(GAIN.load(Ordering::Relaxed)).log10()
        ),
        log = LOG.load(Ordering::Relaxed),
        "haptics: the PadHaptics submix goes to the DualSense's actuators (LARP_DS_HAPTICS, LARP_HAPTICS_GAIN_DB, LARP_HAPTICS_LOG)"
    );
}

/// Plays the ring on the controller's audio endpoint.
#[cfg(windows)]
mod player {
    use super::{BACKLOG, GAIN, LOG, NO_ENDPOINT, PLAYER_RUNNING, RATE, STOP, interleave, lock};
    use std::sync::atomic::Ordering;
    use std::time::{Duration, Instant};

    use windows::Win32::Foundation::PROPERTYKEY;
    use windows::Win32::Media::Audio::{
        AUDCLNT_SHAREMODE_SHARED, DEVICE_STATE_ACTIVE, IAudioClient, IAudioRenderClient, IMMDevice,
        IMMDeviceEnumerator, MMDeviceEnumerator, eRender,
    };
    use windows::Win32::System::Com::StructuredStorage::PropVariantClear;
    use windows::Win32::System::Com::{
        CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree,
        STGM_READ,
    };
    use windows::Win32::System::Variant::VT_LPWSTR;
    use windows::core::GUID;

    /// `PKEY_Device_FriendlyName`.
    const FRIENDLY_NAME: PROPERTYKEY = PROPERTYKEY {
        fmtid: GUID::from_u128(0xa45c254e_df1c_4efd_8020_67d146a850e0),
        pid: 14,
    };
    /// Buffer asked of WASAPI and how full we keep it (100 ns units / frames).
    const BUFFER_HNS: i64 = 400_000;
    const TARGET_FRAMES: u32 = RATE / 1000 * 25;
    /// `WAVE_FORMAT_IEEE_FLOAT` and `WAVE_FORMAT_EXTENSIBLE`.
    const FLOAT_TAG: u16 = 3;
    const EXTENSIBLE_TAG: u16 = 0xfffe;
    /// `KSDATAFORMAT_SUBTYPE_IEEE_FLOAT`.
    const FLOAT_SUBTYPE: GUID = GUID::from_u128(0x00000003_0000_0010_8000_00aa00389b71);

    pub fn run() {
        PLAYER_RUNNING.store(true, Ordering::Release);
        inner();
        PLAYER_RUNNING.store(false, Ordering::Release);
    }

    fn inner() {
        // SAFETY: COM on this thread of ours.
        if let Err(e) = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.ok() {
            tracing::warn!(error = %e, "haptics: no COM; not played");
            return;
        }
        let mut announced = false;
        loop {
            if STOP.load(Ordering::Relaxed) {
                break;
            }
            // SAFETY: COM calls with parameters built here.
            match unsafe { find() } {
                Ok(Some((device, name))) => {
                    announced = false;
                    NO_ENDPOINT.store(false, Ordering::Relaxed);
                    // SAFETY: as above.
                    if let Err(e) = unsafe { play(&device, &name) } {
                        tracing::warn!(error = %e, "haptics: playback stopped; looking for the controller again");
                    }
                }
                Ok(None) if !announced => {
                    NO_ENDPOINT.store(true, Ordering::Relaxed);
                    if super::bluetooth_enabled() {
                        tracing::info!("haptics: no USB audio endpoint. Bluetooth output enabled for a connected DualSense (LARP_DS_BT_HAPTICS)");
                    } else {
                        tracing::warn!("haptics: no USB audio endpoint. Connect a DualSense by USB or enable Bluetooth haptics");
                    }
                    announced = true;
                }
                Ok(None) => NO_ENDPOINT.store(true, Ordering::Relaxed),
                Err(e) => tracing::warn!(error = %e, "haptics: could not list audio endpoints"),
            }
            // The USB probe must not discard a wireless
            // effect mid-stream. Check ownership inside the ring lock.
            if let Some(ring) = lock().as_mut()
                && !super::bluetooth_output()
            {
                ring.clear();
            }
            if STOP.load(Ordering::Relaxed) {
                break;
            }
            super::wait_for_probe();
        }
        // Nobody consumes the ring any more: the mixer's copies become a
        // no-op instead of filling and dropping.
        *lock() = None;
    }

    /// Whether an endpoint name is the controller's.
    pub(super) fn is_dualsense(name: &str) -> bool {
        name.contains("DualSense") || name.contains("Wireless Controller")
    }

    /// The controller's endpoint: a render endpoint by its name, with 4 channels.
    unsafe fn find() -> windows::core::Result<Option<(IMMDevice, String)>> {
        // SAFETY: COM calls with parameters built here; the property and the
        // mix format are read, then freed.
        unsafe {
            let devices: IMMDeviceEnumerator =
                CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
            let list = devices.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE)?;
            for i in 0..list.GetCount()? {
                let device = list.Item(i)?;
                let Ok(store) = device.OpenPropertyStore(STGM_READ) else {
                    continue;
                };
                let Ok(mut value) = store.GetValue(&FRIENDLY_NAME) else {
                    continue;
                };
                let inner = &value.Anonymous.Anonymous;
                let name = if inner.vt == VT_LPWSTR && !inner.Anonymous.pwszVal.is_null() {
                    inner.Anonymous.pwszVal.to_string().unwrap_or_default()
                } else {
                    String::new()
                };
                let _ = PropVariantClear(&mut value);
                if !is_dualsense(&name) {
                    continue;
                }
                let client: IAudioClient = device.Activate(CLSCTX_ALL, None)?;
                let format = client.GetMixFormat()?;
                let channels = (*format).nChannels;
                CoTaskMemFree(Some(format as *const _));
                if channels == 4 {
                    return Ok(Some((device, name)));
                }
            }
            Ok(None)
        }
    }

    unsafe fn play(device: &IMMDevice, name: &str) -> windows::core::Result<()> {
        // SAFETY: COM calls with parameters built here; the render buffer is
        // written only between `GetBuffer` and `ReleaseBuffer`.
        unsafe {
            let client: IAudioClient = device.Activate(CLSCTX_ALL, None)?;
            let format = client.GetMixFormat()?;
            let f = *format;
            let float = f.wFormatTag == FLOAT_TAG
                || (f.wFormatTag == EXTENSIBLE_TAG && f.cbSize >= 22 && {
                    // WAVEFORMATEXTENSIBLE: SubFormat after the 18-byte header and 6 more bytes.
                    let sub = (format as *const u8)
                        .add(24)
                        .cast::<GUID>()
                        .read_unaligned();
                    sub == FLOAT_SUBTYPE
                });
            let channels = usize::from(f.nChannels);
            let rate = f.nSamplesPerSec;
            let bits = f.wBitsPerSample;
            let result =
                client.Initialize(AUDCLNT_SHAREMODE_SHARED, 0, BUFFER_HNS, 0, format, None);
            CoTaskMemFree(Some(format as *const _));
            result?;
            if !(float && bits == 32 || !float && bits == 16) {
                tracing::warn!(
                    bits,
                    float,
                    "haptics: the controller's mix format is not 32-bit float or 16-bit; not played"
                );
                return Ok(());
            }
            if rate != RATE {
                tracing::warn!(
                    rate,
                    "haptics: the controller's rate is not 48 kHz; haptics will play off pitch"
                );
            }
            let size = client.GetBufferSize()?;
            let render: IAudioRenderClient = client.GetService()?;
            client.Start()?;
            let _wired = super::Wired::enter();
            tracing::info!(
                name,
                channels,
                rate,
                bits,
                buffer = size,
                "haptics: playing on the controller's channels 3 and 4"
            );
            let target = TARGET_FRAMES.min(size);
            let mut frames = vec![[0f32; 2]; size as usize];
            let mut mixed = vec![0f32; size as usize * channels];
            let mut fused = super::synth::Fused::new();
            let mut logged = Instant::now();
            let (mut played, mut starved) = (0u64, 0u64);
            loop {
                if STOP.load(Ordering::Relaxed) {
                    return Ok(());
                }
                std::thread::sleep(Duration::from_millis(3));
                if super::super::playstation::external_mod().streaming {
                    continue;
                }
                let padding = client.GetCurrentPadding()?;
                if padding >= target {
                    continue;
                }
                let want = (target - padding) as usize;
                let (got, stats) = {
                    let mut guard = lock();
                    let Some(ring) = guard.as_mut() else {
                        return Ok(());
                    };
                    ring.trim(BACKLOG);
                    let got = ring.pop_into(&mut frames[..want]);
                    let stats = (ring.frames, ring.dropped, ring.peak);
                    if LOG.load(Ordering::Relaxed) && logged.elapsed() >= Duration::from_secs(5) {
                        ring.frames = 0;
                        ring.dropped = 0;
                        ring.peak = 0.0;
                    }
                    (got, stats)
                };
                let (synth_low, synth_high) = if super::synth::enabled() && super::super::rumble_enabled() {
                    super::rumble_levels_for_synth()
                } else {
                    (0.0, 0.0)
                };
                let play_count = if got > 0 {
                    got
                } else if super::synth::enabled() && fused.is_active(synth_low, synth_high) {
                    let n = want.min(RATE as usize / 100);
                    frames[..n].fill([0.0, 0.0]);
                    n
                } else {
                    0
                };
                // Nothing to play: let the endpoint run dry (it plays silence)
                // rather than add latency ahead of the next haptic sound.
                if play_count > 0 {
                    let gain = f32::from_bits(GAIN.load(Ordering::Relaxed));
                    if super::synth::enabled() {
                        for frame in &mut frames[..play_count] {
                            frame[0] = (frame[0] * gain).clamp(-1.0, 1.0);
                            frame[1] = (frame[1] * gain).clamp(-1.0, 1.0);
                        }
                        fused.mix(&mut frames[..play_count], synth_low, synth_high);
                    }
                    let effective_gain = if super::synth::enabled() { 1.0 } else { gain };
                    let data = render.GetBuffer(play_count as u32)?;
                    let out = &mut mixed[..play_count * channels];
                    interleave(&frames[..play_count], effective_gain, super::super::pad_tune::vibration(), channels, out);
                    if float {
                        std::ptr::copy_nonoverlapping(out.as_ptr(), data.cast::<f32>(), out.len());
                    } else {
                        let data = std::slice::from_raw_parts_mut(data.cast::<i16>(), out.len());
                        for (d, &s) in data.iter_mut().zip(out.iter()) {
                            *d = (s * 32767.0) as i16;
                        }
                    }
                    render.ReleaseBuffer(play_count as u32, 0)?;
                    played += play_count as u64;
                } else if padding == 0 {
                    starved += 1;
                }
                if LOG.load(Ordering::Relaxed) && logged.elapsed() >= Duration::from_secs(5) {
                    let secs = logged.elapsed().as_secs_f32();
                    tracing::info!(
                        mixer_frames_per_s = stats.0 as f32 / secs,
                        dropped = stats.1,
                        peak_db = 20.0 * stats.2.max(1e-9).log10(),
                        played_per_s = played as f32 / secs,
                        starved,
                        "haptics: levels"
                    );
                    logged = Instant::now();
                    played = 0;
                    starved = 0;
                }
            }
        }
    }
}

/// Hooks the PS5 feel and the mixer when wanted this run, once, in the main
/// image.
#[cfg(windows)]
pub(super) fn install() {
    static INSTALLED: AtomicBool = AtomicBool::new(false);
    if INSTALLED.swap(true, Ordering::AcqRel) {
        return;
    }
    let Some(base) = crate::runtime::main_image() else {
        return;
    };
    let Some(size) = image_size(base) else {
        tracing::warn!("haptics: not hooked, the title's PE headers could not be read");
        return;
    };
    // SAFETY: called while the HLE modules are set up, before the title runs.
    unsafe { apply_asked(base, size) };
}

/// Nothing to hook outside Windows (the crate runs there only in practice).
#[cfg(not(windows))]
pub(super) fn install() {}

/// Before the process ends: stop the player and let it release WASAPI.
/// Called from `gameinput::end`, after the title's main thread returns.
pub(super) fn end() {
    if !HOOKED.load(Ordering::Acquire) {
        return;
    }
    stop_haptics();
    #[cfg(windows)]
    wake_probe();
    super::playstation::stop_native_rumble();
    let deadline = std::time::Instant::now() + std::time::Duration::from_millis(300);
    while PLAYER_RUNNING.load(Ordering::Acquire) && std::time::Instant::now() < deadline {
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

/// Whether the mixer is hooked this run: the haptics can be turned on and
/// off live once they are.
pub(super) fn is_hooked() -> bool {
    HOOKED.load(Ordering::Acquire)
}

/// Whether the pad's actuators play the game's haptics now.
pub(super) fn active() -> bool {
    ACTIVE.load(Ordering::Acquire)
}

/// Whether the last device scan found no wired DualSense audio endpoint.
pub(super) fn no_endpoint() -> bool {
    NO_ENDPOINT.load(Ordering::Relaxed)
}

/// Turns the haptics on or off while the game runs (`"1"`/`"on"`, else off):
/// `false` when the mixer is not hooked, and it takes the next start
/// (larpcity 32fbe23).
pub(super) fn set_live_mode(mode: &str) -> bool {
    #[cfg(windows)]
    if rearm() {
        return set_live_mode_serialized(mode);
    }
    if !HOOKED.load(Ordering::Acquire) {
        return false;
    }
    let off = matches!(mode.trim().to_ascii_lowercase().as_str(), "0" | "off" | "false" | "no");
    ACTIVE.store(!off, Ordering::Release);
    if off && let Some(ring) = lock().as_mut() {
        ring.clear();
    }
    true
}

#[cfg(all(windows, test))]
pub(super) fn player_started_for_test() -> bool {
    *player_started()
}

/// Returns the start/stop statics to their fresh-process values, so a test
/// that started the player or captured frames leaves no latch behind:
/// PLAYER_STARTED is the player-alive latch, LOG is the cached
/// LARP_HAPTICS_LOG switch and DESCRIBED its one-shot first-frame latch,
/// and the ring is dropped (not merely cleared as in stop_haptics) so its
/// counters reset too. Hook-install state (HOOKED/IMAGE/TRAMPOLINE) is
/// left alone: there is no unhook path.
#[cfg(all(windows, test))]
pub(super) fn reset_for_test() {
    let mut started = player_started();
    *started = false;
    BT_OUTPUT.store(false, Ordering::Release);
    USB_PLAYING.store(false, Ordering::Release);
    ACTIVE.store(false, Ordering::Release);
    LIVE_DISABLED.store(false, Ordering::Release);
    STOP.store(false, Ordering::Release);
    PLAYER_RUNNING.store(false, Ordering::Release);
    LOG.store(false, Ordering::Release);
    DESCRIBED.store(false, Ordering::Release);
    FEEL_GAIN.store(false, Ordering::Release);
    GAIN_EXPLICIT.store(false, Ordering::Release);
    let mut ring = lock();
    *ring = None;
    CAPTURE_GENERATION.store(0, Ordering::Relaxed);
}

/// The actuator gain the F10 row asked for, in dB (clamped to `-24..=24`);
/// a value that is not a number is ignored.
pub(super) fn set_gain_db(db: f32) {
    if !db.is_finite() {
        return;
    }
    GAIN_EXPLICIT.store(true, Ordering::Relaxed);
    GAIN.store(10f32.powf(db.clamp(-24.0, 24.0) / 20.0).to_bits(), Ordering::Relaxed);
}

/// Puts the gain back at its default while the game runs: unity with the PS5
/// feel's gain patch, else +8 dB.
pub(super) fn reset_gain_db() {
    GAIN_EXPLICIT.store(false, Ordering::Relaxed);
    GAIN.store(
        10f32.powf(default_gain_db(FEEL_GAIN.load(Ordering::Relaxed)) / 20.0).to_bits(),
        Ordering::Relaxed,
    );
}

/// A fresh executable page within reach of a 32-bit jump from `base`, for the
/// PS5 feel's relays and stock trampolines.
///
/// # Safety
/// The caller owns the page (`VirtualAlloc` of our own) and writes only its
/// slots.
#[cfg(windows)]
pub(super) unsafe fn alloc_near(base: usize) -> *mut u8 {
    use windows_sys::Win32::System::Memory::{
        MEM_COMMIT, MEM_RESERVE, PAGE_EXECUTE_READWRITE, VirtualAlloc,
    };
    const GRANULE: usize = 0x1_0000;
    const REACH: usize = 0x6000_0000;
    let mut at = (base & !(GRANULE - 1)).saturating_sub(GRANULE);
    let lowest = base.saturating_sub(REACH).max(GRANULE);
    while at >= lowest {
        let page = unsafe {
            VirtualAlloc(
                at as *const _,
                0x1000,
                MEM_COMMIT | MEM_RESERVE,
                PAGE_EXECUTE_READWRITE,
            )
        };
        if !page.is_null() {
            return page.cast();
        }
        at -= GRANULE;
    }
    std::ptr::null_mut()
}

/// Rewrites mapped title bytes, making them writable for the copy and putting
/// the old protection back.
///
/// # Safety
/// `at..at+bytes.len()` is mapped from the title image and no title thread
/// runs yet.
#[cfg(windows)]
pub(super) unsafe fn write_image(at: usize, bytes: &[u8]) -> bool {
    use windows_sys::Win32::System::Memory::{PAGE_EXECUTE_READWRITE, VirtualProtect};
    let mut old = 0;
    unsafe {
        if VirtualProtect(
            at as *const _,
            bytes.len(),
            PAGE_EXECUTE_READWRITE,
            &mut old,
        ) == 0
        {
            return false;
        }
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), at as *mut u8, bytes.len());
        VirtualProtect(at as *const _, bytes.len(), old, &mut old);
    }
    true
}

/// An absolute indirect jump (`jmp [rip+0]; dq to`) as the title-hook
/// trampoline relays use.
#[cfg(windows)]
pub(super) fn absolute_jump(to: usize) -> [u8; 14] {
    let mut j = [0xff, 0x25, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
    j[6..].copy_from_slice(&(to as u64).to_le_bytes());
    j
}

/// The mapped image's `SizeOfImage`, from its PE headers (the loader maps
/// them read-only); `None` when they are not a PE's.
fn image_size(base: usize) -> Option<usize> {
    // SAFETY: the title's mapped image; only the headers at its start are read.
    unsafe {
        let dos = base as *const u8;
        if std::ptr::read_unaligned(dos.cast::<u16>()) != 0x5a4d {
            return None;
        }
        let at = usize::try_from(std::ptr::read_unaligned(dos.add(0x3c).cast::<u32>())).ok()?;
        if at == 0 || at > 0x1000 {
            return None;
        }
        let nt = base.checked_add(at)?;
        if std::ptr::read_unaligned(nt as *const u32) != 0x0000_4550 {
            return None;
        }
        // IMAGE_NT_HEADERS64: optional header at +0x18, SizeOfImage at +0x38.
        let size = std::ptr::read_unaligned((nt + 0x18 + 0x38) as *const u32) as usize;
        (size > 0).then_some(size)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The F10 row's gain is the linear scale the player applies, and the
    /// loudest and quietest it goes are -24 and +24 dB (larpcity 32fbe23).
    #[test]
    fn live_gain_updates_linear_scale_and_clamps() {
        set_gain_db(0.0);
        assert!((f32::from_bits(GAIN.load(Ordering::Relaxed)) - 1.0).abs() < 1e-5);
        set_gain_db(6.0);
        assert!((f32::from_bits(GAIN.load(Ordering::Relaxed)) - 1.995_262).abs() < 1e-4);
        set_gain_db(100.0);
        let max_scale = 10f32.powf(24.0 / 20.0);
        assert!((f32::from_bits(GAIN.load(Ordering::Relaxed)) - max_scale).abs() < 1e-4);
        set_gain_db(-100.0);
        let min_scale = 10f32.powf(-24.0 / 20.0);
        assert!((f32::from_bits(GAIN.load(Ordering::Relaxed)) - min_scale).abs() < 1e-5);
        set_gain_db(f32::NAN);
        set_gain_db(f32::INFINITY);
        assert!((f32::from_bits(GAIN.load(Ordering::Relaxed)) - min_scale).abs() < 1e-5);
    }

    #[test]
    fn ring_keeps_order_and_drops_oldest() {
        let mut r = Ring::new(4);
        r.push(&[1.0, 2.0, 3.0], &[-1.0, -2.0, -3.0]);
        r.push(&[4.0, 5.0], &[-4.0, -5.0]);
        assert_eq!(r.dropped, 1);
        assert_eq!(r.frames, 2);
        assert_eq!(r.peak, 5.0);
        let mut out = [[0.0; 2]; 8];
        assert_eq!(r.pop_into(&mut out), 4);
        assert_eq!(
            out[..4],
            [[2.0, -2.0], [3.0, -3.0], [4.0, -4.0], [5.0, -5.0]]
        );
        assert_eq!(r.pop_into(&mut out), 0);
        r.push(&[1.0, 2.0, 3.0], &[0.0; 3]);
        r.trim(1);
        assert_eq!(r.pop_into(&mut out), 1);
        assert_eq!(out[0], [3.0, 0.0]);
    }

    #[test]
    fn usb_vibration_scales_only_actuator_channels_after_clipping() {
        let mut out = [0.0; 8];
        let frames = [[0.25, -0.125], [-2.0, 4.0]];
        interleave(&frames, 2.0, 0.5, 4, &mut out);
        assert_eq!(out, [0.0, 0.0, 0.25, -0.125, 0.0, 0.0, -0.5, 0.5]);
        interleave(&frames, 24.0, 0.0, 4, &mut out);
        assert_eq!(out, [0.0; 8]);
    }

    #[test]
    fn interleaves_on_channels_3_and_4() {
        let mut out = [9.0f32; 8];
        interleave(&[[0.1, -0.2], [0.5, 0.9]], 2.0, 1.0, 4, &mut out);
        assert_eq!(out, [0.0, 0.0, 0.2, -0.4, 0.0, 0.0, 1.0, 1.0]);
        // Fewer than 4 channels: nothing is played.
        let mut out = [9.0f32; 4];
        interleave(&[[0.1, 0.2], [0.3, 0.4]], 1.0, 1.0, 2, &mut out);
        assert_eq!(out, [0.0; 4]);
    }

    #[test]
    fn reads_size_of_image_from_the_pe_headers() {
        let mut pe = vec![0u8; 0x200];
        pe[0] = b'M';
        pe[1] = b'Z';
        pe[0x3c..0x40].copy_from_slice(&0x80u32.to_le_bytes());
        pe[0x80..0x84].copy_from_slice(b"PE\0\0");
        pe[0x80 + 0x18 + 0x38..0x80 + 0x18 + 0x3c].copy_from_slice(&0xb06c200u32.to_le_bytes());
        assert_eq!(image_size(pe.as_ptr() as usize), Some(0xb06c200));
        // Not a PE: no size, and the install does not touch the image.
        pe[0] = 0;
        assert_eq!(image_size(pe.as_ptr() as usize), None);
    }

    #[cfg(windows)]
    #[test]
    fn endpoint_names() {
        assert!(player::is_dualsense(
            "Speakers (DualSense Wireless Controller)"
        ));
        assert!(player::is_dualsense("Speakers (Wireless Controller)"));
        assert!(!player::is_dualsense("Speakers (Realtek(R) Audio)"));
    }

    #[test]
    fn rearm_switch_is_on_unless_0_or_off() {
        assert!(rearm_enabled_value(None));
        assert!(rearm_enabled_value(Some("1")));
        assert!(rearm_enabled_value(Some("yes")));
        assert!(!rearm_enabled_value(Some("0")));
        assert!(!rearm_enabled_value(Some("off")));
        assert!(!rearm_enabled_value(Some(" OFF ")));
    }

    #[test]
    fn default_gain_is_unity_with_the_ps5_gain_and_eight_db_without() {
        assert_eq!(default_gain_db(true), 0.0);
        assert_eq!(default_gain_db(false), 8.0);
        assert!((10f32.powf(default_gain_db(true) / 20.0) - 1.0).abs() < 1e-6);
        assert!((10f32.powf(default_gain_db(false) / 20.0) - 2.511_886).abs() < 1e-5);
    }

    #[cfg(windows)]
    #[test]
    fn dualsense_off_disables_even_explicit_ps5_feel() {
        use super::super::playstation::Mode;

        assert!(!ps5_feel_enabled(Mode::Off, Some("1"), || panic!("no pad probe while disabled")));
        assert!(ps5_feel_enabled(Mode::Auto, Some("1"), || false));
        assert!(ps5_feel_enabled(Mode::Auto, None, || true));
        assert!(!ps5_feel_enabled(Mode::Auto, None, || false));
    }

    #[test]
    fn haptics_setting_parses_off_auto_and_on() {
        assert_eq!(parse_haptics_setting(None), HapticsSetting::ForceOn);
        assert_eq!(parse_haptics_setting(Some("1")), HapticsSetting::ForceOn);
        assert_eq!(parse_haptics_setting(Some("on")), HapticsSetting::ForceOn);
        assert_eq!(parse_haptics_setting(Some("auto")), HapticsSetting::Auto);
        assert_eq!(parse_haptics_setting(Some("0")), HapticsSetting::Off);
        assert_eq!(parse_haptics_setting(Some("off")), HapticsSetting::Off);
        assert_eq!(parse_haptics_setting(Some("false")), HapticsSetting::Off);
        assert_eq!(parse_haptics_setting(Some("no")), HapticsSetting::Off);
    }

    #[cfg(windows)]
    fn isolated_player_test(name: &str) -> bool {
        isolated_player_test_with(name, None)
    }

    #[cfg(windows)]
    fn isolated_player_test_off(name: &str) -> bool {
        isolated_player_test_with(name, Some("0"))
    }

    #[cfg(windows)]
    fn isolated_player_test_with(name: &str, rearm_switch: Option<&str>) -> bool {
        // Isolate the global player state and make present() false even on
        // a machine with a pad attached. The connection callback is explicit.
        const CHILD: &str = "LARP_TEST_HAPTICS_RECONNECT_CHILD";
        if std::env::var_os(CHILD).is_none() {
            let exe = std::env::current_exe().expect("this test binary");
            let mut cmd = std::process::Command::new(exe);
            cmd.arg("--exact")
                .arg(format!("modules::gameinput::haptics::tests::{name}"))
                .env(CHILD, "1")
                .env("LARP_DUALSENSE", "0");
            match rearm_switch {
                Some(v) => {
                    cmd.env("LARP_PAD_HAPTICS_REARM", v);
                }
                None => {
                    cmd.env_remove("LARP_PAD_HAPTICS_REARM");
                }
            }
            let out = cmd.output().expect("the isolated haptics test started");
            let stdout = String::from_utf8_lossy(&out.stdout);
            assert!(
                out.status.success() && stdout.contains("test result: ok. 1 passed;"),
                "{stdout}{}",
                String::from_utf8_lossy(&out.stderr)
            );
            return false;
        }

        reset_for_test();
        HOOKED.store(true, Ordering::Relaxed);
        *player_started() = true;
        *lock() = Some(Ring::new(4));
        true
    }

    #[cfg(windows)]
    #[test]
    fn mixer_guard_never_waits_on_the_controller_or_captures_for_an_idle_link() {
        if !isolated_player_test("mixer_guard_never_waits_on_the_controller_or_captures_for_an_idle_link") {
            return;
        }
        assert!(!capture_needed(true, false, false));
        assert!(capture_needed(true, true, false));
        assert!(capture_needed(true, false, true));
        assert!(capture_needed(false, false, false));
        assert!(set_live_mode("1"));
        let busy = lock();
        assert!(mixer_ring().is_none());
        Capture::current().unwrap().push(&[1.0], &[2.0]);
        assert_eq!(busy.as_ref().unwrap().len, 0);
        drop(busy);
        Capture::current().unwrap().push(&[3.0], &[4.0]);
        let mut out = [[0.0; 2]; 2];
        let count = lock().as_mut().unwrap().pop_into(&mut out);
        assert_eq!(&out[..count], &[[3.0, 4.0]]);
        MIXER_GUARD.store(false, Ordering::Relaxed);
        Capture::current().unwrap().push(&[5.0], &[6.0]);
        assert_eq!(lock().as_ref().unwrap().len, 1);
    }

    #[cfg(windows)]
    #[test]
    fn usb_probe_backs_off_and_a_connection_or_shutdown_cannot_lose_a_wake() {
        if !isolated_player_test("usb_probe_backs_off_and_a_connection_or_shutdown_cannot_lose_a_wake") {
            return;
        }
        assert_eq!(probe_seconds(true, false), 30);
        assert_eq!(probe_seconds(true, true), 3);
        assert_eq!(probe_seconds(false, false), 3);
        note_usb_link(true);
        assert!(*PROBE.0.lock().unwrap());
        wait_for_probe();
        assert!(!*PROBE.0.lock().unwrap());
        note_usb_link(true);
        assert!(!*PROBE.0.lock().unwrap());
        note_usb_link(false);
        on_playstation_connected();
        assert!(*PROBE.0.lock().unwrap());
        wait_for_probe();
        STOP.store(true, Ordering::Release);
        wait_for_probe();
        assert!(!*PROBE.0.lock().unwrap());
    }

    #[cfg(windows)]
    #[test]
    fn bluetooth_hands_off_to_usb_and_drops_audio_during_disconnect_or_mute() {
        if !isolated_player_test("bluetooth_hands_off_to_usb_and_drops_audio_during_disconnect_or_mute") {
            return;
        }
        let fill = || lock().as_mut().unwrap().push(&[0.25, 0.5], &[-0.5, -0.25]);
        let mut samples = [[0.0; 2]; 4];
        GAIN.store(0.75f32.to_bits(), Ordering::Relaxed);
        set_bluetooth_output(true);
        assert!(set_live_mode("auto"));
        fill();
        assert_eq!(take_for_bluetooth(&mut samples), Some((2, 0.75)));
        assert_eq!(samples[1], [0.5, -0.25]);
        {
            let _usb = Wired::enter();
            fill();
            assert_eq!(take_for_bluetooth(&mut samples), None);
            set_bluetooth_output(false);
            assert_eq!(lock().as_mut().unwrap().len, 2);
            set_bluetooth_output(true);
        }
        assert_eq!(take_for_bluetooth(&mut samples), Some((0, 0.75)));
        fill();
        set_bluetooth_output(false);
        assert_eq!(take_for_bluetooth(&mut samples), None);
        fill();
        set_bluetooth_output(true);
        assert_eq!(take_for_bluetooth(&mut samples), Some((0, 0.75)));
        fill();
        super::super::set_rumble_enabled(false);
        assert_eq!(take_for_bluetooth(&mut samples), None);
        super::super::set_rumble_enabled(true);
        assert_eq!(take_for_bluetooth(&mut samples), Some((0, 0.75)));
        assert!(set_live_mode("off"));
        on_playstation_connected();
        assert_eq!(take_for_bluetooth(&mut samples), None);
        assert!(set_live_mode("1"));
        fill();
        stop_haptics();
        assert_eq!(take_for_bluetooth(&mut samples), None);
    }

    #[cfg(windows)]
    #[test]
    fn delayed_mixer_write_is_dropped_after_resume() {
        if !isolated_player_test("delayed_mixer_write_is_dropped_after_resume") {
            return;
        }
        assert!(set_live_mode("1"));
        // Pause the callback between output_step's check and the ring lock.
        let delayed = Capture::current().expect("capture started");
        assert!(set_live_mode("auto"));
        on_playstation_connected();
        delayed.push(&[1.0], &[2.0]);
        Capture::current()
            .expect("capture resumed")
            .push(&[3.0], &[4.0]);

        let mut out = [[0.0; 2]; 2];
        let count = lock().as_mut().unwrap().pop_into(&mut out);
        assert_eq!(&out[..count], &[[3.0, 4.0]]);
    }

    #[cfg(windows)]
    #[test]
    fn auto_reactivates_capture_on_reconnect() {
        if !isolated_player_test("auto_reactivates_capture_on_reconnect") {
            return;
        }
        assert!(set_live_mode("1"));
        let delayed = Capture::current().expect("capture started");
        Capture::current().unwrap().push(&[1.0], &[2.0]);

        assert!(set_live_mode("auto"));
        assert!(player_started_for_test());
        assert!(Capture::current().is_none());
        delayed.push(&[1.0], &[2.0]);
        assert_eq!(lock().as_ref().unwrap().len, 0);
        on_playstation_connected();
        assert!(Capture::current().is_some(), "Auto must resume capture");
        assert!(player_started_for_test());
        assert_eq!(lock().as_ref().unwrap().len, 0);

        Capture::current().unwrap().push(&[3.0], &[4.0]);
        on_playstation_connected();
        assert_eq!(lock().as_ref().unwrap().len, 1, "keep active samples");
        assert!(set_live_mode("0"));
        on_playstation_connected();
        assert!(Capture::current().is_none());
        assert!(set_live_mode("1"));
        assert!(Capture::current().is_some());
        drop(PlayerExit);
        assert!(!player_started_for_test());
        assert!(Capture::current().is_none());
        // Upstream's stop(): this tree's serialized capture half of end().
        stop_haptics();
        on_playstation_connected();
        assert!(!set_live_mode("1"));
        assert!(Capture::current().is_none());
    }

    #[cfg(windows)]
    #[test]
    fn player_unwind_releases_capture_and_latch() {
        if !isolated_player_test("player_unwind_releases_capture_and_latch") {
            return;
        }
        assert!(set_live_mode("1"));
        assert!(Capture::current().is_some());
        assert!(player_started_for_test());
        PLAYER_RUNNING.store(true, Ordering::Release);
        let result = std::panic::catch_unwind(|| {
            let _exit = PlayerExit;
            panic!("simulated player failure");
        });
        assert!(result.is_err());
        assert!(Capture::current().is_none());
        assert!(!player_started_for_test());
        assert!(!PLAYER_RUNNING.load(Ordering::Acquire));
    }

    #[cfg(windows)]
    #[test]
    fn rearm_off_restores_the_old_active_latch() {
        if !isolated_player_test_off("rearm_off_restores_the_old_active_latch") {
            return;
        }
        assert!(!rearm());
        assert!(set_live_mode("1"));
        assert!(ACTIVE.load(Ordering::Relaxed));
        assert!(Capture::current().is_none());
        assert_eq!(CAPTURE_GENERATION.load(Ordering::Relaxed), 0);
        assert!(set_live_mode("0"));
        assert!(!ACTIVE.load(Ordering::Relaxed));
        on_playstation_connected();
        assert!(!ACTIVE.load(Ordering::Relaxed));
        assert_eq!(CAPTURE_GENERATION.load(Ordering::Relaxed), 0);
    }

    #[cfg(windows)]
    #[test]
    fn reset_for_test_clears_the_player_latch_and_generation() {
        *player_started() = true;
        CAPTURE_GENERATION.store(1, Ordering::Relaxed);
        ACTIVE.store(true, Ordering::Release);
        LIVE_DISABLED.store(true, Ordering::Release);
        STOP.store(true, Ordering::Release);
        LOG.store(true, Ordering::Release);
        DESCRIBED.store(true, Ordering::Release);
        *lock() = Some(Ring::new(4));

        reset_for_test();

        assert!(!player_started_for_test());
        assert_eq!(CAPTURE_GENERATION.load(Ordering::Relaxed), 0);
        assert!(!ACTIVE.load(Ordering::Acquire));
        assert!(!LIVE_DISABLED.load(Ordering::Acquire));
        assert!(!STOP.load(Ordering::Acquire));
        assert!(!LOG.load(Ordering::Acquire));
        assert!(!DESCRIBED.load(Ordering::Acquire));
        assert!(lock().is_none(), "the ring must return to its fresh None");
    }
}
