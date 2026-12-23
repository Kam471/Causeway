// Pure comparison shared by the Mac launcher and kit. Reports can come
// from another machine. Every displayed value uses an allowlist. Never
// interpolate user-supplied labels, paths, build strings or errors.
const bool = v => typeof v === 'boolean'
const integer = (min, max) => v => Number.isSafeInteger(v) && v >= min && v <= max
const oneOf = (...valid) => v => valid.includes(v)
const matches = pattern => v => typeof v === 'string' && pattern.test(v)
const record = value => value && typeof value === 'object' && !Array.isArray(value)
const frequency = integer(1000, 999999)
const library = oneOf('D3DMetal', 'vkd3d', 'DXVK', 'DXMT', 'Wine', 'Apple', 'Microsoft', 'absent', 'unknown')
const reported = ['paths', 'runtime', 'loader', 'files', 'memory', 'devices', 'gamepads', 'audio', 'spatial', 'graphics']

const fields = {
  runtime: {
    wineVersion: ['Wine version', matches(/^(?:[1-9][0-9]?\.[0-9]{1,2}(?:\.[0-9]{1,2})?|unknown)$/)],
    wineHost: ['Wine host', oneOf('Darwin', 'Linux', 'other', 'unknown')],
    translationHint: ['Translator hint', oneOf('VirtualApple', 'CrossArch', 'unknown')],
    rosettaPath: ['Rosetta path selected', bool],
    cpuV3: ['x86-64-v3 arithmetic', bool],
    vectorCheck: ['Isolated Rosetta check', bool],
    exception: ['Exception resumed', bool],
    clockHz: ['Clock frequency (Hz)', integer(1, 99999999999)],
  },
  loader: {
    workers: ['Mapped image TLS workers', oneOf(4)],
    afterUnload: ['Host thread after unload', bool],
    reportPairs: ['Concurrent reports matched', oneOf(256)],
  },
  files: {
    bytesPerFile: ['Bytes per test file', oneOf(131109)],
    hostVerified: ['Data and cache verified on host', bool],
  },
  memory: {
    pageBytes: ['Write-watch page (bytes)', oneOf(4096, 8192, 16384, 32768, 65536)],
    aliases: ['Alias and remap', bool],
    partialCommit: ['Partial commit', bool],
    stores: ['Vector stores matched', oneOf(34)],
    wideStores: ['Split vector stores matched', oneOf(99)],
    pressureChecks: ['Simulated Mac pressure signals', oneOf(8)],
    clears: ['Cache-line clears matched', oneOf(12)],
    writeBacks: ['Write-back loops matched', oneOf(20)],
  },
  gamepads: {
    nativePads: ['Apple extended gamepads', integer(0, 999)],
    snapshot: ['Apple gamepad snapshot', bool],
    hapticPads: ['Apple gamepads with haptics', integer(0, 999)],
    motorReplies: ['Synthetic motor replies sent', oneOf(32)],
    hostVerified: ['Motor replies verified on host', bool],
    packets: ['Mac controller packets matched', oneOf(32)],
    slots: ['Mac controller slots tested', oneOf(4)],
  },
  devices: {
    inputMasks: ['Synthetic XInput button combinations', oneOf(16384)],
    rosettaFocus: ['Release controls on app switch', bool],
    shortcutCases: ['Mac keyboard checks', oneOf(30)],
    rosettaKeys: ['Mac keyboard shortcuts', bool],
    wheelCases: ['Wheel motion checks', oneOf(240)],
    rosettaScroll: ['Trackpad scrolling', bool],
    rawInput: ['Raw Input available', bool],
    mice: ['Mice', integer(0, 9999)],
    keyboards: ['Keyboards', integer(0, 9999)],
    otherHid: ['Other HID devices', integer(0, 9999)],
    xinput: ['XInput available', bool],
    controllers: ['Connected XInput slots', integer(0, 4)],
    audioOutput: ['Default audio output', bool],
    channels: ['Output channels', integer(1, 99)],
    sampleHz: ['Mix rate (Hz)', frequency],
    sampleBits: ['Sample width (bits)', oneOf(8, 16, 24, 32, 64)],
  },
  audio: {
    sampleHz: ['Playback rate (Hz)', frequency],
    bufferFrames: ['Frames per buffer', integer(1, 999999)],
    restart: ['Silent playback restarted', bool],
  },
  spatial: {
    retryAttempts: ['Wine spatial retries', integer(0, 144)],
    retrySuccesses: ['Updates recovered by retry', integer(0, 48)],
    fullBufferEvents: ['Deferred full-buffer events', integer(0, 96)],
    longestDeferralRun: ['Most consecutive deferrals', integer(0, 96)],
    stopStage: ['Spatial audio stopped at', oneOf('endpoint', 'client', 'format', 'stream', 'objects', 'start', 'event', 'room', 'reopen', 'drain', 'refill', 'begin', 'buffer', 'end', 'stop', 'delivery')],
    completedBeforeStop: ['Updates before failure', integer(0, 48)],
    objects: ['Static audio objects', oneOf(2)],
    stereoMix: ['Wine stereo mix', bool],
    outputRecovery: ['Simulated output recovery', bool],
    bufferRestart: ['Stereo restart after gap', bool],
    written: ['Stereo frames written', oneOf(12288)],
    sampleHz: ['Object rate (Hz)', oneOf(48000)],
    maxFrames: ['Max frames per object', integer(1, 4800)],
    updates: ['Silent spatial updates', oneOf(48)],
    frames: ['Spatial frames submitted', integer(48, 230400)],
  },
  graphics: {
    wine: ['Wine detected', bool],
    profile: ['Graphics profile', oneOf('Default', 'D3DMetal')],
    d3d12Provider: ['D3D12 library hint', library],
    d3d12CoreProvider: ['D3D12 Core library hint', library],
    dxgiProvider: ['DXGI library hint', library],
    viewFills: ['View heap protection', bool],
    memoryQuery: ['Local memory query', bool],
    localBudgetMiB: ['DXGI local budget (MiB)', integer(0, 9999999)],
    localUsageIncreased: ['Reported usage rose with three buffers', bool],
    trackedHeaps: ['Tracked all three graphics heaps', bool],
    releasedHeaps: ['Observed all three releases', bool],
    budgetCases: ['Shared budget checks', oneOf(4)],
    featureLevel: ['D3D feature level', oneOf('11.0', '12.0')],
    shaderModel: ['Shader model', matches(/^(?:[56]\.[0-9]|unknown)$/)],
    enhancedBarriers: ['Enhanced barriers', bool],
    bindingTier3: ['Binding tier 3', bool],
    typedUav: ['Typed UAV loads', bool],
    waveOps: ['Wave operations', bool],
    minWave: ['Minimum wave lanes', integer(0, 999)],
    maxWave: ['Maximum wave lanes', integer(0, 999)],
    int64: ['64-bit shader integers', bool],
    mesh: ['Mesh shaders', bool],
    dxr11: ['DXR 1.1', bool],
    rayMode: ['Ray traversal', oneOf('hardware', 'software', 'reduced', 'unavailable')],
    barycentrics: ['Barycentrics', bool],
    stencilRef: ['Stencil reference output', bool],
    gpuUpload: ['GPU upload heaps', bool],
    frames: ['Frames matched', integer(1, 4)],
    framePixels: ['Frame pixels matched', oneOf(33153, 116788, 200423, 233576)],
    present: ['Present and two resizes', bool],
    wineShaders: ['Wine shader helpers', bool],
    composition: ['Composition and overlay', bool],
    scaledUiPixels: ['Downsampled UI pixels', oneOf(2304)],
    fractionalUiPixels: ['Fractional UI pixels', oneOf(4608)],
    centredUiPixels: ['Centred UI pixels', oneOf(2560)],
    hdrUiPixels: ['HDR10 UI pixels', oneOf(2304)],
    indirectMode: ['Indirect arguments', oneOf('parallel', 'serial', 'precompiled')],
    indirectParts: ['Indirect parts', oneOf(2, 4)],
    indirectWords: ['Indirect words matched', oneOf(1280)],
    indirectGroups: ['Indirect groups verified', oneOf(100000, 259200)],
    groupParts: ['Verified group batches', oneOf(2, 4)],
    tileTier: ['Verified tiled resources tier', oneOf(2, 3, 4)],
    tileWords: ['Geometry tile words matched', oneOf(262144)],
    libraryWords: ['Compute words after library reload', oneOf(64)],
    libraryPixels: ['Pixels after library reload', oneOf(33153)],
    emulatedAtomics64: ['64-bit image atomic emulation', bool],
    lockBallot: ['Full image lock ballot', bool],
    lockRecovery: ['Shared image lock recovery', bool],
    combinedMaxima: ['Combined 64-bit image maxima', bool],
    typedAtomics64: ['64-bit atomics on typed resources', bool],
    heapAtomics64: ['64-bit atomics on heap resources', bool],
    atomicTexels: ['Atomic texels matched', oneOf(24)],
    atomicReturns: ['Atomic return values matched', oneOf(512)],
    softwareRays: ['Software rays matched', oneOf(64)],
    rayResults: ['Software ray results matched', oneOf(768)],
    queueRecovery: ['Simulated queue recovery and swap chain', bool],
    sampleValues: ['Offset sample values matched', oneOf(416)],
  gatherValues: ['Gather position values matched', oneOf(512)],
  gatherPrograms: ['Gather position programs checked', oneOf(4)],
    gradientValues: ['Explicit gradient values matched', oneOf(256, 384)],
    gradientPrograms: ['Explicit gradient programs', oneOf(8, 12)],
    samplePrograms: ['Offset sample programs checked', oneOf(13)],
    rgbWords: ['RGB32 words matched', oneOf(4992)],
    rgbCases: ['RGB32 cases checked', oneOf(13)],
    lightPath: ['Packed light view', oneOf('copy', 'cast', 'forced', 'refused')],
    lightCopyTexels: ['Packed light texels through buffer', integer(0, 24192)],
    lightCastTexels: ['Packed light texels through direct view', integer(0, 24192)],
    d32ShaderClear: ['D32 shader after clear', bool],
    d32ShaderUpload: ['D32 shader after upload', bool],
    d32ShaderClone: ['D32 shader after copy', bool],
    d32CopyClear: ['D32 readback after clear', bool],
    d32CopyUpload: ['D32 readback after upload', bool],
    d32CopyClone: ['D32 readback after copy', bool],
    d24ShaderClear: ['D24 shader after clear', bool],
    d24ShaderUpload: ['D24 shader after upload', bool],
    d24ShaderClone: ['D24 shader after copy', bool],
    d24CopyClear: ['D24 readback after clear', bool],
    d24CopyUpload: ['D24 readback after upload', bool],
    d24CopyClone: ['D24 readback after copy', bool],
    volumeTexels: ['Volume texels matched', oneOf(16384)],
    volumeWrites: ['Volume writes checked', oneOf(4)],
    volumeSplit: ['Separate 3D texture reads', bool],
    rayWords: ['Ray helper words matched', oneOf(4781)],
    rayPasses: ['Ray preparation passes matched', oneOf(7)],
    explicitMip: ['Explicit writable texture level', bool],
    mipViews: ['Writable mip sizes matched', oneOf(4)],
    meshLinked: ['Translated mesh linked', bool],
    meshPixels: ['Native mesh pixels matched', oneOf(33153)],
    meshFallback: ['Compute mesh fallback', bool],
    meshReplayPixels: ['Compute mesh pixels matched', oneOf(33153)],
    meshWeights: ['Triangle weight fallback enabled', bool],
    meshWeightPixels: ['Mesh triangle weight pixels matched', oneOf(33153)],
    geometryWeights: ['Vertex triangle weight fallback enabled', bool],
    indexedWeightPixels: ['Indexed triangle weight pixels matched', oneOf(33024)],
    meshArgumentWords: ['Indirect mesh words matched', oneOf(288)],
    indirectMeshPixels: ['Indirect mesh pixels matched', oneOf(33153)],
  },
}

