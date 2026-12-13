// A short chime made with WebAudio (no audio file): on an achievement unlock and when a friend
// comes online. Settings > notifications has "sounds" (on unless turned off).

export const SOUNDS_KEY = 'causeway.sounds'

export function soundsOn(): boolean {
  try {
    return localStorage.getItem(SOUNDS_KEY) !== '0'
  } catch {
    return true
  }
}

let ctx: AudioContext | null = null

/** two soft sine notes: up for an unlock, a gentler pair for a friend */
export function chime(kind: 'unlock' | 'friend'): void {
  if (!soundsOn() || typeof AudioContext === 'undefined') return
  try {
    ctx ??= new AudioContext()
    if (ctx.state === 'suspended') void ctx.resume()
    const notes = kind === 'unlock' ? [659.25, 987.77] : [523.25, 659.25]
    const t0 = ctx.currentTime + 0.02
    notes.forEach((freq, i) => {
      const osc = ctx!.createOscillator()
      const gain = ctx!.createGain()
      osc.type = 'sine'
      osc.frequency.value = freq
      const t = t0 + i * 0.12
      gain.gain.setValueAtTime(0.0001, t)
      gain.gain.exponentialRampToValueAtTime(0.12, t + 0.015)
      gain.gain.exponentialRampToValueAtTime(0.0001, t + 0.35)
      osc.connect(gain).connect(ctx!.destination)
      osc.start(t)
      osc.stop(t + 0.4)
    })
  } catch {
    // no sound device: stay quiet
  }
}
