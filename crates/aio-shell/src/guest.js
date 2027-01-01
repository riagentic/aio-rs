// What a page that is not the app's may do: a <Browser>'s guest
// (aio::kit::Browser) and a child window (aio_shell::open_window). Pure:
// main.js wires it, and tests run it in Node (guest.rs).

// The name a page gives a declared preload: Electron drops any other scheme
// from a <webview preload> before main sees it, and it names no file.
exports.PRELOAD = 'file:///aio-guest-preload/'

// A guest's preload `want`: null when none was asked, { name } when it is
// one the app declared (an exact match, so nothing a page writes can climb
// out of the folder they are in), else { why }.
exports.preload = (want, declared) => {
  if (!want) return null
  const name = String(want).startsWith(exports.PRELOAD) ? String(want).slice(exports.PRELOAD.length) : ''
  if (name && declared.includes(name)) return { name }
  return { why: `${JSON.stringify(String(want).slice(0, 200))} is not a declared guest preload (declared: ${declared.join(', ') || 'none'})` }
}

// A guest's host keys (KeyboardEvent.key names): 1 to 16 of at most 32
// characters, as a Set; anything else is null, never half applied.
exports.hostKeys = (keys) => Array.isArray(keys) && keys.length > 0 && keys.length <= 16 &&
  keys.every((k) => typeof k === 'string' && k.length > 0 && k.length <= 32)
  ? new Set(keys)
  : null

// A guest's or child's pop-up: an http(s) link goes to the system browser
// only after a real click or key in that page (main-process input, which a
// page cannot make) in the last 5 s, one per 2 s; `st` is that page's
// { input, opened } (ms). { open: href } or { why }.
exports.popup = (url, now, st) => {
  let u
  try { u = new URL(url) } catch { return { why: 'not a URL' } }
  if (u.protocol !== 'http:' && u.protocol !== 'https:') return { why: `only http(s) links open in the system browser, got ${u.protocol.slice(0, 32)}` }
  if (now - st.input > 5000) return { why: 'no click or key in that page in the last 5 s: a page may not open the system browser by itself' }
  if (now - st.opened < 2000) return { why: 'more than one link in 2 s' }
  return { open: u.href }
}

// A guest's `window.open` that may be a real window (Web { popup_windows }):
// gated as `popup`, and about:blank too (a sign-in opens it, then goes).
exports.popupWindow = (url, now, st) =>
  url === 'about:blank' || url === '' ? exports.popup('https://blank.invalid/', now, st) : exports.popup(url, now, st)

// The hosts a blocklist (Web { blocklist }) names, one per line: `host`, or a
// hosts file's `0.0.0.0 host`; `#` comments. A name with no dot is none.
// `host/path`: only what starts so there. By host: true, or its paths.
exports.blocklist = (text) => {
  const hosts = new Map()
  for (const l of String(text).split('\n')) {
    const w = l.split('#')[0].trim().split(/\s+/)
    const at = w.length === 2 && (w[0] === '0.0.0.0' || w[0] === '127.0.0.1') ? w[1] : w.length === 1 ? w[0] : ''
    const cut = at.includes('/') ? at.indexOf('/') : at.length
    const [h, p] = [at.slice(0, cut).toLowerCase(), at.slice(cut)]
    if (!h.includes('.') || /^[0-9.]+$/.test(h)) continue
    if (p.length < 2) hosts.set(h, true)
    else if (hosts.get(h) !== true) hosts.set(h, [...(hosts.get(h) || []), p])
  }
  return hosts
}

// Is `url`'s host, or a domain it is under, in `hosts`, or its path there?
// A `page` of its own is refused by its host alone.
exports.blocked = (url, hosts, page) => {
  let h, p
  try { const u = new URL(url); h = u.hostname.replace(/\.$/, ''); p = u.pathname + u.search } catch { return false }
  while (h.includes('.')) {
    const on = hosts.get(h)
    if (on === true || (on && !page && on.some((a) => p.startsWith(a)))) return true
    h = h.slice(h.indexOf('.') + 1)
  }
  return false
}

// The origin of `url` ('' when it is none).
const origin = (url) => { try { return new URL(url).origin } catch { return '' } }
exports.origin = origin

// May a child window go to `url`? Never to the app's scheme, a file or
// javascript:; with `origins` listed, only http(s) to those and the one it
// landed on (`ok`, a Set of origins; its first load's redirects are its own
// until `landed`). null, or why not.
exports.childNav = (url, origins, ok, landed) => {
  let u = null
  try { u = new URL(url) } catch {}
  if (!u) return 'not a URL'
  if (['aio:', 'file:', 'javascript:'].includes(u.protocol)) return `a child window never goes to ${u.protocol}`
  if (!origins) return null
  if (u.protocol !== 'http:' && u.protocol !== 'https:') return 'a child window opened with origins goes to http(s) only'
  return !landed || ok.has(u.origin) ? null : `${u.origin} is not one of its origins`
}