export function filterFacts(stage, raw) {
  const result = {}
  if (record(raw) && Object.hasOwn(fields, stage)) {
    for (const [key, [, valid]] of Object.entries(fields[stage])) {
      if (Object.hasOwn(raw, key) && valid(raw[key])) result[key] = raw[key]
    }
  }
  return result
}

const build = matches(/^[a-f0-9]{40}$/)
const guest = oneOf('debug', 'release')
const steps = [
  'App signature', 'App architecture', 'CLI architecture', 'Empty profile',
  'Packaged Metal checks', 'Offline shaders', 'Hardware', 'Texture transfer', 'Draw', 'Indexed rendering', 'GPU-generated draws', 'UI composition', 'Packed lighting', 'Sample offsets', 'Textures',
  'Transfer 1', 'Transfer 2', 'Transfer 3', 'Transfer 4',
  'Rosetta tool signature', 'Rosetta tool architecture', 'Rosetta arithmetic',
  ...reported.map(stage => 'Wine ' + stage),
]

function run(report, n) {
  const t = report.transfer
  if (t?.unit !== 'ns' || t.warmup !== 32 || t.samples !== 1000 ||
      !Array.isArray(t.runs) || t.runs.length > 4 || report.steps['Transfer ' + n] !== 'pass') return
  const rows = t.runs.filter(r => r?.run === n)
  if (rows.length !== 1) return
  const { p50, p95, p99, max } = rows[0]
  if ([p50, p95, p99, max].every(integer(1, Number.MAX_SAFE_INTEGER)) && p50 <= p95 && p95 <= p99 && p99 <= max) {
    return [p50, p95, p99, max].join(' / ')
  }
}

