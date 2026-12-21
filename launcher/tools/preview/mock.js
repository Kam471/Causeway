/* Mock of the Tauri bridge so the launcher frontend runs in a plain browser (screenshots only). */
(() => {
  const q = v => '"' + v + '"'
  const on = (name, val = '1', note = '') => ({ name, on: true, val: q(val), note })
  const off = (name, val = '1', note = '') => ({ name, on: false, val: q(val), note })
  // [name, section, defOn, defVal, effOn, effVal]  (eff differs from def = "changed")
  const rows = [
    ['LARP_ANISOTROPY', 'display', 0, '16', 0, '16'],
    ['LARP_RESOLUTION', 'display', 1, '5120x1440', 1, '5120x1440'],
    ['LARP_FULLSCREEN', 'display', 1, 'on', 1, 'on'],
    ['LARP_ULTRAWIDE_HUD', 'display', 1, '1', 1, '1'],
    ['LARP_BORDERLESS_EXACT', 'display', 0, '1', 1, '1'],
    ['LARP_NO_TEARING', 'display', 0, '1', 0, '1'],
    ['LARP_HDR', 'picture', 0, '1', 1, '1'],
    ['LARP_HDR_PAPER_WHITE', 'picture', 1, '203', 1, '240'],
    ['LARP_HDR_METADATA', 'picture', 0, '1', 0, '1'],
    ['LARP_RAY_TRACING', 'picture', 0, 'reduced', 0, 'reduced'],
    ['LARP_RT_PRESET', 'picture', 0, 'medium', 0, 'medium'],
    ['LARP_UPSCALER_SCALE', 'picture', 1, '0.58', 1, '0.67'],
    ['LARP_DLSS_PRESET', 'picture', 1, 'K', 1, 'K'],
    ['LARP_FRAME_GENERATION', 'frames', 0, '2', 1, '2'],
    ['LARP_DEPTH_PSO_WAIT', 'picture', 1, '1', 1, '1'],
    ['LARP_QUAD_VARIANT_WAIT', 'picture', 0, '1', 0, '1'],
    ['LARP_FIRST_PERSON', 'picture', 0, '1', 0, '1'],
    ['LARP_WATER_TAA_SKIP', 'picture', 1, '1', 1, '1'],
    ['LARP_CARD_RESERVE_MB', 'performance', 1, '1024', 1, '1536'],
    ['LARP_ALIAS_SHARE', 'performance', 1, '1', 1, '1'],
    ['LARP_KEPT_MIPS_MB', 'performance', 0, '2048', 0, '2048'],
    ['LARP_RT_FAST_TRACE', 'performance', 1, '1', 1, '1'],
    ['LARP_F16_NATIVE', 'performance', 1, '1', 1, '1'],
    ['LARP_MESH_EXACT', 'performance', 1, '1', 1, '1'],
    ['LARP_BUFFER_AHEAD', 'performance', 0, '1', 1, '1'],
    ['LARP_HEAP_AHEAD', 'performance', 0, '1', 1, '1'],
    ['LARP_COPY_SLABS', 'performance', 0, 'verify', 0, 'verify'],
    ['LARP_ASYNC_COMPUTE', 'performance', 0, '1', 0, '1'],
    ['LARP_BCPACK_AVX2', 'performance', 1, '1', 1, '1'],
    ['LARP_AUDIO_GAIN', 'audio', 0, '1.0', 0, '1.0'],
    ['LARP_AUDIO_REVERB', 'audio', 1, '1', 0, '1'],
    ['LARP_AUDIO_BUFFER_MS', 'audio', 0, '40', 0, '40'],
    ['LARP_ADS_SENS', 'input', 0, '0.8', 1, '0.8'],
    ['LARP_ACHIEVEMENTS', 'game', 1, '1', 1, '1'],
    ['LARP_NATIVE_MODS', 'game', 1, '1', 1, '1'],
    ['LARP_COOP', 'game', 0, 'host', 1, 'host'],
    ['LARP_CRASH_DUMP', 'diagnostics', 0, '1', 0, '1'],
    ['LARP_CRASH_REGS', 'diagnostics', 0, '1', 0, '1'],
    ['LARP_CACHE_DIR', 'diagnostics', 0, 'D:\\\\shadercache', 0, 'D:\\\\shadercache'],
    ['LARP_CONSOLE_SAFE', 'diagnostics', 1, '1', 1, '1'],
    ['LARP_CORES', 'performance', 0, '8', 0, '8'],
  ]
  const mkLine = (i, o, val) => ({ index: i, off: !o, val: q(val), note: '' })
  const switches = rows.map(([name, section, dOn, dVal, eOn, eVal], i) => ({
    name,
    note: '',
    section: '# --- ' + section + ' ---',
    lines: [mkLine(10 + i, !!dOn, dVal)],
    def: { on: !!dOn, val: q(dVal) },
    eff: { on: !!eOn, val: q(eVal) },
    overridden: dOn !== eOn || dVal !== eVal,
  }))
  let mfgInstalled = []
  const snapshot = () => ({
    paths: { root: 'C:\\GTA6', play: 'C:\\GTA6\\play', bin: 'C:\\GTA6\\play\\bin', src: 'C:\\GTA6\\play\\launch-200-fix.ps1', run: 'C:\\GTA6\\play\\run.ps1', options: 'C:\\GTA6\\play\\options.json', state: 'C:\\GTA6\\play\\launcher.json', exe: 'C:\\GTA6\\play\\bin\\game.exe', log: 'C:\\GTA6\\play\\logs\\latest.log', logs: 'C:\\GTA6\\play\\logs' },
    error: null,
    stateNote: null,
    switches: window.__MOCK_SWITCHES ?? switches,
    seriesS: false,
    intro: true,
    profiles: [{ name: 'daily', count: 38, missing: 0, seriesS: false, intro: true, active: true, names: [], frameRate: null, revision: 'daily-id' }],
    hardwarePresets: [
      { id: 'ps5_pro', label: 'PS5 Pro', tag: '12-16 GB · Ray Reconstruction', summary: 'DLSS Ray Reconstruction, 2x frame generation, Reflex boost and fast RT.', active: false },
      { id: 'high_end', label: 'High End PC', tag: '16-32 GB RTX 4080 class and up', summary: 'Ultra quality tiers with DLSS Ray Reconstruction and Reflex boost.', active: false },
      { id: 'low_end', label: 'Low End', tag: '6 GB · 1080p Series S · 30 FPS', summary: 'Series S at 30 FPS with DLSS Performance and frame generation off.', active: false },
      { id: 'beer-rr', label: 'Beer RR', tag: 'RTX · Raw reflections', summary: 'Beer RR raw reflections with DLSS Ray Reconstruction', active: false },
    ],
    presetRestore: null,
    iniShadows: { path: 'settings.ini', stamp: 'ini-1', rows: [] },
    frameRate: '30',
    rollbacks: [{ name: 'ab-1226', path: 'C:\\GTA6\\play\\rollback\\ab-1226', tip: 'the build before', when: '2026-12-12' }],
    shaderPacks: [],
    srcStamp: '1',
    reviewKey: 'test-revision',
    running: false,
    build: 'ab-1230',
    version: '0.1.0',
    mfgUnlocker: { installed: [...mfgInstalled], downloadLabel: 'Download MFG-Unlocker 1.7.3' },
  })
  const now = Date.now()
  const slot = (s, m, p, a) => ({ slot: s, mission: m, percent: p, autosave: a })
  const friends = {
    friends: [
      { code: 'K7QM4RTX', nick: 'mara', online: true, status: 'playing', story_percent: 46, mission: 'the long con', achievements_unlocked: 17, gamerscore: 380, causeway_build: 'ab-1230', game_build: '1.0.2.1', coop_invite: 'sixm-7k3q-h9dm-2xwp' },
      { code: 'P3HWN8ZD', nick: 'jules', online: true, status: 'launcher', story_percent: 12, mission: 'car service', achievements_unlocked: 4, gamerscore: 85, causeway_build: 'ab-1230', game_build: '1.0.2.1', coop_invite: '' },
      { code: 'D9XTB2LG', nick: 'ocean', online: false, status: 'offline', story_percent: 71, mission: 'high tide', achievements_unlocked: 29, gamerscore: 640, causeway_build: 'ab-1226', game_build: '1.0.2.1', coop_invite: '' },
    ],
    incoming: [],
    outgoing: [],
  }
  const pcChecks = [
    { id: 'hags', title: 'hardware gpu scheduling', tone: 'ok', detail: 'on. frame generation needs it.', fix: null, admin: false, reboot: false },
    { id: 'vram', title: 'video memory', tone: 'ok', detail: '16 gb free of 16 gb.', fix: null, admin: false, reboot: false },
    { id: 'power', title: 'power plan', tone: 'warn', detail: 'balanced. high performance gives steadier frames.', fix: 'switch to high performance', admin: false, reboot: false },
    { id: 'gamemode', title: 'game mode', tone: 'info', detail: 'off. optional.', fix: 'turn on game mode', admin: false, reboot: false },
    { id: 'disk', title: 'free disk space', tone: 'ok', detail: '212 gb free on c:.', fix: null, admin: false, reboot: false },
    { id: 'firewall', title: 'co-op hosting through the windows firewall', tone: 'warn', detail: 'no rule lets friends reach a game you host. the fix allows larp-200-fix.exe only, on private and public networks. no port is opened for anything else.', fix: 'allow co-op hosting', admin: true, reboot: false },
  ]
  const shelf = { version: '0.9.1', packages: true, customLayout: false, items: [
    ...['NativeSettings', 'vise-luau', 'vise-menu', 'vise-mnk', 'vise-textures', 'vise-vfs', 'hello', 'vise-console']
      .map((name, i) => ({ kind: 'plugin', name: name + '.asi', enabled: i < 6, conflict: false })),
    { kind: 'script', name: 'clock.luau', enabled: true, conflict: false },
    { kind: 'package', name: 'scenic-route', enabled: false, conflict: false },
  ] }
  const cmds = {
    vise_mods: () => structuredClone(shelf),
    vise_toggle: ({ kind, name, enabled }) => {
      shelf.items.find(m => m.name === name && m.kind === kind).enabled = enabled
      return structuredClone(shelf)
    },
    launch_solo: () => null,
    startup: () => ({ mode: null, tab: null, run: null }),
    load: snapshot,
    primary_screen: () => ({ width: 5120, height: 1440, refresh: 144 }),
    status: () => ({ running: false, build: 'ab-1230', srcStamp: '1' }),
    runs: () => [
      { name: 'play.log', label: 'latest', latest: true, bytes: 1000, summary: { started: '2026-12-13T09:10:00', ended: '2026-12-13T09:31:00', seconds: 1260, fps: 34.2, fpsLow: 28, freezes: 2, longestMs: 300, warns: 3, errors: 1, cleanEnd: false, firstError: 'device removed', lines: 900, gpu: 'NVIDIA GeForce RTX 5070 Ti · driver 591.44 · 16 gb', cause: 'the graphics driver reset (a gpu crash)' } },
      { name: 'play-20261212-221000.log', label: '12-12 22:10', latest: false, bytes: 1000, summary: { started: '2026-12-12T21:40:00', ended: '2026-12-12T22:10:00', seconds: 1800, fps: 35.1, fpsLow: 29, freezes: 1, longestMs: 280, warns: 2, errors: 1, cleanEnd: false, firstError: 'device removed', lines: 1200, gpu: 'NVIDIA GeForce RTX 5070 Ti · driver 591.44 · 16 gb', cause: 'the graphics driver reset (a gpu crash)' } },
    ],
    diff: () => [],
    read_log: () => ({ reset: false, offset: 0, stamp: '', exists: false, lines: [] }),
    achievements: () => [],
    pc_checks: () => pcChecks,
    pc_fix: () => 'done.',
    pc_fix_all: a => (a?.ids ?? []).map(id => ({ id, ok: true, text: 'done.' })),
    launch_safe: () => null,
    launch: () => null,
    mfg_download: () => {
      if (window.__MOCK_MFG_FAIL === 'download') throw Error('Verified download failed')
      mfgInstalled = ['MFGUnlocker.dll']
      return { snapshot: snapshot(), message: 'Installed MFG Unlocker: bin\\mfg\\MFGUnlocker.dll. The F10 MFG Unlocker setting still controls whether the layer allows it.' }
    },
    mfg_install: args => {
      if (window.__MOCK_MFG_FAIL === 'install') throw Error('The unlocker DLL is not a 64-bit DLL')
      const picked = String(args?.path ?? '').toLowerCase()
      mfgInstalled = [picked.replaceAll('/', '\\').endsWith('winmm.dll') ? 'winmm.dll' : 'MFGUnlocker.dll']
      return { snapshot: snapshot(), message: 'Installed MFG Unlocker: bin\\mfg\\' + mfgInstalled[0] + '.' }
    },
    mfg_remove: () => {
      if (window.__MOCK_MFG_FAIL === 'remove') throw Error('The DLL is in use')
      const removed = mfgInstalled.length > 0
      mfgInstalled = []
      return { snapshot: snapshot(), message: removed ? 'Removed MFGUnlocker.dll from bin\\mfg.' : 'No MFG Unlocker DLL found in bin\\mfg.' }
    },
    launch_rejoin: () => null,
    next_start: () => null,
    coop_crash: () => null,
    clear_cache: () => 1073741824,
    to_tray: () => null,
    from_tray: () => null,
    notify: () => null,
    precompile_cancel: () => null,
    precompile_run: () => new Promise(resolve => {
      const lines = ['precompile: translation key k', 'progress 0/0 list ?', 'progress 4100/90000 shaders ?', 'progress 12345/90000 pipelines 312']
      lines.forEach((line, i) => setTimeout(() => emit('precompile-line', { line }), 300 + i * 900))
      setTimeout(() => resolve({ code: 0, cancelled: false, summary: 'precompile: 90000 pipelines in 218 s (412/s): 11837 compiled, 78163 already cached', log: 'C:\\GTA6\\play\\logs\\precompile.log' }), window.__PREP_MS ?? 2500)
    }),
    read_run: () => ['2026-12-13T09:30:59Z ERROR larp: device removed', 'gpu reset, see C:\\Users\\player\\AppData\\x'],
    saves_info: () => ({ path: 'C:\\Users\\player\\Saved Games\\gta6', count: 4, bytes: 52428800, newest: 'saves-20261212-210000', list: ['saves-20261212-210000', 'saves-20261210-190000'], current: [slot('slot 1', 'car service', 28, false), slot('autosave', 'car service', 28, true)], slots: [[slot('slot 1', 'the long con', 24, false)], [slot('slot 1', 'first day', 9, false)]] }),
    save_thumb: () => null,
    cache_info: () => ({ path: 'D:\\shadercache', exists: true, files: 18234, bytes: 6442450944 }),
    backup_saves: () => 'saves-20261213-100000',
    coop_status: () => 'hosting. waiting for a friend.',
    coop_invite: () => 'sixm-7k3q-h9dm-2xwp',
    build_id: () => ({ causeway_build: 'ab-1230', game_build: '1.0.2.1' }),
    online_story: () => ({ percent: 28, mission: 'car service' }),
    discord_available: () => [true, true],
    discord_status: () => true,
    online_heartbeat: () => null,
    online_state: () => ({ enabled: true, nick: 'kam', code: 'Q4ZB8MNV', configured: true }),
    online_friends: () => friends,
    online_save_inbox: () => ({ inbox: [], sent: [] }),
    online_save_preview: () => ({ slot: 'slot 1', mission: 'car service', percent: 28 }),
    online_friend: () => ({ state: 'ok' }),
    addons_list: () => [
      { id: 'dlss', name: 'dlss runtime', why: 'upscaling and frame generation', size: 52428800, status: 'installed', needed: true, byGame: false },
      { id: 'streamline', name: 'streamline', why: 'frame generation', size: 31457280, status: 'installed', needed: true, byGame: false },
      { id: 'sixm', name: 'sixm', why: 'multiplayer', size: 8388608, status: 'update', needed: false, byGame: false },
      { id: 'vc', name: 'vc runtime', why: 'the game needs it', size: 25165824, status: 'by-game', needed: false, byGame: true },
    ],
    game_check_quick: () => ({ build: 'ab-1230', gameDir: 'C:\\GTA6\\game', full: false, checked: 412, ok: true, differ: [], message: 'all 412 files match.' }),
    sixm_options: () => ({ keepUpdated: true, rejoin: false }),
    update_check: () => ({ current: '0.1.0', latest: '0.1.0', available: false, tag: 'v0.1.0', setupName: '', setupSize: 0, note: null }),
    autoset_detect: () => ({ gpu: { name: 'NVIDIA GeForce RTX 5070 Ti', vendor: 'nvidia', vramMb: 16303, series: 'rtx50' }, cores: 8, threads: 16, ramMb: 32768, width: 5120, height: 1440, refresh: 144 }),
    set_switches: snapshot,
    set_frame_rate: snapshot,
    hardware_preset_preview: ({ id }) => {
      const preset = snapshot().hardwarePresets.find(p => p.id === id) ?? snapshot().hardwarePresets[0]
      return {
        id: preset.id, label: preset.label, tag: preset.tag, summary: preset.summary,
        switches: [{ name: 'LARP_UPSCALER', before: { on: false, val: '"dlss-rr"' }, after: { on: true, val: '"dlss-rr"' }, pinned: true }],
        settings: [{ key: 'reflex', label: 'NVIDIA Reflex', before: null, after: id === 'low_end' ? 'on' : 'boost' }],
        skipped: 0, seriesSBefore: false, seriesSAfter: id === 'low_end', capBefore: '30',
        capAfter: id === 'low_end' ? '30' : '', settingsAvailable: true, settingsNote: null,
        iniStamp: 'ini-1', blocked: null, active: preset.active,
      }
    },
  }
  const mon = { name: 'DISPLAY1', position: { x: 0, y: 0 }, size: { width: 5120, height: 1440 }, scaleFactor: 1, workArea: { position: { x: 0, y: 0 }, size: { width: 5120, height: 1400 } } }
  const plugin = {
    'plugin:window|primary_monitor': () => mon,
    'plugin:window|current_monitor': () => mon,
    'plugin:window|inner_size': () => ({ width: 1280, height: 800 }),
    'plugin:window|scale_factor': () => 1,
    'plugin:window|is_maximized': () => false,
    'plugin:dialog|open': () => window.__MOCK_PICK ?? null,
    'plugin:event|listen': a => { (listeners[a.event] ??= []).push(a.handler); return a.handler },
    'plugin:event|unlisten': () => null,
    'plugin:webview|set_webview_zoom': () => null,
  }
  window.__MOCK_CALLS = []
  let cb = 1
  const callbacks = {}
  const listeners = {}
  const emit = (event, payload) => (listeners[event] ?? []).forEach(id => callbacks[id]?.({ event, id: 0, payload }))
  window.__MOCK_EMIT = emit
  window.__TAURI_INTERNALS__ = {
    metadata: { currentWindow: { label: 'main' }, currentWebview: { windowLabel: 'main', label: 'main' } },
    plugins: {},
    transformCallback: fn => { const id = cb++; callbacks[id] = fn; return id },
    unregisterCallback: () => {},
    convertFileSrc: p => p,
    invoke: async (cmd, args) => {
      window.__MOCK_CALLS.push(cmd)
      if (plugin[cmd]) return plugin[cmd](args)
      if (cmd.startsWith('plugin:')) return null
      if (cmds[cmd]) return cmds[cmd](args)
      if (/^(set_|apply|write|save|open_|restore|rollback)/.test(cmd)) return snapshot()
      console.warn('mock: unhandled command ' + cmd)
      return null
    },
  }
  window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener: () => {} }
})()