// May a <Browser>'s guest show `url` (its src, a load the page asks, a
// navigation)? http(s) and about:blank, and a scheme the app listed (Web {
// schemes }); never a file, chrome:, javascript: or data: unasked. null,
// or why not.
exports.guestSrc = (url, schemes) => {
  let u = null
  try { u = new URL(url) } catch {}
  if (!u) return 'not a URL'
  const s = u.protocol.slice(0, -1)
  if (s === 'http' || s === 'https' || u.href === 'about:blank' || schemes.includes(s)) return null
  return `a <Browser> shows http(s) and about:blank only, not ${s.slice(0, 32)}: Web { schemes: &["${s.slice(0, 32)}"] } allows it`
}

// The window's own keys (aio electron.shortcuts): Ctrl+R, Ctrl+Shift+R and
// Ctrl+F5 reload, Ctrl+P prints, unless `keys` gives them to the page; F12
// and Ctrl+Shift+I toggle DevTools in a dev build or one whose app asked
// (`devtools`: Window { devtools }), and a dev build's Ctrl+Shift+Delete
// clears the cache and reloads. Plain F5 stays the app's. The action, or null.
exports.shortcut = (input, keys, dev, devtools, zoom) => {
  if (input.type !== 'keyDown') return null
  const ctrl = input.control || input.meta
  const k = String(input.key).toLowerCase()
  // The page's zoom, as a browser's: Ctrl with + (or =), - and 0.
  if (zoom && ctrl && !input.alt && (k === '+' || k === '=')) return 'zoom-in'
  if (zoom && ctrl && !input.alt && k === '-') return 'zoom-out'
  if (zoom && ctrl && !input.alt && k === '0') return 'zoom-reset'
  if (!keys.reload && ctrl && (k === 'r' || k === 'f5')) return 'reload'
  if (!keys.print && ctrl && !input.shift && k === 'p') return 'print'
  if ((dev || devtools) && (k === 'f12' || (ctrl && input.shift && k === 'i'))) return 'devtools'
  if (dev && ctrl && input.shift && k === 'delete') return 'clear'
  return null
}

// A DevTools `Input.dispatchKeyEvent` as the input `shortcut` reads.
exports.keyInput = (p) => ({
  type: p.type === 'keyUp' ? 'keyUp' : p.type === 'char' ? 'char' : 'keyDown', key: p.key,
  alt: !!(p.modifiers & 1), control: !!(p.modifiers & 2), meta: !!(p.modifiers & 4), shift: !!(p.modifiers & 8),
})

// The page's zoom after a step (`dir`: 1 in, -1 out, 0 back to 100), in
// percent, along a browser's steps; one off them moves to the next.
const ZOOMS = [50, 67, 75, 80, 90, 100, 110, 125, 150, 175, 200, 250, 300]
exports.zoom = (pct, dir) => {
  if (!dir) return 100
  const next = dir > 0 ? ZOOMS.find((z) => z > pct) : [...ZOOMS].reverse().find((z) => z < pct)
  return next || pct
}

// The window's default right-click menu, for what was clicked (Electron's
// context-menu params): a misspelt word's suggestions (and "Add to
// dictionary"), then Cut, Copy, Paste and Select all in a field, Copy on
// selected text; nothing elsewhere. Items: '-', { label, role },
// { label, replace } (the word put in) or { label, learn }.
exports.contextMenu = (p) => {
  const items = []
  if (p.isEditable && p.misspelledWord) {
    for (const s of (p.dictionarySuggestions || []).slice(0, 5)) items.push({ label: s, replace: s })
    items.push({ label: 'Add to dictionary', learn: p.misspelledWord }, '-')
  }
  const can = p.editFlags || {}
  if (p.isEditable) {
    items.push({ label: 'Cut', role: 'cut', enabled: !!can.canCut }, { label: 'Copy', role: 'copy', enabled: !!can.canCopy },
      { label: 'Paste', role: 'paste', enabled: !!can.canPaste }, '-', { label: 'Select all', role: 'selectAll', enabled: !!can.canSelectAll })
  } else if (String(p.selectionText || '').trim()) {
    items.push({ label: 'Copy', role: 'copy' })
  }
  return items
}

// A refusal's line, said once per kind and key (`said`: a Map of Sets): a
// kind stops after `max` different ones and says so once, the other kinds
// go on, so a page can neither flood the log nor talk it into silence.
// The line to say, or null.
exports.refusal = (said, kind, key, line, max = 32) => {
  if (!said.has(kind)) said.set(kind, new Set())
  const seen = said.get(kind)
  if (seen.has(key) || seen.size > max) return null
  seen.add(key)
  return seen.size > max ? `further ${kind} lines are not said` : line
}

