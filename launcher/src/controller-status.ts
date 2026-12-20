// Summarize only the layer's own output messages. A configuration line
// cannot prove a controller was present, or that anyone felt a vibration.
export type PadReport = 'none' | 'armed' | 'sent' | 'retry' | 'usb' | 'lost' | 'unavailable'

type Entry = { target: string; text: string }

const sink = 'larp_hle::modules::gameinput::playstation::host'
const mixer = 'larp_hle::modules::gameinput::haptics'
const player = mixer + '::player'

export type MotionReport = 'none' | 'ready' | 'missing'
export function motionReport(previous: MotionReport, entries: readonly Entry[], reset: boolean): MotionReport {
  let state: MotionReport = reset ? 'none' : previous
  for (const { target, text } of entries) {
    if (target !== 'larp_hle::modules::gameinput::sdl') continue
    if (text.startsWith('gyro aim: SDL motion ready')) return 'ready'
    if (text.startsWith('gyro aim: no SDL motion sensor') && state !== 'ready') state = 'missing'
  }
  return state
}

export function motionDetails(value: MotionReport) {
  if (value === 'ready') return 'The game log confirms SDL enabled a motion sensor. Hold L2 or LT on foot to use it.'
  if (value === 'missing') return 'SDL did not find a motion sensor on the connected pad. The right stick still works.'
  return 'No motion sensor report in the game log. Enable Gyro aim and start with an SDL3 motion pad.'
}

export function padReport(previous: PadReport, entries: readonly Entry[], reset: boolean): PadReport {
  let state: PadReport = reset ? 'none' : previous
  for (const { target, text } of entries) {
    if (target === sink) {
      if (text.startsWith('DualSense Bluetooth haptics: sent first actuator report')) state = 'sent'
      else if (text.startsWith('DualSense Bluetooth haptics write failed.')) state = 'retry'
    } else if (target === player) {
      if (text.startsWith("haptics: playing on the controller's channels 3 and 4")) state = 'usb'
      else if (text.startsWith('haptics: playback stopped;')) state = 'lost'
      else if (text.startsWith('haptics: no USB audio endpoint. Bluetooth output enabled')) {
        // A delayed USB scan may log this after wireless playback starts.
        if (state === 'none' || state === 'usb' || state === 'lost') state = 'armed'
      }
    } else if (target === mixer && (text.startsWith('haptics: not hooked,') || text.startsWith('haptics: the player thread did not start'))) {
      state = 'unavailable'
    }
  }
  return state
}

const copy: Record<PadReport, [string, string]> = {
  none: ['DualSense feedback and pointer behavior', 'No output report in the recent game log. Connect the controller and play with vibration enabled.'],
  armed: ['Game log · Bluetooth enabled', 'Bluetooth output was enabled. No wireless actuator report was confirmed in the recent log.'],
  sent: ['Game log · Bluetooth report sent', 'The game sent a Bluetooth actuator report. If you felt nothing, check vibration strength in the game.'],
  retry: ['Game log · Bluetooth write failed', 'The last Bluetooth write failed. The game keeps standard rumble and retries. Try reconnecting the pad or using USB.'],
  usb: ['Game log · USB audio started', 'The game started sending haptics over USB audio. A working wired output takes priority over Bluetooth.'],
  lost: ['Game log · USB audio stopped', 'The game lost the wired audio output and started looking for the controller again.'],
  unavailable: ['Game log · Haptics unavailable', 'The game could not start its haptics output. Check the layer version and restart the game.'],
}

export const padLabel = (state: PadReport): string => copy[state][0]
export const padDetails = (state: PadReport): string => copy[state][1]