export function comparison(a, b) {
  const reports = [a, b]
  // A stop can arrive between creating the plan and starting the first check.
  const stoppedAtStart = r => r.source === 'launcher' && r.cancelled === true &&
    r.ok === false && Object.keys(r.steps).length === 0
  if (reports.some(r => !record(r?.steps) || (!stoppedAtStart(r) && !oneOf('pass', 'fail')(r.steps['App signature'])))) {
    throw new Error('Expected two Causeway summaries.')
  }
  const notes = []
  const rows = []
  const footer = []
  let group = 'Build'
  if (!build(a.checkout) || a.checkout !== b.checkout || reports.some(r => r.modified !== false)) {
    notes.push('Source revisions differ, include local edits or could not be verified.')
  }
  if (a.kitGuest !== b.kitGuest || reports.some(r => r.guestRequested && !guest(r.kitGuest))) {
    notes.push('Check the guest builds before comparing Wine results.')
  }
  if (reports.some(r => r.cancelled === true)) {
    notes.push('A run was stopped. Only completed checks are shown.')
  }
  if ((a.source === 'launcher') !== (b.source === 'launcher')) {
    notes.push('The launcher and command-line verifier cover different checks. The launcher skips transfer timing runs.')
  }
  const graphics = r => r.graphicsRequested ?? r.guestRequested
  if (graphics(a) !== graphics(b) || ['guestRequested', 'rosettaRequested', 'loaderRequested', 'filesRequested', 'gamepadsRequested', 'audioRequested', 'spatialRequested'].some(k => a[k] !== b[k])) {
    notes.push('Different checks were requested on these Macs.')
  }
  const [left, right] = reports.map(r => Object.fromEntries(reported.map(name =>
    [name, filterFacts(name, r.guest?.[name])])))
  for (const [i, { graphics: g }] of [left, right].entries()) {
    if (g.profile === 'D3DMetal' && [g.d3d12Provider, g.d3d12CoreProvider].includes('vkd3d')) {
      notes.push('Mac ' + (i ? 'B' : 'A') + ' selected D3DMetal but a loaded D3D12 library reports vkd3d. Check the Wine setup.')
    }
  }
  if (left.spatial.stereoMix !== right.spatial.stereoMix && [left, right].every(r => bool(r.spatial.stereoMix))) {
    notes.push('The spatial tests used different mixers. Repeat with the same stereo setting to compare audio.')
  } else if (left.spatial.stereoMix === false && right.spatial.stereoMix === false &&
      (left.spatial.retryAttempts === undefined) !== (right.spatial.retryAttempts === undefined)) {
    notes.push('Only one Mac reported Wine spatial retries. Check the retry setting and guest versions.')
  }
  for (const [i, { spatial: s }] of [left, right].entries()) {
    const mac = i ? 'Mac B' : 'Mac A'
    if (s.stopStage === 'room') {
      notes.push(mac + ' ran out of time waiting for room in the output buffer. Check Silent playback.')
    } else if (s.stereoMix === false && s.fullBufferEvents > 0 && s.longestDeferralRun > 0 &&
        s.longestDeferralRun <= s.fullBufferEvents && reports[i].steps['Wine spatial'] === 'pass') {
      notes.push(mac + ' completed spatial playback after waiting for buffer space. Listen for gaps during Play.')
    }
  }
  if (left.graphics.profile !== right.graphics.profile) {
    notes.push('Graphics profiles differ or one was unavailable.')
  }
  notes.push('A dash means no result was reported. A failed stage can still have individual matches.')
  function row(label, values, valid) {
    const cells = values.map(v => !valid(v) ? '—' : bool(v) ? (v ? 'yes' : 'no') : v)
    if (cells.some(cell => cell !== '—')) {
      rows.push({ group, label, left: String(cells[0]), right: String(cells[1]) })
    }
  }
  const add = (label, get, valid) => row(label, reports.map(get), valid)
  add('Launcher version', r => r.launcherVersion, matches(/^\d{1,3}\.\d{1,3}\.\d{1,3}$/))
  add('Stopped early', r => r.cancelled, bool)
  add('Source revision', r => build(r.checkout) ? r.checkout.slice(0, 12) : null, matches(/^[a-f0-9]{12}$/))
  add('Local edits', r => r.modified, bool)
  add('Kit guest', r => r.kitGuest, guest)
  group = 'Hardware'
  add('Chip', r => r.hardware?.chip, matches(/^M\d{1,3}(?: Pro| Max| Ultra)?(?: \(Virtual\))?$/))
  add('macOS', r => r.hardware?.macOS, matches(/^\d{1,3}(?:\.\d{1,3}){0,2}$/))
  for (const [key, label] of Object.entries({
    logicalCPUs: 'Logical CPUs', memoryMiB: 'Memory (MiB)', appleGPUFamily: 'Apple GPU family',
    recommendedMiB: 'Recommended working set (MiB)', maxBufferMiB: 'Max buffer (MiB)',
  })) add(label, r => r.hardware?.[key], integer(1, 2 ** 30))
  add('BC textures', r => r.hardware?.bcTextures, bool)
  add('Metal ray tracing API', r => r.hardware?.rayTracingAPI, bool)
  add('Sample counts', r => {
    const values = r.hardware?.sampleCounts
    if (Array.isArray(values) && values.length <= 5 && values.every(oneOf(1, 2, 4, 8, 16))) return values.join(', ')
  }, Boolean)
  group = 'Metal'
  add('Indexed cases matched', r => r.indexedCases, oneOf(4, 8, 12, 16))
  add('GPU-generated cases matched', r => r.generatedCases, oneOf(4, 8, 12, 16))
  add('Metal UI pixels matched', r => r.compositedPixels, oneOf(20992))
  add('Metal sample offsets matched', r => r.sampleValues, oneOf(416))
  add('Metal gradient values matched', r => r.gradientValues, oneOf(384))
  group = 'Checks'
  for (const name of steps) add(name, r => r.steps[name], oneOf('pass', 'fail'))
  for (const [stage, metrics] of Object.entries(fields)) {
    group = 'Wine ' + stage
    for (const [key, [label, valid]] of Object.entries(metrics)) {
      row(label, [left[stage][key], right[stage][key]], valid)
    }
  }
  if (reports.some(r => r.transfer?.runs?.length)) {
    group = 'Transfers'
    for (let n = 1; n <= 4; n++) add('Transfer ' + n + ' (ns)', r => run(r, n), Boolean)
    footer.push('Each transfer row shows p50 / p95 / p99 / max for 1,000 synthetic transfers after 32 warmups.',
      'Times include waiting and CPU verification. They do not measure game frame rate.')
  }
  return { notes, rows, footer }
}