// The line for permission `p` denied to `from` (an origin, never a URL: a
// key in it stays out of the log), naming what would grant it. `who`: the
// app's own page, a child window on its own origin, or another page;
// `grantable`: the names a page may be given (guest.rs PERMISSIONS).
exports.denied = (p, from, who, grantable) => {
  const at = `permission "${p}" DENIED to ${who === 'app' ? "the app's own page" : from || 'an embedded page'}`
  if (p === 'notifications') return `${at}: notifications come from the app (aio_shell::desktop::notify), not a page`
  if (!grantable.includes(p)) return `${at}: no page may hold it`
  if (who === 'app') return `${at}: Window { permissions: &["${p}"] } grants it`
  if (who === 'child') return `${at}: Child { permissions: vec!["${p}".into()] } grants it to the window's own origin`
  return p === 'fullscreen' ? `${at}: Web { fullscreen: true } grants it` : `${at}: a page that is not the app's gets none`
}

// The name `held` (a page's names, guest.rs PERMISSIONS) lacks for
// permission `p`, or null. A camera or microphone ask is Electron's
// "media" with its `types` ('video', 'audio'): each needs "camera" or
// "microphone", and "media" holds both; one of no known type (a device
// list) needs either.
exports.lacks = (held, p, types) => {
  if (p !== 'media' || held.includes('media')) return held.includes(p) ? null : p
  const need = types.map((t) => ({ audio: 'microphone', video: 'camera' })[t])
  if (!need.length || need.includes(undefined)) return held.includes('camera') || held.includes('microphone') ? null : 'media'
  return need.find((n) => !held.includes(n)) || null
}

// The names a page's ask for `p` (of `types`, as `lacks`) is put to the app
// under (Web { asks }); none: not one it can be asked.
exports.asked = (p, types) => {
  if (p === 'geolocation' || p === 'clipboard-read') return [p]
  const names = types.map((t) => ({ audio: 'microphone', video: 'camera' })[t])
  return p === 'media' && !names.includes(undefined) ? [...new Set(names)] : []
}

// `name`, or `name (2)`, … : the first not `used`.
exports.free = (name, used) => {
  const dot = name.lastIndexOf('.')
  const [stem, end] = dot > 0 ? [name.slice(0, dot), name.slice(dot)] : [name, '']
  for (let i = 1; ; i++) {
    const n = i === 1 ? name : `${stem} (${i})${end}`
    if (!used(n)) return n
  }
}

// A child window's own grant (`grant`: { origin, perms }, Child {
// permissions }): `p` (of `types`, as `lacks`) asked from its own origin
// only, never a frame of another site in it.
exports.childAllows = (grant, p, from, types = []) => !!grant && from === grant.origin && !exports.lacks(grant.perms, p, types)

// A page's beforeunload veto: an exit the app decided leaves anyway; else
// the person is asked Leave / Stay (`confirm`), or the page keeps its say.
exports.unload = (leaving, confirm) => (leaving ? 'leave' : confirm ? 'ask' : 'stay')

// A `Set-Cookie` line one of the app's routes sent the window, for its jar
// (main.js: Chromium keeps no cookie for aio://): what to set, as
// `cookies.set` takes it, or `{ name, path, gone }` (expired, `Max-Age=0`),
// or null (no name). Max-Age outranks Expires; no Path: the request's
// folder (`reqPath`), as RFC 6265 says; Domain is the app's anyway.
exports.cookie = (line, now, reqPath) => {
  const [pair, ...attrs] = String(line).split(';')
  const eq = pair.indexOf('=')
  const name = eq < 0 ? '' : pair.slice(0, eq).trim()
  if (!name) return null
  const dir = String(reqPath).split('?')[0]
  const c = { name, value: pair.slice(eq + 1).trim(), path: dir.lastIndexOf('/') > 0 ? dir.slice(0, dir.lastIndexOf('/')) : '/', httpOnly: false, secure: false, sameSite: 'lax' }
  let maxAge, expires
  for (const a of attrs) {
    const i = a.indexOf('=')
    const k = (i < 0 ? a : a.slice(0, i)).trim().toLowerCase()
    const v = i < 0 ? '' : a.slice(i + 1).trim()
    if (k === 'path' && v.startsWith('/')) c.path = v
    if (k === 'httponly') c.httpOnly = true
    if (k === 'secure') c.secure = true
    if (k === 'samesite') c.sameSite = { strict: 'strict', none: 'no_restriction' }[v.toLowerCase()] || 'lax'
    if (k === 'max-age' && /^-?[0-9]+$/.test(v)) maxAge = Number(v)
    if (k === 'expires' && !Number.isNaN(Date.parse(v))) expires = Date.parse(v) / 1000
  }
  const at = maxAge !== undefined ? now / 1000 + maxAge : expires
  if (at !== undefined && at <= now / 1000) return { name, path: c.path, gone: true }
  if (at !== undefined) c.expirationDate = at
  return c
}

// The GPU process ended (Electron's child-process-gone `d`): the warning.
// `outside`: the app can show other sites (`shell.browser`, `windows`), so
// Chromium's guard against a site that crashed the GPU stays (that site's
// WebGL refused for the run, the app's page too); else it is off (main.js)
// and the page's WebGL comes back once the GPU process does.
exports.outsideSites = (shell) => !!(shell.browser || shell.windows)
// The window's new rect for the app's ask `m` ({width, height}, {x, y} or
// {center}), from the one it has (`now`), on its screen's work area: at
// least its minimum size (`min`: [w, h]), at most the area, and a resized
// or centred window wholly inside it; a place the app names is the app's
// (another screen's, partly off: as a person may drag it).
exports.bounds = (m, now, area, min) => {
  const px = (v, d) => Number.isFinite(v) ? Math.round(v) : d
  const width = Math.min(Math.max(px(m.width, now.width), min[0] || 1), area.width)
  const height = Math.min(Math.max(px(m.height, now.height), min[1] || 1), area.height)
  if (m.center) return { x: area.x + Math.round((area.width - width) / 2), y: area.y + Math.round((area.height - height) / 2), width, height }
  if (Number.isFinite(m.x) || Number.isFinite(m.y)) return { x: px(m.x, now.x), y: px(m.y, now.y), width, height }
  const fit = (v, lo, n, span) => Math.max(lo, Math.min(v, lo + span - n))
  return { x: fit(now.x, area.x, width, area.width), y: fit(now.y, area.y, height, area.height), width, height }
}
// A runtime started with no Chromium sandbox (a Linux that can't: aio-shell's
// runtime.rs) shows the app's own page only: another site's page would
// run unsandboxed, so <Browser> and child windows are off (`shell`
// changed), said with the way to get them back. Null: nothing to turn off.
exports.unsandboxed = (shell, noSandbox) => {
  if (!noSandbox || !exports.outsideSites(shell)) return null
  shell.browser = false
  shell.windows = false
  return "this machine can't start Chromium's sandbox, so the app's other sites are OFF (aio::kit::Browser shows nothing, a child window is refused): a site's page would run unsandboxed. To have them: install the app's .deb (its AppArmor profile lets the sandbox start), or make the runtime's chrome-sandbox root-owned 4755, or allow unprivileged user namespaces"
}
// Is the page drawn in software, whatever GPU the machine lists
// (app.getGPUFeatureStatus())?
exports.gpuUnused = (status) => /^disabled/.test((status && status.gpu_compositing) || '')
// What draws the page (app.getGPUInfo('complete'); null: the CPU, [gpuUnused]), for the log: the GL
// renderer by name (`ANGLE (NVIDIA, …)`), else the active device's ids;
// software said as such (a 3D page is slow there for no visible reason).
const gpuName = (info) => {
  if (info === null) return 'the CPU'
  const devices = (info && info.gpuDevice) || []
  const d = devices.find((g) => g.active) || devices[0]
  const hex = (n) => '0x' + Number(n).toString(16).padStart(4, '0')
  return (info && info.auxAttributes && info.auxAttributes.glRenderer) || (d ? `the GPU ${hex(d.vendorId)}:${hex(d.deviceId)}` : 'an unnamed GPU')
}
exports.gpuSoft = (info) => info === null || /swiftshader|llvmpipe|softpipe|software/i.test(gpuName(info)) || !!(info && info.auxAttributes && info.auxAttributes.softwareRendering)
exports.gpuDraws = (info) => {
  return `the page draws on ${gpuName(info)}${exports.gpuSoft(info) ? ' (software: WebGL and animations are slow; timings are not the GPU\'s)' : ''}`
}
// Has Chromium given the GPU up, its processes ended at `times` (ms)? After 3
// in an hour it draws without one, for good.
exports.gpuOff = (times, now) => times.filter((t) => now - t < 3600000).length >= 3
exports.gpuGone = (d, outside) => `the GPU process ended (${d.reason}, exit ${d.exitCode}): Chromium starts it again${
  outside ? "; a page's WebGL under it may stay off (Chromium's guard, kept while the app shows other sites) until the app restarts" : ''
}; after 3 in an hour the window draws without the GPU, WebGL off, until the app restarts`
