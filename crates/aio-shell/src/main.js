// aio shell for the shared Electron runtime: one window on the app's page.
// Node runs only this file. The page gets no Node, no navigation and no
// network: it loads from aio://app and talks to the app through the preload,
// which this file relays to the app's private socket (length-prefixed frames).
const { app, BrowserWindow, Menu, Notification, Tray, dialog, globalShortcut, ipcMain, nativeImage, nativeTheme, net: enet, protocol, screen, session, shell, webContents, webFrameMain } = require('electron')
const net = require('node:net')
const path = require('node:path')
const fs = require('node:fs')
const { pathToFileURL } = require('node:url')

// Electron logs a guest's failed load with the whole address, a private tab's
// too: its code says enough, and the page's own event tells the app the rest.
const logError = console.error
console.error = (...a) => logError(...(String(a[0]).includes('GUEST_VIEW_MANAGER_CALL') ? ['WARN  [aio-shell] a guest\'s call failed:', (a[1] && a[1].code) || 'no code'] : a))
const warn = process.emitWarning
process.emitWarning = (w, ...a) => String(w).startsWith('Failed to load URL:') ? undefined : warn.call(process, w, ...a)

const arg = (k) => (process.argv.find((a) => a.startsWith(`--aio-${k}=`)) || '').slice(k.length + 7)
const dir = __dirname

// aio: Cloud Print's mDNS lookup holds the print dialog until an Avahi timeout.
app.commandLine.appendSwitch('disable-features', 'CloudPrintEnable')
// Linux runs the network service unsandboxed anyway: in the browser process
// it is one process and about 15 MB less per app (measured). On Wayland a
// global shortcut (globalShortcut) goes through the desktop's portal.
if (process.platform === 'linux') app.commandLine.appendSwitch('enable-features', 'NetworkServiceInProcess2,GlobalShortcutsPortal')
// nested or GPU-less displays get the software renderer.
if (arg('gpu') === 'software') app.disableHardwareAcceleration()
// Windows files notifications and taskbar entries under this id.
if (process.platform === 'win32' && arg('id')) app.setAppUserModelId(arg('id'))
// The tray the app declared (desktop.rs), or null.
const TRAY = require(path.join(dir, 'tray.json'))
// What the app allows beyond its own page (guest.rs): <Browser>, child
// windows, guest preloads, permissions, the unload dialog, its keys.
const SHELL = require(path.join(dir, 'shell.json'))
const G = require(path.join(dir, 'guest.js'))
// Web { plain_user_agent }: Chrome's and Safari's names alone, as a browser says.
if (SHELL.plainUserAgent) app.userAgentFallback = app.userAgentFallback.replace(/(\(KHTML, like Gecko\)).*?( Chrome\/\S+).*?( Safari\/\S+)/, '$1$2$3')
// The GPU process crashing is said (guest.js gpuGone). Chromium starts it
// again, and after 3 crashes in a run draws without the GPU (measured:
// WebGL off until the app restarts). Its guard against a site that crashed
// the GPU (that site's WebGL refused for the run) is off unless the app can
// show other sites, for which it is meant: the app's page is no such site,
// and a game would stay without its 3D.
// No sandbox, no other sites (guest.js unsandboxed).
const UNSANDBOXED = G.unsandboxed(SHELL, app.commandLine.hasSwitch('no-sandbox'))
if (UNSANDBOXED) console.error(`ERROR [aio-shell] ${UNSANDBOXED}`)
const OUTSIDE = G.outsideSites(SHELL)
if (!OUTSIDE) app.disableDomainBlockingFor3DAPIs()
// Drawn in software (no GPU, or one that failed here), the page keeps its
// WebGL, slow (SwiftShader): Chromium gives none without this switch, meant
// against other sites' pages, so an app that can show those goes without.
if (!OUTSIDE) app.commandLine.appendSwitch('enable-unsafe-swiftshader')
// The GPU process ended: logged, and told to Rust once its line is there (`gpuTold`).
const gpuEnds = []
let gpuTold = () => {}
app.on('child-process-gone', (_e, d) => {
  if (d.type !== 'GPU') return
  console.error(`WARN  [gpu] ${G.gpuGone(d, OUTSIDE)}`)
  if (d.reason === 'clean-exit' || leaving) return
  gpuEnds.push(Date.now())
  gpuTold({ t: 'window', state: 'gpu', reason: d.reason, off: G.gpuOff(gpuEnds, Date.now()) })
})
// The splash ([build.splash], splash.rs), or null: up first, until the window has painted.
const SPLASH = require(path.join(dir, 'splash.json'))
let splash = null
let splashAt = 0
let splashEnded = false
function openSplash() {
  if (!SPLASH || arg('hidden') === '1') return
  const [light, dark] = SPLASH.bg
  splash = new BrowserWindow({
    width: SPLASH.width, height: SPLASH.height, ...splashPlace(SPLASH.width, SPLASH.height), show: false, frame: false,
    hasShadow: !!SPLASH.windowShadow,
    resizable: false, movable: false, minimizable: false, maximizable: false, fullscreenable: false,
    skipTaskbar: true, title: arg('title'),
    // A rounded or bordered splash ([build.splash] radius, border): clear around its box.
    transparent: !!SPLASH.clear, backgroundColor: SPLASH.clear ? '#00000000' : nativeTheme.shouldUseDarkColors ? dark : light,
    webPreferences: { sandbox: true, contextIsolation: true, nodeIntegration: false, javascript: false },
  })
  splash.webContents.on('will-navigate', (e) => e.preventDefault())
  const up = () => {
    if (!splash || splash.isDestroyed() || splashAt || splashEnded) return
    splashAt = Date.now()
    splash.show()
    console.error(`INFO  [aio-shell] splash: up ${Math.round(process.uptime() * 1000)} ms after the runtime started`)
  }
  splash.once('ready-to-show', up)
  // A hidden window may never paint on a loaded machine (no 'ready-to-show'):
  // up a second after its page loaded, on its background colour if need be.
  splash.webContents.once('did-finish-load', () => setTimeout(up, 1000))
  splash.loadFile(path.join(dir, 'splash.html'))
  setTimeout(() => endSplash(), SPLASH.max)
}
// Where the splash opens ([build.splash] position, presplash.rs `origin`):
// centred on the app's window as last placed (SPLASH.target), on the
// primary display, or on the one under the pointer; kept 64 px inside it.
function splashPlace(w, h) {
  const t = SPLASH.target && { x: SPLASH.target[0], y: SPLASH.target[1], width: SPLASH.target[2], height: SPLASH.target[3] }
  const d = SPLASH.mode === 'pointer' ? screen.getDisplayNearestPoint(screen.getCursorScreenPoint())
    : SPLASH.mode === 'window' && t ? screen.getDisplayMatching(t) : screen.getPrimaryDisplay()
  const a = d.workArea
  const r = SPLASH.mode === 'window' && t ? t : a
  const fit = (v, lo, n, span) => Math.max(lo, Math.min(v, lo + Math.max(0, span - n)))
  const mx = Math.min(64, Math.floor(a.width / 8)), my = Math.min(64, Math.floor(a.height / 8))
  return {
    x: fit(Math.round(r.x + r.width / 2 - w / 2), a.x + mx, w, a.width - 2 * mx),
    y: fit(Math.round(r.y + r.height / 2 - h / 2), a.y + my, h, a.height - 2 * my),
  }
}
// The window may show: once the splash has been up its minimum. `then`
// shows it; the splash goes with it (or at its cap, then).
function endSplash(then) {
  const go = () => {
    splashEnded = true
    if (then) then()
    if (!splash || splash.isDestroyed()) return (splash = null)
    if (splashAt) console.error(`INFO  [aio-shell] splash: gone after ${Date.now() - splashAt} ms${then ? ', the window shown' : ' (its cap)'}`)
    splashAt = 0
    // The last window closing would end the app before its own opened:
    // hidden until the window shows. Faded out first ([build.splash]
    // fade_ms; where the OS fades windows: Windows, macOS).
    const s = splash
    const away = () => {
      if (s.isDestroyed()) return
      if (BrowserWindow.getAllWindows().length > 1) {
        s.destroy()
        if (splash === s) splash = null
      } else s.hide()
    }
    const steps = Math.round((SPLASH.fade || 0) / 16)
    if (steps < 2 || !s.isVisible()) return away()
    let i = 0
    const t = setInterval(() => {
      if (s.isDestroyed() || ++i >= steps) { clearInterval(t); return away() }
      s.setOpacity(1 - i / steps)
    }, 16)
  }
  const left = splash && splashAt ? SPLASH.min - (Date.now() - splashAt) : 0
  if (left > 0) setTimeout(go, left)
  else go()
}
// A real quit (Quit, the app stopping) passes close-to-tray.
let quitting = false
app.on('before-quit', () => { quitting = true })
// An exit the app decided (it stops, its socket closed) is not the page's
// to refuse; the person's own close keeps the page's beforeunload say:
// told once (aio), or asked Leave / Stay (Window { confirm_unload }).
let leaving = false
// A quit asked while a vetoed close is still settling (the page's
// window.close(), then the app stopping) loses its own close of that
// window, and Electron, quitting already, asks no more: closed again
// until the windows are gone.
const leave = () => {
  leaving = true
  app.quit()
  const again = setInterval(() => {
    const open = BrowserWindow.getAllWindows()
    if (!open.length) return clearInterval(again)
    for (const x of open) x.close()
  }, 250)
}
let vetoSaid = false
app.on('web-contents-created', (_e, wc) => wc.on('will-prevent-unload', (e) => {
  const act = G.unload(leaving, SHELL.confirmUnload)
  if (act === 'leave') return e.preventDefault()
  // The page stays: a quit under way is called off (closing hides to the tray again).
  const quit = quitting
  quitting = false
  if (act === 'stay') {
    if (!vetoSaid) console.error('WARN  [aio-shell] the page vetoed leaving (a beforeunload handler): the window stays open and no dialog is shown. Window { confirm_unload: true } asks Leave / Stay. (Said once.)')
    vetoSaid = true
    return
  }
  const owner = BrowserWindow.fromWebContents(wc.hostWebContents || wc)
  const o = { type: 'question', buttons: ['Leave', 'Stay'], defaultId: 0, cancelId: 1, title: 'Leave this page?', message: 'Changes you made may not be saved.' }
  try {
    if ((owner ? dialog.showMessageBoxSync(owner, o) : dialog.showMessageBoxSync(o)) === 0) {
      quitting = quit
      e.preventDefault()
    }
  } catch (err) {
    console.error(`WARN  [aio-shell] the Leave / Stay dialog did not open (${err.message}): the page stays`)
  }
}))

// fetch() and streamed bodies too: the page's requests to the app's routes
// (aio://app/<path>) reach Chromium as they arrive, never held here whole.
protocol.registerSchemesAsPrivileged([{ scheme: 'aio', privileges: { standard: true, secure: true, supportFetchAPI: true, corsEnabled: true, stream: true } }])

// The app's routes, over its private socket (Unix socket or named pipe; the
// app answers this process only): no TCP port. aio's socketFetch
// (electron-shared.ts tmplSocketFetch), as it is: at most 6 connections, as
// Chromium per host; a small or error body read here, so a body nobody reads
// (an <img>'s 404) never holds a connection; everything else streamed, and a
// dropped stream closes its connection; no first byte in AIORT_SOCKET_TIMEOUT_MS
// (aio's AIO_SOCKET_TIMEOUT_MS too; 30 s) is a 504, a dead socket a 502, both in words.
const HTTP_SOCK = arg('http')
const MAX_SOCKETS = 6
const SMALL_BODY = 64 * 1024
const REQ_TIMEOUT_MS = ((s) => /^[0-9]+$/.test(s) && Number(s) > 0 ? Number(s) : 30000)(String(process.env.AIORT_SOCKET_TIMEOUT_MS || process.env.AIO_SOCKET_TIMEOUT_MS || '').trim())
let agent = null
function socketFetch(reqPath, method, headers, body) {
  const http = require('node:http')
  const { Readable } = require('node:stream')
  agent = agent || new http.Agent({ keepAlive: true, maxSockets: MAX_SOCKETS })
  const where = `socket (${HTTP_SOCK})`
  return new Promise((resolveRaw) => {
    let settled = false
    let deadline
    const resolve = (r) => {
      if (settled) return
      settled = true
      clearTimeout(deadline)
      resolveRaw(r)
    }
    const r = http.request({ socketPath: HTTP_SOCK, agent, path: reqPath, method, headers }, (res) => {
      // Each Set-Cookie its own (`getSetCookie`, the jar's).
      const h = new Headers()
      for (const [k, v] of Object.entries(res.headers)) for (const x of [].concat(v)) h.append(k, x)
      const status = res.statusCode || 200
      // A body-less status carries no stream: Response() throws.
      if (status === 204 || status === 304 || method === 'HEAD') { res.resume(); resolve(new Response(null, { status, headers: h })); return }
      const len = Number(res.headers['content-length'])
      if ((Number.isFinite(len) && len <= SMALL_BODY) || status >= 400) {
        const chunks = []
        let got = 0
        let capped = false
        res.on('data', (c) => {
          got += c.length
          chunks.push(c)
          // An error body of no said length: its first page, the rest dropped.
          if (got > SMALL_BODY) { capped = true; res.destroy() }
        })
        // A said length that did not all arrive is a truncated answer, never a short 200.
        const done = () => {
          if (!capped && Number.isFinite(len) && got < len) {
            resolve(new Response(`aio: the app closed the connection after ${got} of ${len} bytes of ${reqPath}: the response is truncated`, { status: 502, headers: { 'Content-Type': 'text/plain' } }))
            return
          }
          resolve(new Response(Buffer.concat(chunks), { status, headers: h }))
        }
        res.on('end', done)
        res.on('close', done)
        res.on('error', done)
        return
      }
      resolve(new Response(new ReadableStream({
        start(c) {
          res.on('data', (chunk) => {
            try { c.enqueue(new Uint8Array(chunk)) } catch (_) { res.destroy(); return }
            if (c.desiredSize !== null && c.desiredSize <= 0) res.pause()
          })
          res.on('end', () => { try { c.close() } catch (_) {} })
          res.on('error', (e) => { try { c.error(e) } catch (_) {} })
        },
        pull() { res.resume() },
        cancel() { res.destroy() },
      }), { status, headers: h }))
    })
    r.on('error', (e) => resolve(new Response(`aio: cannot reach the app over its ${where}: ${e.message}`, { status: 502, headers: { 'Content-Type': 'text/plain' } })))
    deadline = setTimeout(() => {
      const msg = `aio: no answer from the app for ${method} ${reqPath} after ${REQ_TIMEOUT_MS} ms over its ${where}. The request was dropped so the window keeps working; if this route is that slow to its first byte, raise AIORT_SOCKET_TIMEOUT_MS.`
      try { console.error(`WARN  [aio-shell] ${msg}`) } catch (_) {}
      resolve(new Response(msg, { status: 504, headers: { 'Content-Type': 'text/plain' } }))
      try { r.destroy(new Error(`aio: request timed out after ${REQ_TIMEOUT_MS} ms`)) } catch (_) {}
    }, REQ_TIMEOUT_MS)
    if (body) Readable.fromWeb(body).pipe(r)
    else r.end()
  })
}

// The app's cookies: Chromium keeps none for aio:// (not a cookie scheme,
// whatever its privileges), so an HttpOnly session a sign-in route sets
// would be dropped. They are kept here instead, as a browser would keep
// them: in the window's own cookie store (on disk with its profile, until
// they expire), under a stand-in origin no page can load, and sent with
// each request to the app's routes. Only the app's page reaches aio://app.
const JAR = 'https://app.aio.invalid'
async function keepCookies(lines, reqPath) {
  const jar = session.defaultSession.cookies
  for (const l of lines) {
    const c = G.cookie(l, Date.now(), reqPath)
    if (!c) continue
    const url = JAR + c.path
    try {
      if (c.gone) await jar.remove(url, c.name)
      else await jar.set({ url, ...c })
    } catch (e) {
      console.error(`WARN  [aio-shell] the cookie ${c.name} the app set is not kept: ${e.message}`)
    }
  }
  await jar.flushStore().catch(() => {})
}
async function cookiesFor(pathname) {
  const all = await session.defaultSession.cookies.get({ url: JAR + pathname }).catch(() => [])
  return all.map((c) => `${c.name}=${c.value}`).join('; ')
}

// Frames from the app socket, split by their 4-byte big-endian length.
// A frame's reads are joined once, when it is whole: joined at each read,
// a 16 MB frame held the main process 0.6 s (64 KB reads), 64 MB 8 s.
function frames(onFrame) {
  let parts = []
  let have = 0
  return (chunk) => {
    parts.push(chunk)
    have += chunk.length
    while (have >= 4) {
      if (parts[0].length < 4) parts = [Buffer.concat(parts, have)]
      const n = parts[0].readUInt32BE(0)
      if (have < 4 + n) break
      const buf = parts.length === 1 ? parts[0] : Buffer.concat(parts, have)
      onFrame(buf.subarray(4, 4 + n))
      const rest = buf.subarray(4 + n)
      parts = rest.length ? [rest] : []
      have = rest.length
    }
  }
}

// The keys the page waits on (air's page.js `ask`): the page holds its
// frame, so the frame shows the key's answer, as a page that does its
// work in its key handler shows it. The app's frames up to its `[0]`
// (air::ANSWERED) are the answer, given back at once; at most ASK_MS,
// then the rest comes as any frame does. The app answers in order: `owed`
// holds when each key still unanswered went, a late one's included.
// A key while an answer is still owed is not waited for: the app is
// behind, its answer would come after the others (each held the page
// ASK_MS, its drawing too, under a held key's repeats; their stale ones
// the app drops: fresh.rs). An answer over ASK_MS is said once, `say`.
function asks(toApp, say, now) {
  const ASK_MS = 50
  let asked = null
  let owed = []
  let said = false
  const answer = () => {
    if (!asked) return
    clearTimeout(asked.timer)
    // A handler prevented the key's default: an entry numbered -1 says so (preload.js).
    asked.e.returnValue = asked.prevented ? [...asked.frames, [-1]] : asked.frames
    asked = null
  }
  return {
    // A key's frame `bytes`, `frames` the page may not have yet.
    ask(e, bytes, frames) {
      toApp(bytes)
      owed.push(now())
      if (asked || owed.length > 1) return void (e.returnValue = [])
      asked = { e, frames, timer: setTimeout(answer, ASK_MS) }
    },
    // A frame for the page: held in the answer being waited for?
    held(f) {
      if (asked) asked.frames.push(f)
      return !!asked
    },
    // The app's end of the oldest key's answer (`prevented`: air::PREVENTED).
    answered(prevented) {
      const at = owed.shift()
      if (at === undefined) return
      if (asked && !owed.length) asked.prevented = prevented
      const took = Math.round(now() - at)
      if (took > ASK_MS && !said) {
        said = true
        say(`key answers take ${took} ms > ${ASK_MS} ms: a key no longer waits while one is owed`)
      }
      if (!owed.length) answer()
    },
    reset() {
      answer()
      owed = []
    },
  }
}

// The frames sent to the page it may not have applied yet, for a key's
// answer to resend: exactly those from the page's `next` on (usually
// none: an up-to-date page has them all), kept at most RECENT_MS,
// RECENT_MAX of them, RECENT_BYTES in all as a bound. One let go while
// still on its way (a page held past these) is missing from an answer:
// the preload holds the answer until it comes on its own.
function unapplied() {
  const RECENT_MS = 5000
  const RECENT_MAX = 1024
  const RECENT_BYTES = 4 << 20
  let kept = []
  let bytes = 0
  const trim = (next, now) => {
    while (kept.length && (kept[0][0] < next || kept[0][2] < now - RECENT_MS || kept.length > RECENT_MAX || bytes > RECENT_BYTES)) {
      bytes -= kept.shift()[1].length
    }
  }
  return {
    sent(n, f, now) {
      kept.push([n, f, now])
      bytes += f.length
      trim(0, now)
    },
    from(next, now) {
      trim(next, now)
      return kept.map(([n, f]) => [n, f])
    },
    reset() {
      kept = []
      bytes = 0
    },
  }
}

// A frame crosses to the page in messages of at most PART bytes: Chromium
// hands a large IPC message over as a shared-memory file, and a renderer
// was seen holding one open file per large frame for good (400 000 of
// them after three days of 235 KB frames). `pieces`: a large frame's
// [offset, its own copy of the bytes] (a view would carry its whole buffer).
const PART = 48 * 1024
function pieces(f, max) {
  const out = []
  for (let at = 0; at < f.length; at += max) out.push([at, new Uint8Array(f.subarray(at, at + max))])
  return out
}

// A key's answer (`asks`) as it crosses: a frame over `max` goes as its
// length, and the page pulls its bytes piece by piece (`part`), each
// under `max`, before the answer returns. `slim` forgets what the answer
// before it left unpulled (a page that went away). An entry with no
// frame (`asks`: the default prevented) crosses as it is.
function pulled(max) {
  const big = new Map()
  return {
    slim(frames) {
      big.clear()
      return frames.map(([n, f]) => !f || f.length <= max ? [n, f] : (big.set(n, f), [n, f.length]))
    },
    part(n, at) {
      const f = big.get(n)
      if (!f) return new Uint8Array(0)
      if (at + max >= f.length) big.delete(n)
      return new Uint8Array(f.subarray(at, at + max))
    },
  }
}

// A frame over HUGE is said (`say`), then only one twice the largest
// said: that much drawn per change is slow however it is carried. A
// page's `first` is no change: its whole sheet and first screen, once.
function hugeFrames(say) {
  const HUGE = 256 * 1024
  let most = HUGE / 2
  return (f, first) => {
    if (first || f.length < most * 2) return
    most = f.length
    say(`a frame of ${Math.round(f.length / 1024)} KB went to the page (over ${HUGE / 1024} KB): the view draws that much for one change. Draw what is on screen (a window of a long list, aio::kit::VirtualList), keep large data out of the markup`)
  }
}

// Lines of text from the control socket (its encoding set), split at
// once only when a read ends one: a long line is never re-split per read.
function lines(onLine) {
  let pending = ''
  return (text) => {
    pending += text
    if (!text.includes('\n')) return
    const all = pending.split('\n')
    pending = all.pop()
    all.forEach(onLine)
  }
}

// The local file `aio://app/file/<path>` names (aio::ui::local_file_url;
// Windows: `/C:/a/b` is `C:/a/b`), resolved by `P` (node:path, or its
// win32 or posix), or null: only things an element draws (images and
// media: the page can show them but never read other files), and never a
// UNC or device path (`//host/share`, `\\?\`, `\\.\`): on Windows opening
// one connects to that host over SMB, handing it the user's NTLM hash.
function localFile(pathname, P) {
  let f
  try { f = decodeURIComponent(pathname.slice('/file'.length)) } catch { return null }
  if (/^[\\/]{2}/.test(f) || f.includes('\0')) return null
  // A path as `aio::ui::local_file_url` wrote it: absolute, no `..` step.
  if (/[\\/]\.\.?([\\/]|$)/.test(f)) return null
  const win = P.sep === '\\'
  const p = P.resolve(win && /^\/[A-Za-z]:/.test(f) ? f.slice(1) : f)
  if (win && !/^[A-Za-z]:\\/.test(p)) return null
  return /\.(png|jpe?g|gif|webp|avif|svg|bmp|ico|mp4|m4v|webm|ogv|ogg|oga|mp3|wav|m4a|flac|aac|opus)$/i.test(p) ? p : null
}

// Notification `n` held under `key` (a reused key's is the newest), the
// oldest let go past `max`: Windows may never say `close` for one moved to
// the Action Center, so a held one could stay for good. One let go keeps
// showing; only its click is lost.
const NOTES_HELD = 64
function hold(notes, key, n, max) {
  notes.delete(key)
  notes.set(key, n)
  for (const k of notes.keys()) {
    if (notes.size <= max) break
    notes.delete(k)
  }
}

// A line said again and again (an island that throws every frame) is
// said once, then counted: `(×n more)` after it within `ms`, or before the
// next other line. `fold(line)`: whether to say it now.
function folding(say, ms) {
  let last = '', again = 0, timer = null
  const flush = () => {
    clearTimeout(timer)
    timer = null
    if (again) say(`${last.split('\n')[0]} (×${again} more)`)
    again = 0
  }
  return (line) => {
    if (line !== last) return flush(), (last = line), true
    again++
    timer ??= setTimeout(flush, ms)
    return false
  }
}

// URL path `p` as a file under folder `root`, or null: never out of it.
function under(root, p, path) {
  try {
    const f = path.resolve(root, '.' + decodeURIComponent(p))
    return f.startsWith(root + path.sep) ? f : null
  } catch (_) {
    return null
  }
}

// The file URL path `p` names in a [dev] assets folder (`[[prefix, folder],
// …]`, the longest prefix first), or null; a dotfile never, as built in.
function devAsset(p, dirs, path) {
  const [prefix, root] = [...dirs].sort((a, b) => b[0].length - a[0].length).find(([x]) => p.startsWith(`${x.replace(/\/$/, '')}/`)) || []
  const f = root && under(root, p.slice(prefix.replace(/\/$/, '').length), path)
  return f && !f.slice(root.length).split(path.sep).some((s) => s.startsWith('.')) ? f : null
}
const isFile = (f) => fs.existsSync(f) && fs.statSync(f).isFile()
const DEV_ASSETS = JSON.parse(arg('dev-assets') || '[]')

// A page's console message as the log has it: one line, ended by where it
// came from; an error said with its stack (page.rs THROWN) has the message
// on that line and each frame on one of its own under it (12 at most),
// which names the places, so no `src=`.
function pageLines(word, e) {
  const one = (s) => s.replace(/\r?\n/g, '\\n')
  const text = String(e.message).slice(0, 8192)
  const at = text.startsWith('Uncaught ') ? text.search(/(\n\s+at [^\n]*)+\s*$/) : -1
  if (at > 0) {
    const frames = text.slice(at).trim().split(/\s*\n\s*/).map((f) => `    ${f}`)
    return [`${word} [page] ${one(text.slice(0, at))}`, ...frames.slice(0, 12)]
  }
  // file:line as written (an island's script is named: aio-island/…).
  const line = Number.isInteger(e.lineNumber) && e.lineNumber > 0 ? `:${e.lineNumber}` : ''
  const src = e.sourceId ? ` src=${String(e.sourceId).slice(0, 512).replace(/\s/g, '%20')}${line}` : ''
  return [`${word} [page] ${one(text)}${src}`]
}

// Chromium checks a language the OS doesn't (Linux: every one; Windows: one
// without a language pack; macOS checks all natively) with a dictionary it
// fetches in the browser process, past the page's policy and the app's
// [capabilities] network: only from where [app] spellcheck says (guest.rs
// spellcheck, checked against that list), else from no host (`data:,`);
// one already in the profile's Dictionaries folder still serves. `off`:
// no checking at all. A language left unchecked is said once, with the fix.
const unchecked = new Set()
// Every session fetches from where [app] spellcheck says (macOS checks
// natively, with no such call): guests and child windows make sessions of
// their own, and the default one is made before `whenReady`.
const dictionaryURL = (s) => {
  if (SHELL.dictionaries !== null && process.platform !== 'darwin') s.setSpellCheckerDictionaryDownloadURL(SHELL.dictionaries)
}
app.on('session-created', (s) => {
  dictionaryURL(s)
  if (!SHELL.spellcheck) s.setSpellCheckerEnabled(false)
  s.on('spellcheck-dictionary-download-failure', (_e, lang) => {
    // Off, Chromium still looks for one (from no host): nothing to say.
    if (!SHELL.spellcheck || unchecked.has(lang)) return
    unchecked.add(lang)
    const d = SHELL.dictionaries
    console.error(d === 'data:,'
      ? `INFO  [aio-shell] spellcheck: no ${lang} dictionary on this machine: ${lang} words go unchecked. To fetch one, set [app] spellcheck to the https:// folder of the app's own .bdic files (Electron's hunspell_dictionaries.zip), or to "google" with "*.gvt1.com" in [capabilities] network`
      : `WARN  [aio-shell] spellcheck: the ${lang} dictionary could not be fetched from ${d ?? "Google's CDN"}: ${lang} words go unchecked this run. Check the network${d ? ", and that the folder serves Electron's .bdic files under lower-case names" : ''}`)
  })
})

app.whenReady().then(() => {
  // One URL for every session (macOS checks natively, with no such call),
  // set before any session's first fetch.
  dictionaryURL(session.defaultSession)
  openSplash()
  // No menu (Electron's default carries DevTools and reload), except on
  // macOS: there the standard keys are menu items (no Edit menu, no Cmd+C
  // in a field). The smallest menu that makes them work, all system roles.
  Menu.setApplicationMenu(null)
  if (SHELL.menu && SHELL.menu.length) {
    // The app's native menu bar (Window { menu }): a click on an id item
    // tells the views WindowEvent::Menu(id).
    const template = SHELL.menu.map((group) => ({
      label: group.title,
      submenu: group.items.map((it) => {
        if (it.separator) return { type: 'separator' }
        if (it.role) return { role: it.role, ...(it.accelerator ? { accelerator: it.accelerator } : {}) }
        return {
          label: it.label,
          ...(it.accelerator ? { accelerator: it.accelerator } : {}),
          click: () => tell({ t: 'menu', id: it.id }),
        }
      }),
    }))
    Menu.setApplicationMenu(Menu.buildFromTemplate(template))
  } else if (process.platform === 'darwin') {
    const name = arg('title') || app.name
    Menu.setApplicationMenu(Menu.buildFromTemplate([
      { label: name, submenu: [
        { role: 'hide', label: `Hide ${name}` }, { role: 'hideOthers' }, { role: 'unhide' },
        { type: 'separator' }, { role: 'quit', label: `Quit ${name}` },
      ] },
      { role: 'editMenu' },
      { role: 'windowMenu', submenu: [{ role: 'minimize' }, { role: 'zoom' }, { role: 'close' }, { type: 'separator' }, { role: 'front' }] },
    ]))
  }
  // The page may ask for nothing (camera, location, its own notifications:
  // those come from the app, desktop.rs); only copying text and fullscreen.
  // More only when the app says (Window { permissions }: clipboard-read…).
  // A refusal is said once per kind and key (an origin, never a URL),
  // each kind 32 at most (guest.js refusal), naming what would allow it.
  const said = new Map()
  const say = (kind, key, line) => {
    const l = G.refusal(said, kind, key, line)
    if (l) console.error(`WARN  [aio-shell] ${l}`)
  }
  const ALLOWED = ['clipboard-sanitized-write', 'fullscreen', ...SHELL.allow]
  // Chromium checks these by itself on every load: not the page asking.
  const UNASKED = new Set(['media', 'web-app-installation', 'geolocation', 'background-sync', 'automatic-fullscreen'])
  // `types`: a camera or microphone ask's (G.lacks).
  const own = (p, asked, types) => {
    const lack = G.lacks(ALLOWED, p, types)
    if (lack && asked) say('permission', `app ${lack}`, G.denied(lack, '', 'app', SHELL.grantable))
    return !lack
  }
  session.defaultSession.setPermissionRequestHandler((_wc, p, cb, d) => cb(own(p, true, (d && d.mediaTypes) || [])))
  session.defaultSession.setPermissionCheckHandler((_wc, p, _o, d) => own(p, !UNASKED.has(p), d && d.mediaType ? [d.mediaType] : []))
  // The app's own downloads (aio::ui::save_file) ask where in the system's
  // Save dialog, titled as aio_shell::page::save's (not the blob's URL). A
  // contained run (AIORT_NO_OPEN) shows nothing on the person's screen: the
  // file lands in the app's data folder, downloads/ (--aio-downloads).
  session.defaultSession.on('will-download', (_e, item) => {
    if (!arg('no-open')) return item.setSaveDialogOptions({ title: 'Save as' })
    const to = arg('downloads') || app.getPath('downloads')
    fs.mkdirSync(to, { recursive: true })
    const file = path.join(to, path.basename(item.getFilename()))
    item.setSavePath(file)
    console.error(`INFO  [aio-shell] saved, not asked (AIORT_NO_OPEN, a contained run): ${file}`)
  })
  // Every other session is someone else's site (a <Browser>, a child
  // window): no permission (fullscreen when the app says; a child window's
  // own on its own origin, Child { permissions }), no device, no download
  // unless the app says.
  const grants = new Map()
  // Web { blocklist }: those hosts are refused to them, until set_blocking(false).
  let BLOCKED = G.blocklist(fs.readFileSync(path.join(dir, 'block.txt'), 'utf8'))
  let blocking = true
  // aio_shell::set_frame_script: run in the frames inside guests' pages.
  let frameScript = ''
  const guestOk = (p) => p === 'fullscreen' && SHELL.guestFullscreen
  // Web { asks }: what a page wants is asked of the app, by number, until it
  // answers (aio_shell::allow_guest, sign_in_guest) or the page is gone.
  const waiting = new Map()
  let asked = 0
  const askApp = (wc, what, answer) => {
    const id = ++asked
    const gone = () => { if (waiting.delete(id)) { answer(null); tell({ t: 'guest-gone', ask: id }) } }
    waiting.set(id, (a) => { wc.removeListener('destroyed', gone); wc.removeListener('did-navigate', gone); answer(a) })
    wc.once('destroyed', gone)
    wc.once('did-navigate', gone)
    tell({ t: 'guest-ask', ask: id, saved: wc.session.isPersistent(), ...what })
  }
  // What the app allowed, by session: `origin name`. Chromium checks it again.
  const allowed = new Map()
  const has = (ses, from, names) => { const a = allowed.get(ses); return !!a && names.length > 0 && names.every((n) => a.has(`${from} ${n}`)) }
  app.on('login', (e, wc, _d, auth, cb) => {
    if (!SHELL.asks || !wc || wc.session === session.defaultSession) return
    e.preventDefault()
    askApp(wc, { what: 'login', host: auth.isProxy ? auth.host : `${auth.host}:${auth.port}`, realm: auth.realm || '', proxy: !!auth.isProxy },
      (a) => a && typeof a.user === 'string' ? cb(a.user, String(a.password || '')) : cb())
  })
  const saving = new Map()
  const stopped = new Set()
  const taken = new Set()
  const guard = (ses) => {
    if (ses === session.defaultSession) return
    // A session in memory alone is a private one: what it visits is not logged.
    const shown = (from) => ses.isPersistent() ? from : 'a private page'
    ses.setPermissionRequestHandler((wc, p, cb, d) => {
      const url = G.origin((d && d.requestingUrl) || (wc && wc.getURL()) || '')
      // A frame with no address of its own (srcdoc) asks as the page it is part of.
      const from = url === 'null' ? G.origin(d.securityOrigin || '') : url
      const g = wc && grants.get(wc.id)
      const ok = guestOk(p) || G.childAllows(g, p, from, (d && d.mediaTypes) || [])
      const names = SHELL.asks && !g && !ok && wc && /^https?:/.test(from) ? G.asked(p, (d && d.mediaTypes) || []) : []
      if (names.length) {
        if (has(ses, from, names)) return cb(true)
        return askApp(wc, { what: 'permission', origin: from, names }, (a) => {
          const yes = !!(a && a.ok)
          if (yes) {
            if (!allowed.has(ses)) allowed.set(ses, new Set())
            for (const n of names) allowed.get(ses).add(`${from} ${n}`)
          }
          cb(yes)
        })
      }
      if (!ok) say('permission', `${p} ${shown(from)}`, G.denied(p, shown(from), g ? 'child' : 'guest', SHELL.grantable))
      cb(ok)
    })
    ses.setPermissionCheckHandler((wc, p, origin, d) => guestOk(p) || has(ses, G.origin(origin || ''), G.asked(p, d && d.mediaType ? [d.mediaType] : [])) || G.childAllows(wc && grants.get(wc.id), p, G.origin(origin || ''), d && d.mediaType ? [d.mediaType] : []))
    ses.setDevicePermissionHandler(() => false)
    ses.webRequest.onBeforeRequest((d, cb) => cb({ cancel: blocking && G.blocked(d.url, BLOCKED, d.resourceType === 'mainFrame') }))
    for (const ev of ['select-hid-device', 'select-usb-device']) ses.on(ev, (e, _d, cb) => { e.preventDefault(); cb() })
    ses.on('select-serial-port', (e, _p, _wc, cb) => { e.preventDefault(); cb('') })
    // Pages that saved a file nobody clicked for: one such at a time.
    const pushed = new WeakMap()
    ses.on('will-download', (e, item, wc) => {
      // Told as it goes (Web { asks }): saved at once, under a name not taken.
      if (SHELL.downloads && SHELL.asks) {
        if (wc && !item.hasUserGesture()) {
          if (Date.now() - (pushed.get(wc) || 0) < 10000) {
            e.preventDefault()
            const from = shown(G.origin(wc.getURL()))
            return say('download', from, `download CANCELLED from ${from}: a page may push one file in 10 seconds without a click`)
          }
          pushed.set(wc, Date.now())
        }
        const to = (arg('no-open') && arg('downloads')) || app.getPath('downloads')
        fs.mkdirSync(to, { recursive: true })
        const file = G.free(path.basename(item.getFilename()) || 'download', (n) => taken.has(path.join(to, n)) || fs.existsSync(path.join(to, n)))
        const at = path.join(to, file)
        taken.add(at)
        item.setSavePath(at)
        const id = ++asked
        saving.set(id, item)
        const told = (state) => tell({ t: 'guest-download', ask: id, saved: ses.isPersistent(), name: file, path: at, got: item.getReceivedBytes(), total: item.getTotalBytes(), state })
        let last = 0
        let tries = 0
        told('going')
        item.on('updated', (_e, state) => {
          // A broken connection is tried again, every 3 seconds for a minute.
          if (state === 'interrupted') {
            if (!item.canResume() || ++tries > 20) return item.cancel()
            told('stuck')
            return void setTimeout(() => { if (saving.has(id) && item.canResume()) item.resume() }, 3000)
          }
          const now = Date.now()
          if (now - last < 250) return
          last = now
          told('going')
        })
        item.once('done', (_e, state) => {
          saving.delete(id)
          taken.delete(at)
          told(state === 'completed' ? 'done' : state === 'cancelled' && stopped.delete(id) ? 'cancelled' : 'failed')
        })
        return
      }
      if (SHELL.downloads) return
      e.preventDefault()
      const from = shown(G.origin(item.getURL()))
      say('download', from, `download CANCELLED from ${from}: a page that is not the app's may not save files (Web { downloads: true } allows it)`)
    })
  }
  app.on('session-created', guard)
  // The page, and local images and media by absolute path (localFile).
  protocol.handle('aio', async (req) => {
    const u = new URL(req.url)
    if (u.host === 'app' && (u.pathname === '/' || u.pathname === '/index.html')) {
      return enet.fetch(pathToFileURL(path.join(dir, 'index.html')).toString())
    }
    if (u.host === 'app' && u.pathname.startsWith('/file/')) {
      const p = localFile(u.pathname, path)
      if (p) return enet.fetch(pathToFileURL(p).toString())
    }
    // `ax dev`'s [dev] assets, as they are on disk now, over the built-in ones.
    const live = u.host === 'app' && devAsset(u.pathname, DEV_ASSETS, path)
    if (live && isFile(live)) {
      const r = await enet.fetch(pathToFileURL(live).toString())
      const headers = new Headers(r.headers)
      headers.set('cache-control', 'no-store')
      return new Response(r.body, { status: r.status, headers })
    }
    // The app's built-in files ([build] assets), at their own paths.
    const own = u.host === 'app' && under(path.join(dir, 'assets'), u.pathname, path)
    if (own && isFile(own)) return enet.fetch(pathToFileURL(own).toString())
    // Anything else is the app's: its routes, its dirs, its blobs, path and
    // query as they are, streamed both ways. No socket: nothing is there.
    if (u.host === 'app' && HTTP_SOCK) {
      const headers = {}
      req.headers.forEach((v, k) => { headers[k] = v })
      const jar = await cookiesFor(u.pathname)
      if (jar) headers.cookie = headers.cookie ? `${headers.cookie}; ${jar}` : jar
      const body = req.method === 'GET' || req.method === 'HEAD' ? null : req.body
      const r = await socketFetch(u.pathname + u.search, req.method, headers, body)
      // Kept before the page has the answer: its next request carries them.
      const set = r.headers.getSetCookie()
      if (set.length) await keepCookies(set, u.pathname)
      return r
    }
    return new Response('', { status: 404 })
  })
  // The app's control line. Rust → here: verbs ("focus", "print", "quit"),
  // where to open the main window ({"t":"place"}), another app window
  // ({"t":"new-window"}), dialogs ({"t":"pick"}, {"t":"save"}), a
  // notification ({"t":"notify"}), an icon or the tray's tooltip; here →
  // Rust: the screens, the windows' bounds, what was picked, clicks and
  // opened-window answers. A line from a secondary window's views carries
  // its "win".
  const ctl = net.connect(arg('ctl'))
  const tell = (v) => { if (!ctl.destroyed) ctl.write(JSON.stringify(v) + '\n') }
  gpuTold = tell
  ctl.on('connect', () => tell({
    t: 'screens',
    screens: screen.getAllDisplays().map((d) => d.workArea),
    primary: screen.getPrimaryDisplay().workArea,
  }))
  let icon
  // App windows by the id their views know them by: 1 the main window, each
  // aio::ui::window::new_window after it the next. Each has its own BrowserWindow,
  // wire to the app's views, page numbering and keys.
  const wins = new Map()
  const byWc = new Map()
  let main = null
  let winSeq = 0

  function makeWindow(id, opts) {
    const W = {
      id,
      route: opts.route || '',
      title: opts.title || arg('title'),
      isMain: !!opts.main,
      w: null,
      wire: null,
      served: false,
      loaded: false,
      early: [],
      sent: 0,
      recent: unapplied(),
      first: true,
      keys: null,
      answers: null,
      held: false,
      zoom: 100,
      setZoom: () => {},
      windowKey: () => false,
      dbg: null,
      reload: () => {},
    }
    W.huge = hugeFrames((m) => console.error(`WARN  [vitals] ${m}`))
    W.toApp = (bytes) => {
      if (!W.wire || W.wire.destroyed) return
      const b = Buffer.from(bytes)
      const head = Buffer.alloc(4)
      head.writeUInt32BE(b.length)
      W.wire.write(Buffer.concat([head, b]))
    }
    W.keys = asks(W.toApp, (m) => console.error(`WARN  [vitals] ${m}`), () => performance.now())
    W.answers = pulled(PART)
    // A large frame in pieces (`pieces`), which the preload joins.
    W.toPage = (f) => {
      W.sent++
      W.huge(f, W.first)
      W.first = false
      if (W.keys.held([W.sent, f])) return
      if (f.length <= PART) W.w.webContents.send('aio:wire', f, W.sent)
      else for (const [at, part] of pieces(f, PART)) W.w.webContents.send('aio:part', W.sent, f.length, at, part)
      W.recent.sent(W.sent, f, performance.now())
    }
    // One connection to the app per window's page load: it starts with this
    // window's hello (views.rs's handshake), naming the window and its route.
    W.connect = () => {
      W.first = true
      const s = net.connect(arg('sock'))
      const hello = Buffer.from(`\0aio-window:${JSON.stringify({ id: W.id, route: W.route })}`, 'utf8')
      const head = Buffer.alloc(4)
      head.writeUInt32BE(hello.length)
      s.write(Buffer.concat([head, hello]))
      s.on('data', frames((f) => {
        if (s !== W.wire) return
        if (f[0] === 0 && f.length <= 2) return W.keys.answered(f[1] === 1)
        if (W.loaded && W.w && !W.w.isDestroyed() && !W.w.webContents.isCrashed()) W.toPage(f)
        else W.early.push(f)
      }))
      s.on('error', (e) => console.error(`ERROR [aio-shell] app socket: ${e.message}`))
      s.on('close', () => { if (s === W.wire && W.isMain) leave() })
      return s
    }
    return W
  }

  const winOf = (e) => byWc.get(e.sender.id)
  ipcMain.on('aio:wire', (e, bytes) => {
    const W = winOf(e)
    if (W) W.toApp(bytes)
  })
  // The keys the window's page waits on (`asks`).
  ipcMain.on('aio:ask', (e, bytes, next) => {
    const W = winOf(e)
    if (!W) return void (e.returnValue = [])
    W.keys.ask({ set returnValue(frames) { e.returnValue = W.answers.slim(frames) } }, bytes, W.recent.from(next, performance.now()))
  })
  ipcMain.on('aio:part', (e, n, at) => {
    const W = winOf(e)
    e.returnValue = W ? W.answers.part(n, at) : new Uint8Array(0)
  })
  // Each page on a connection of its own (`aio:page`, before any of its own
  // messages): one that starts after the connection served another gets a
  // new one, so the app renders it anew, however it came (a crash, a reload
  // key, DevTools' Page.reload). Its frames are numbered on from the last
  // one sent: one of the old page's still on its way to the new page is
  // older than its first, and dropped.
  ipcMain.on('aio:page', (e) => {
    const W = winOf(e)
    if (!W) return void (e.returnValue = 0)
    if (W.served) {
      W.keys.reset()
      W.loaded = false
      W.early = []
      W.recent.reset()
      const old = W.wire
      W.wire = W.connect()
      old.destroy()
    }
    W.served = true
    e.returnValue = W.sent
  })
  // The page's own window.close() (preload.js): the close path above.
  ipcMain.on('aio:close', (e) => {
    const W = winOf(e)
    if (W && W.w && !W.w.isDestroyed()) W.w.close()
  })
  // Files dropped onto a window's page from the desktop (preload.js), by
  // their paths, and the window they fell on.
  ipcMain.on('aio:drop', (e, paths, x, y) => {
    const W = winOf(e)
    if (W && W.w && Array.isArray(paths)) tell({ t: 'drop', win: W.id, paths: paths.filter((p) => typeof p === 'string' && p).slice(0, 4096), x: Number(x) || 0, y: Number(y) || 0 })
  })
  // A frameless window's buttons (Window { chrome }): the window's verbs.
  ipcMain.on('aio:win', (e, verb) => {
    const W = winOf(e)
    if (!W || !W.w || W.w.isDestroyed()) return
    if (verb === 'minimize') W.w.minimize()
    if (verb === 'maximize') W.w.isMaximized() ? W.w.unmaximize() : W.w.maximize()
  })
  // A <Browser>'s host keys (guest.js hostKeys), declared by the window's
  // page for a guest of its own, read once: each pressed in the guest, in
  // any of its frames, goes back to that page (keyDown only, and the guest
  // still gets it); an undeclared key never leaves this process.
  const keyed = new WeakSet()
  ipcMain.on('aio:keys', (e, id, keys) => {
    const W = winOf(e)
    if (!W || !W.w || W.w.isDestroyed()) return
    const w = W.w
    const g = webContents.fromId(id)
    if (!g || g.getType() !== 'webview' || g.hostWebContents !== w.webContents || keyed.has(g)) return
    const set = G.hostKeys(keys)
    if (!set) return console.error(`WARN  [aio-shell] <Browser> host keys IGNORED: ${JSON.stringify(keys).slice(0, 200)}: 1 to 16 KeyboardEvent.key names`)
    keyed.add(g)
    g.on('before-input-event', (_e, i) => {
      if (i.type !== 'keyDown' || !set.has(i.key) || w.isDestroyed()) return
      w.webContents.send('aio:key', id, { key: i.key, code: i.code, ctrl: !!i.control, shift: !!i.shift, alt: !!i.alt, meta: !!i.meta, repeat: !!i.isAutoRepeat })
    })
  })

  // Pop-ups from an app window's page, a guest or a child window (guest.js
  // popup): an http(s) link after real input, to the system browser; never
  // a window, but a guest's sized pop-up when the app says (`host`: the
  // window it is in; Web { popup_windows }). A script (an island's library)
  // can't open one by itself.
  function popups(wc, app, host) {
    const st = { input: 0, opened: 0 }
    wc.on('input-event', (_e, i) => {
      if (/^(mouseDown|mouseUp|rawKeyDown|keyDown|touchStart|touchEnd|gestureTap)$/.test(i.type)) st.input = Date.now()
    })
    wc.setWindowOpenHandler(({ url, disposition }) => {
      // `new-window`: window.open with a size, as sign-ins do.
      const window = !!host && SHELL.popupWindows && disposition === 'new-window'
      const r = (window ? G.popupWindow : G.popup)(url, Date.now(), st)
      const from = wc.session.isPersistent() ? G.origin(wc.getURL()) : 'a private page'
      if (window && !r.why) {
        st.opened = Date.now()
        return { action: 'allow', overrideBrowserWindowOptions: { parent: host, icon, webPreferences: { contextIsolation: true, nodeIntegration: false, sandbox: true } } }
      }
      if (r.why) say('pop-up', `${from} ${r.why.slice(0, 16)}`, `pop-up BLOCKED from ${from}: ${r.why}`)
      else if (host && SHELL.popupTabs) {
        st.opened = Date.now()
        host.webContents.send('aio:guest-popup', wc.id, r.open, disposition === 'background-tab')
      }
      else if (arg('no-open')) console.error(`INFO  [aio-shell] not opened (AIORT_NO_OPEN, a contained run): ${r.open}`)
      else {
        st.opened = Date.now()
        shell.openExternal(r.open).catch((e) => console.error(`WARN  [aio-shell] could not open ${G.origin(r.open)}: ${e.message}`))
      }
      return { action: 'deny' }
    })
    if (!app) wc.on('select-bluetooth-device', (e, _d, cb) => { e.preventDefault(); cb('') })
    if (host) wc.on('did-create-window', (c) => popupWindow(c))
  }

  // A guest's pop-up window: http(s) only, no window of its own, its title
  // led by the site it is on (it has no address bar to show it).
  function popupWindow(c) {
    const wc = c.webContents
    c.setMenuBarVisibility(false)
    popups(wc)
    const titled = () => c.setTitle(`${G.origin(wc.getURL())} - ${wc.getTitle()}`)
    c.on('page-title-updated', (e) => { e.preventDefault(); titled() })
    wc.on('did-navigate', titled)
    const nav = (e) => { if (G.guestSrc(e.url, [])) e.preventDefault() }
    wc.on('will-navigate', nav)
    wc.on('will-redirect', nav)
  }

  // A child window (aio_shell::open_window, Web { windows }): an http(s)
  // page in a window of its own, sandboxed (unless it asks and the app
  // allows), in a session of its own (never the app's), with a declared
  // preload or none, holding only the permissions it was opened with on
  // its own origin; where it may go is guest.js childNav. Answered
  // {"t":"opened"}, with the reason it was not.
  function child(m) {
    const answer = (r) => tell({ t: 'opened', id: m.id, ...r })
    if (!SHELL.windows) return answer({ error: 'child windows are off: set Window { web: Web { windows: true, .. } }' })
    const sandbox = m.sandbox !== false
    if (!sandbox && !SHELL.unsandboxedWindows) return answer({ error: 'an unsandboxed child window needs Window { web: Web { unsandboxed_windows: true, .. } }' })
    const part = m.partition || (sandbox ? 'persist:aio-child' : 'persist:aio-child-unsandboxed')
    if (session.fromPartition(part) === session.defaultSession) return answer({ error: `partition ${JSON.stringify(part)} is the app's own session` })
    const p = m.preload ? G.preload(G.PRELOAD + m.preload, SHELL.preloads) : null
    if (p && p.why) return answer({ error: `preload refused: ${p.why}` })
    try {
      const c = new BrowserWindow({
        width: m.width || 1100,
        height: m.height || 800,
        icon,
        webPreferences: { contextIsolation: true, nodeIntegration: false, sandbox, partition: part, preload: p ? path.join(dir, 'guest', ...p.name.split('/')) : undefined },
      })
      const wc = c.webContents
      if (!sandbox) console.error(`WARN  [aio-shell] the child window on ${G.origin(m.url)} opened WITHOUT Chromium's sandbox (Child { unsandboxed: true }): its preload runs with Node`)
      const id = wc.id
      if ((m.permissions || []).length) grants.set(id, { origin: G.origin(m.url), perms: m.permissions })
      wc.once('destroyed', () => grants.delete(id))
      popups(wc)
      const ok = new Set([G.origin(m.url), ...(m.origins || []).map(G.origin)])
      let landed = false
      wc.once('did-navigate', (_e, url) => { landed = true; ok.add(G.origin(url)) })
      const nav = (e) => {
        const why = G.childNav(e.url, m.origins, ok, landed)
        if (!why) return
        e.preventDefault()
        say('navigation', `${G.origin(m.url)} ${G.origin(e.url)}`, `navigation BLOCKED in the child window on ${G.origin(m.url)}: ${why}`)
      }
      wc.on('will-navigate', nav)
      wc.on('will-redirect', (e) => { if (e.isMainFrame) nav(e) })
      c.setMenuBarVisibility(false)
      c.loadURL(m.url).catch((e) => console.error(`WARN  [aio-shell] child window ${G.origin(m.url)}: ${e.message}`))
      answer({})
    } catch (e) {
      answer({ error: e.message })
    }
  }

  // A guest's session wiped (aio_shell::clear_partition, aio's
  // __aioShell.clearPartition: an app that locks drops what its guests
  // stored): storage, cache and HTTP auth. Never the app's own session,
  // by whatever spelling. Answered {"t":"done"}, with the reason it was not.
  function clearPartition(m) {
    const answer = (r) => tell({ t: 'done', id: m.id, ...r })
    const name = m.partition
    if (typeof name !== 'string' || !name) return answer({ error: "pass the partition's name (a <Browser>'s, or a child window's)" })
    const ses = session.fromPartition(name)
    if (ses === session.defaultSession) return answer({ error: `${JSON.stringify(name)} is the app's own session, not a partition: clearing it would sign the app itself out` })
    Promise.all([ses.clearStorageData(), ses.clearCache(), ses.clearAuthCache()]).then(() => answer({}), (e) => answer({ error: e.message }))
  }

  // aio_shell::set_blocking. Answered {"t":"done"}.
  function setBlocking(m) {
    blocking = !!m.on
    tell({ t: 'done', id: m.id })
  }

  // aio_shell::set_blocklist: other hosts from the next request on.
  function setBlocklist(m) {
    BLOCKED = G.blocklist(m.hosts)
    tell({ t: 'done', id: m.id })
  }
  function cancelDownload(id) {
    if (!saving.has(id)) return
    stopped.add(id)
    saving.get(id).cancel()
  }
  // aio_shell::forget_guest: that origin asks again, in every session.
  function forgetGuest(m) {
    for (const a of allowed.values()) for (const k of a) if (k.startsWith(`${m.origin} `)) a.delete(k)
    tell({ t: 'done', id: m.id })
  }
  // The app's answer to a guest's ask, and its stop of a download.
  function answerGuest(m) {
    const a = waiting.get(m.ask)
    waiting.delete(m.ask)
    if (a) a(m)
  }

  // aio_shell::set_color_scheme and set_frame_script. Answered {"t":"done"}.
  function setColorScheme(m) {
    nativeTheme.themeSource = m.dark === true ? 'dark' : m.dark === false ? 'light' : 'system'
    tell({ t: 'done', id: m.id })
  }
  function setFrameScript(m) {
    frameScript = String(m.code || '')
    tell({ t: 'done', id: m.id })
  }

  // An OS-wide shortcut (aio_shell::desktop::global_shortcut): a press is
  // told to the app ({"t":"shortcut"}) wherever the focus is. Answered
  // {"t":"done"}, with the reason it was not taken.
  function shortcut(m) {
    const answer = (r) => tell({ t: 'done', id: m.id, ...r })
    try {
      globalShortcut.unregister(m.keys)
      if (!m.on || globalShortcut.register(m.keys, () => tell({ t: 'shortcut', keys: m.keys }))) return answer({})
      answer({ error: `${m.keys}: the desktop keeps it (it or another app holds it${process.platform === 'linux' ? '; on Wayland, a desktop with no GlobalShortcuts portal' : ''})` })
    } catch (e) {
      answer({ error: `${m.keys}: ${e.message}` })
    }
  }

  // The window's DevTools protocol for `aio surface`, `trigger`, `shot`
  // and `eval` (inspect.rs): run in this process, no port opened. Attached
  // on the first call, let go when the last asker leaves ({"t":"cdp-end"}).
  function devtools(m, W) {
    const answer = (r) => tell({ t: 'cdp', id: m.id, ...r })
    if (!W || !W.w || W.w.isDestroyed()) return answer({ error: 'the window is not open' })
    const dbg = W.w.webContents.debugger
    W.dbg = dbg
    // Detached also by a crashed renderer: attached again.
    if (!dbg.isAttached()) {
      try {
        dbg.attach('1.3')
      } catch (e) {
        return answer({ error: `DevTools protocol: ${e.message}` })
      }
      dbg.removeAllListeners('message')
      dbg.on('message', (_e, method, params) => tell({ t: 'cdp-event', win: W.id, method, params }))
    }
    // A key sent this way (`ax trigger`) comes past 'before-input-event':
    // the window's own keys take it here, as they take a keyboard's.
    if (m.method === 'Input.dispatchKeyEvent' && W.windowKey(G.keyInput(m.params))) return answer({ result: {} })
    dbg.sendCommand(m.method, m.params).then((result) => answer({ result }), (e) => answer({ error: e.message }))
  }
  function undevtools(W) {
    if (!W) return
    const d = W.dbg
    W.dbg = null
    if (d && d.isAttached()) d.detach()
  }

  // The window to the front: restored, shown (also from the tray), focused.
  function forward(W = main) {
    if (!W || !W.w || W.w.isDestroyed()) return
    const w = W.w
    if (w.isMinimized()) w.restore()
    w.show()
    w.focus()
  }
  // The window's size or place from the app (aio::ui::window::set_size,
  // set_position, center): out of maximized or fullscreen first, then the
  // rect guest.js `bounds` gives, kept on its screen.
  function setBounds(W, m) {
    if (!W || !W.w || W.w.isDestroyed()) return
    const w = W.w
    if (w.isFullScreen()) w.setFullScreen(false)
    if (w.isMaximized()) w.unmaximize()
    const now = w.getBounds()
    w.setBounds(G.bounds(m, now, screen.getDisplayMatching(now).workArea, w.getMinimumSize()))
  }
  // The other screens covered (page::cover): on every display but the main
  // window's, a blank window, fullscreen and above all, that takes no focus
  // and can't be closed, until uncovered; a screen plugged in or taken away
  // meanwhile is covered anew. Told back as {"t":"covered","n"}.
  let covers = null
  function cover(on) {
    for (const c of covers || []) if (!c.isDestroyed()) c.destroy()
    covers = on ? [] : null
    if (on) {
      const [light, dark] = (arg('bg') || '#f3f5f9|#0d1016').split('|')
      const mine = main && main.w && !main.w.isDestroyed() ? screen.getDisplayMatching(main.w.getBounds()).id : screen.getPrimaryDisplay().id
      for (const d of screen.getAllDisplays().filter((d) => d.id !== mine)) {
        const c = new BrowserWindow({
          ...d.bounds, show: false, frame: false, closable: false, minimizable: false, movable: false,
          resizable: false, focusable: false, skipTaskbar: true, alwaysOnTop: true,
          backgroundColor: nativeTheme.shouldUseDarkColors ? dark : light,
          webPreferences: { contextIsolation: true, nodeIntegration: false, sandbox: true },
        })
        c.setAlwaysOnTop(true, 'screen-saver')
        c.showInactive()
        c.setFullScreen(true)
        covers.push(c)
      }
    }
    tell({ t: 'covered', n: covers ? covers.length : 0 })
  }
  for (const ev of ['display-added', 'display-removed']) screen.on(ev, () => { if (covers) cover(true) })
  // macOS: opening the running app again (its Dock icon, Finder, `open`)
  // only activates it; a window hidden to the tray or minimized comes back.
  app.on('activate', () => forward(main))

  // Notifications from the main process: no permission to ask, the app's
  // icon, and a click that works while the window is hidden. Each is held
  // until it is done (one nothing holds is collected, its click lost), the
  // last NOTES_HELD at most (hold); a tag replaces the one before it.
  const notes = new Map()
  let noteSeq = 0
  let unsupportedSaid = false
  function notify(m) {
    if (!Notification.isSupported()) {
      if (!unsupportedSaid) console.error(`WARN  [aio-shell] notify: this desktop shows no notifications; "${m.title}" was not shown`)
      unsupportedSaid = true
      return
    }
    const key = m.tag || `#${++noteSeq}`
    notes.get(key)?.close()
    const n = new Notification({ title: m.title, body: m.body, silent: !!m.silent, icon })
    hold(notes, key, n, NOTES_HELD)
    const done = () => { if (notes.get(key) === n) notes.delete(key) }
    n.on('click', () => {
      done()
      forward(main)
      tell({ t: 'clicked', route: m.route })
    })
    n.on('close', done)
    // Linux too: no notification service on the session bus is a failure without a reason.
    n.on('failed', (_e, why) => {
      done()
      console.error(`WARN  [aio-shell] notify: "${m.title}" was not shown: ${why || 'the desktop has no notification service'}`)
    })
    n.show()
  }

  // The tray (aio ui.tray): the app's items, then Show, Hide and Quit; a
  // click on the icon shows or hides the main window. An item runs in the
  // app ({"t":"tray","i":n}); one with a route brings the window forward first.
  let tray = null
  // Linux: a tray needs a host (a StatusNotifierWatcher on the session bus);
  // without one the icon never shows, so close-to-tray and --hidden minimize
  // instead of hiding. null: unknown (no dbus-send), hide.
  let host = null
  // The tooltip the app set, kept until there is a tray to show it.
  let tip = null
  function tooltip(text) {
    tip = text
    if (tray) tray.setToolTip(tip)
  }
  function openTray() {
    // Linux with no display (none set, or Chromium's headless ozone: `ax
    // build --smoke` without Xvfb): GTK aborts the whole runtime on a tray.
    if (process.platform === 'linux' && (app.commandLine.getSwitchValue('ozone-platform') === 'headless' || !process.env.DISPLAY && !process.env.WAYLAND_DISPLAY)) {
      return console.error('INFO  [aio-shell] tray: skipped, no display (headless)')
    }
    if (process.platform === 'linux') {
      require('node:child_process').execFile('dbus-send', ['--session', '--print-reply', '--dest=org.freedesktop.DBus',
        '/org/freedesktop/DBus', 'org.freedesktop.DBus.NameHasOwner', 'string:org.kde.StatusNotifierWatcher'],
      { timeout: 3000 }, (err, out) => {
        if (err && err.code === 'ENOENT') return
        host = !err && /boolean true/.test(String(out))
      })
    }
    // The tray first: closing hides the window only once there is one to bring it back.
    try {
      tray = new Tray(icon || nativeImage.createEmpty())
    } catch (e) {
      return console.error(`WARN  [aio-shell] tray: no system tray on this desktop: ${e.message}`)
    }
    if (TRAY.closeToTray && main && main.w) {
      let said = false
      main.w.on('close', (e) => {
        if (quitting || leaving) return
        e.preventDefault()
        if (host !== false) return main.w.hide()
        main.w.minimize()
        if (!said) console.error('WARN  [aio-shell] tray: this desktop has no tray (no org.kde.StatusNotifierWatcher), so the window was minimized, not hidden')
        said = true
      })
    }
    tray.setToolTip(tip ?? TRAY.tooltip)
    const items = TRAY.menu.map((it) => it === '-' ? { type: 'separator' } : {
      label: it.label,
      click: () => {
        if (it.show) forward(main)
        tell({ t: 'tray', i: it.i })
      },
    })
    if (items.length) items.push({ type: 'separator' })
    items.push({ label: 'Show', click: () => forward(main) })
    items.push({ label: 'Hide', click: () => { if (main && main.w && !main.w.isDestroyed()) main.w.hide() } })
    items.push({ label: 'Quit', click: () => app.quit() })
    tray.setContextMenu(Menu.buildFromTemplate(items))
    tray.on('click', () => {
      if (!main || !main.w || main.w.isDestroyed()) return
      if (main.w.isVisible()) main.w.hide()
      else forward(main)
    })
  }

  // appIcon: the app windows' or the tray's icon, one image or frames looped
  // here (a frame costs no message); none: the app's own again. Kept until
  // there is a window or a tray to show it.
  const looks = {}
  const timers = {}
  function setIcon(m) {
    looks[m.target] = m
    showIcon(m.target)
  }
  function showIcon(target) {
    const m = looks[target]
    const put = target === 'tray' ? (i) => tray && tray.setImage(i)
      : (i) => { for (const W of wins.values()) if (W.w && !W.w.isDestroyed()) W.w.setIcon(i) }
    clearInterval(timers[target])
    if (!m || (target === 'tray' ? !tray : !main)) return
    const frames = m.frames.map((u) => {
      const i = nativeImage.createFromDataURL(u)
      return i.getSize().width > 256 ? i.resize({ width: 256, quality: 'best' }) : i
    })
    if (!frames.length) return put(icon || nativeImage.createEmpty())
    let n = 0
    put(frames[0])
    if (frames.length > 1) timers[target] = setInterval(() => put(frames[++n % frames.length]), 1000 / m.fps)
  }

  // O3: the dialog belongs to the window, or to the app while no window is
  // open (yet); every outcome is answered. A failure is told as one, never
  // as a cancel (no paths).
  const owner = (W = main) => (W && W.w && !W.w.isDestroyed() ? [W.w] : main && main.w && !main.w.isDestroyed() ? [main.w] : [])
  function pick(m, W = main) {
    const answer = (r) => tell({ t: 'picked', id: m.id, ...r })
    const properties = [m.folder ? 'openDirectory' : 'openFile']
    if (m.many) properties.push('multiSelections')
    const o = { title: m.title, properties, filters: m.filters }
    if (m.start) o.defaultPath = m.start
    dialog.showOpenDialog(...owner(W), o).then(
      (r) => answer({ paths: r.canceled ? [] : r.filePaths }),
      (e) => answer({ error: e.message }),
    )
  }

  // pickSave: replacing a file is asked on every OS (Linux only when told),
  // so a path that comes back is one the user agreed to write.
  function save(m, W = main) {
    const answer = (r) => tell({ t: 'picked', id: m.id, ...r })
    const o = { title: m.title, properties: ['showOverwriteConfirmation', 'createDirectory'], filters: m.filters }
    if (m.path) o.defaultPath = m.path
    dialog.showSaveDialog(...owner(W), o).then(
      (r) => answer({ paths: r.canceled || !r.filePath ? [] : [r.filePath] }),
      (e) => answer({ error: e.message }),
    )
  }

  // One window's verbs from the app (aio::ui::window): the title bar's
  // close goes through close-to-tray and a held close, whoever asked.
  function applyVerb(W, l) {
    if (l === 'quit') return leave()
    if (!W || !W.w || W.w.isDestroyed()) return
    const w = W.w
    if (l === 'focus' || l === 'show') return forward(W)
    if (l === 'minimize') return w.minimize()
    if (l === 'maximize') return w.isMaximized() ? w.unmaximize() : w.maximize()
    if (l === 'close') return w.close()
    if (l === 'hide') return w.hide()
    if (l === 'fullscreen' || l === 'windowed') return w.setFullScreen(l === 'fullscreen')
    if (l === 'center') return setBounds(W, { center: true })
    // The window's close asks the app first (aio::ui::window::hold_close).
    if (l === 'hold-close' || l === 'free-close') { W.held = l === 'hold-close'; return }
    // CSS backgrounds and colours printed too (aio's printBackground).
    if (l === 'print') {
      w.webContents.print({ silent: false, printBackground: true }, (ok, why) => { if (!ok && why !== 'Print job canceled') console.error(`WARN  [aio-shell] print: ${why}`) })
    }
  }

  // Another app window (aio::ui::window::new_window): its own BrowserWindow
  // and views connection to the app socket, at its route; answered
  // {"t":"opened-window","id":n,"win":id}, with the reason it was not.
  function newWindow(m) {
    const answer = (r) => tell({ t: 'opened-window', id: m.id, ...r })
    try {
      const id = ++winSeq
      const W = makeWindow(id, {
        route: typeof m.route === 'string' ? m.route : '',
        title: typeof m.title === 'string' && m.title ? m.title : arg('title'),
      })
      wins.set(id, W)
      W.wire = W.connect()
      const dw = Number(m.width) > 0 ? Number(m.width) : 900
      const dh = Number(m.height) > 0 ? Number(m.height) : 700
      const near = main && main.w && !main.w.isDestroyed() ? main.w.getBounds() : null
      const d = near ? screen.getDisplayMatching(near).workArea : screen.getPrimaryDisplay().workArea
      const fit = (v, lo, span, n) => Math.max(lo, Math.min(v, lo + Math.max(0, span - n)))
      const x = fit(Math.round((near ? near.x + near.width / 2 : d.x + d.width / 2) - dw / 2), d.x, d.width, dw)
      const y = fit(Math.round((near ? near.y + near.height / 2 : d.y + d.height / 2) - dh / 2), d.y, d.height, dh)
      createWindow(W, { x, y, width: dw, height: dh, zoom: 100 })
      answer({ win: id })
    } catch (e) {
      answer({ error: e.message })
    }
  }

  function line(l) {
    if (l.startsWith('{')) {
      const m = JSON.parse(l)
      const W = m.win ? (wins.get(m.win) || null) : main
      if (m.t === 'place' && !main) return openMain(m)
      if (m.t === 'new-window') return newWindow(m)
      if (m.t === 'win-cmd') return applyVerb(W, m.cmd)
      if (m.t === 'pick') return pick(m, W)
      if (m.t === 'save') return save(m, W)
      if (m.t === 'notify') return notify(m)
      if (m.t === 'tooltip') return tooltip(m.text)
      if (m.t === 'icon') return setIcon(m)
      if (m.t === 'cdp') return devtools(m, W)
      if (m.t === 'cdp-end') return undevtools(W)
      if (m.t === 'child') return child(m)
      if (m.t === 'clear-partition') return clearPartition(m)
      if (m.t === 'blocking') return setBlocking(m)
      if (m.t === 'blocklist') return setBlocklist(m)
      if (m.t === 'guest-forget') return forgetGuest(m)
      if (m.t === 'guest-answer') return answerGuest(m)
      if (m.t === 'guest-cancel') return cancelDownload(m.ask)
      if (m.t === 'color-scheme') return setColorScheme(m)
      if (m.t === 'frame-script') return setFrameScript(m)
      if (m.t === 'shortcut') return shortcut(m)
      if (m.t === 'bounds') return setBounds(W, m)
      // The page's zoom from the app (aio::ui::window::set_zoom), as the keys set it.
      if (m.t === 'zoom' && W && W.w && !W.w.isDestroyed() && m.pct >= 25 && m.pct <= 500) W.setZoom(Math.round(m.pct))
      return
    }
    if (l === 'cover' || l === 'uncover') return cover(l === 'cover')
    if (main) return applyVerb(main, l)
    if (l === 'quit') return leave()
  }
  ctl.setEncoding('utf8')
  ctl.on('data', lines(line))
  ctl.on('error', (e) => console.error(`WARN  [aio-shell] control: ${e.message}`))
  // No answer (an old app, a broken line): open at the declared size anyway.
  setTimeout(() => { if (!main) openMain({}) }, 2000)

  function openMain(p) {
    if (main) return
    const W = makeWindow(1, { main: true })
    winSeq = 1
    wins.set(W.id, W)
    main = W
    W.wire = W.connect()
    createWindow(W, p)
  }

  function createWindow(W, p) {
    // the OS theme's background until the page paints (no white flash).
    const [light, dark] = (arg('bg') || '#f3f5f9|#0d1016').split('|')
    // the icon at most 256 px a side (Rust decides the size).
    if (arg('icon')) {
      const [iw, ih] = arg('icon-size').split('x').map(Number)
      icon = nativeImage.createFromPath(arg('icon'))
      if (iw && icon.getSize().width !== iw) icon = icon.resize({ width: iw, height: ih, quality: 'best' })
    }
    const w = new BrowserWindow({
      x: p.x, y: p.y,
      width: p.width || Number(arg('width')) || 1180,
      height: p.height || Number(arg('height')) || 800,
      title: W.title,
      icon,
      backgroundColor: nativeTheme.shouldUseDarkColors ? dark : light,
      show: false,
      frame: SHELL.frame,
      alwaysOnTop: SHELL.alwaysOnTop,
      minWidth: SHELL.minWidth || undefined,
      minHeight: SHELL.minHeight || undefined,
      webPreferences: { contextIsolation: true, nodeIntegration: false, sandbox: true, preload: path.join(dir, 'preload.js'), webviewTag: SHELL.browser, backgroundThrottling: SHELL.throttle },
    })
    W.w = w
    const wcId = w.webContents.id
    byWc.set(wcId, W)
    if (TRAY && W.isMain) openTray()
    // A close the app holds (hold_close) that would really close (not one
    // close-to-tray hid, not the app's own exit): nothing closes, the
    // app is asked ({"t":"close"}), and a quit under way is called off.
    w.on('close', (e) => {
      if (e.defaultPrevented || !W.held || leaving) return
      e.preventDefault()
      quitting = false
      tell({ t: 'close', win: W.id })
    })
    // In the person's sight or out of it (WindowEvent::Shown, Hidden).
    for (const [ev, state] of [['show', 'seen'], ['restore', 'seen'], ['hide', 'unseen'], ['minimize', 'unseen']]) {
      w.on(ev, () => tell({ t: 'window', win: W.id, state }))
    }
    for (const t of Object.keys(looks)) showIcon(t)
    // The normal rect (also while maximized or fullscreen) and the flags.
    let timer = null
    const report = () => {
      clearTimeout(timer)
      if (!w.isDestroyed()) tell({ t: 'bounds', win: W.id, normal: w.getNormalBounds(), maximized: w.isMaximized(), fullscreen: w.isFullScreen(), zoom: W.zoom })
    }
    // The page's zoom in percent (Ctrl with +, -, 0 or the wheel), saved
    // with the main window's place and put back on every load.
    W.zoom = SHELL.zoom && p.zoom >= 25 && p.zoom <= 500 ? p.zoom : 100
    W.setZoom = (pct) => {
      W.zoom = pct
      w.webContents.setZoomFactor(pct / 100)
      report()
    }
    const later = () => { clearTimeout(timer); timer = setTimeout(report, 400) }
    for (const ev of ['resize', 'move', 'maximize', 'unmaximize', 'enter-full-screen', 'leave-full-screen']) w.on(ev, later)
    w.on('close', report)
    W.reload = (clean) => {
      if (clean) w.webContents.reloadIgnoringCache()
      else w.webContents.reload()
    }
    // Closed: a secondary window leaves the others running; the main
    // window's close ends the app's run, a child window open or not.
    w.on('closed', () => {
      byWc.delete(wcId)
      wins.delete(W.id)
      if (W.wire && !W.wire.destroyed) W.wire.destroy()
      if (W.isMain && !leaving) leave()
    })
    // shown once painted, at most SHELL.showCapMs later (Window { show_cap_ms }); 0: at once.
    // Rust learns it is on screen: the OS's splash (presplash.rs) goes after its minimum.
    // Maximized here, not at creation: maximize() shows a hidden window,
    // and a window shown early would never tell Rust (the splash stayed up).
    let told = false
    const showNow = () => {
      if (w.isDestroyed() || told) return
      told = true
      // Fullscreen as maximized: once shown (Window { fullscreen }).
      // A start at login (--hidden): in the tray, no window until asked
      // for; with no tray to bring it back from, minimized.
      if (W.isMain && arg('hidden') === '1') {
        if (!tray || host === false) w.minimize()
        tell({ t: 'window', win: W.id, state: 'unseen' })
      } else {
        if (W.isMain && SHELL.fullscreen) w.setFullScreen(true)
        else if (W.isMain && p.maximized) w.maximize()
        w.show()
      }
      tell({ t: 'window', win: W.id, state: 'shown', normal: w.getNormalBounds() })
    }
    const show = () => W.isMain ? endSplash(showNow) : showNow()
    let painted = false
    w.once('ready-to-show', () => { painted = true; show() })
    if (!SHELL.showCapMs) show()
    else setTimeout(() => {
      if (!painted) console.error(`WARN  [aio-shell] the page did not paint within ${SHELL.showCapMs} ms: the window is shown anyway (Window { show_cap_ms })`)
      show()
    }, SHELL.showCapMs)
    w.webContents.on('did-finish-load', () => {
      W.loaded = true
      if (W.zoom !== 100) w.webContents.setZoomFactor(W.zoom / 100)
      for (const f of W.early.splice(0)) W.toPage(f)
      tell({ t: 'window', win: W.id, state: 'loaded' })
      // What draws the page, said once it is up (never in the start's way).
      if (!gpuSaid) {
        gpuSaid = true
        setTimeout(() => {
          const say = (i) => {
            console.error(`INFO  [gpu] ${G.gpuDraws(i)}`)
            tell({ t: 'window', state: 'draws', software: G.gpuSoft(i) })
          }
          // Drawn in software, the full report may never come.
          if (G.gpuUnused(app.getGPUFeatureStatus())) return say(null)
          app.getGPUInfo('complete').then(say, () => {})
        }, 2000)
      }
      if (W.isMain && arg('smoke') === '1' && !smoked) {
        smoked = true
        setTimeout(() => smoke(w).catch((e) => console.error(`ERROR [aio-shell] smoke: check REFUSED: ${e && e.stack || e}`.replace(/\n/g, '\\n'))), 1000)
      }
    })
    // a hang is told; a crashed renderer is told and reloaded on a new
    // connection, at most 3 times a minute (a crash loop closes the app).
    // A mouse's back key (Windows, Linux) is Back, as Android's button.
    w.on('app-command', (_e, cmd) => { if (cmd === 'browser-backward') tell({ t: 'back', win: W.id }) })
    // Not responding (Chromium says so once an input went unanswered for
    // 15 s): the person is asked (Wait, Reload, Quit) instead of facing a
    // dead window; Wait asks again HUNG_MS later, and a window that answers
    // again takes the question away. A contained run (AIORT_NO_OPEN) asks nothing.
    const HUNG_MS = 10000
    let hung = null
    let frozen = false
    let asking = null
    const askHung = () => {
      hung = null
      if (asking || !frozen || w.isDestroyed() || arg('no-open')) return
      asking = new AbortController()
      const name = W.title || 'The app'
      dialog.showMessageBox(w, {
        type: 'warning', buttons: ['Wait', 'Reload', 'Quit'], defaultId: 0, cancelId: 0, title: name,
        message: `${name} is not responding.`,
        detail: 'Wait for it, reload its window (the app keeps running; what was typed and not saved may be lost), or quit.',
        signal: asking.signal,
      }).then(({ response }) => {
        asking = null
        if (w.isDestroyed()) return
        // Quit: a stuck page never answers a close, so its window just goes
        // ('closed' ends the run).
        if (response === 2) return frozen ? w.destroy() : leave()
        // Reload: the stuck page is ended, and the crash path loads a new one.
        if (response === 1 && frozen) return w.webContents.forcefullyCrashRenderer()
        if (frozen) hung = setTimeout(askHung, HUNG_MS)
      }, (e) => {
        asking = null
        console.error(`WARN  [aio-shell] the not-responding dialog did not open: ${e.message}`)
      })
    }
    w.on('unresponsive', () => {
      frozen = true
      if (!hung) askHung()
      tell({ t: 'window', win: W.id, state: 'unresponsive' })
    })
    w.on('responsive', () => {
      frozen = false
      clearTimeout(hung)
      hung = null
      if (asking) asking.abort()
      tell({ t: 'window', win: W.id, state: 'responsive' })
    })
    const crashes = []
    w.webContents.on('render-process-gone', (_e, d) => {
      if (d.reason === 'clean-exit') return
      const now = Date.now()
      while (crashes.length && now - crashes[0] > 60000) crashes.shift()
      crashes.push(now)
      const again = crashes.length <= 3
      tell({ t: 'window', win: W.id, state: 'gone', reason: d.reason, reloading: again })
      if (!again) {
        if (!W.isMain) return w.destroy()
        dialog.showErrorBox(W.title, 'The window keeps crashing (4 times in a minute), so the app closes. A problem report was saved.')
        return app.exit(1)
      }
      W.reload(false)
    })
    // The window's own keys (guest.js shortcut).
    const dev = arg('dev') === '1'
    W.windowKey = (i) => {
      const k = G.shortcut(i, SHELL.keys, dev, SHELL.devtools || arg('devtools') === '1', SHELL.zoom)
      if (!k) return false
      if (k.startsWith('zoom-')) W.setZoom(G.zoom(W.zoom, k === 'zoom-in' ? 1 : k === 'zoom-out' ? -1 : 0))
      if (k === 'reload') W.reload(true)
      if (k === 'print') applyVerb(W, 'print')
      if (k === 'devtools') w.webContents.toggleDevTools()
      if (k === 'clear') w.webContents.session.clearCache().then(() => w.webContents.session.clearStorageData()).then(() => W.reload(true))
      return true
    }
    w.webContents.on('before-input-event', (e, i) => { if (W.windowKey(i)) e.preventDefault() })
    // Ctrl with the wheel zooms too (Chromium asks; the shell decides).
    w.webContents.on('zoom-changed', (_e, dir) => { if (SHELL.zoom) W.setZoom(G.zoom(W.zoom, dir === 'in' ? 1 : -1)) })
    // The default right-click menu (guest.js contextMenu), unless the app
    // has none (Window { no_context_menu }) or the page took the click
    // (its own contextmenu handler, data-aio-prevent="contextmenu").
    w.webContents.on('context-menu', (_e, p) => {
      if (!SHELL.contextMenu) return
      const wc = w.webContents
      const items = G.contextMenu(p).map((it) => it === '-' ? { type: 'separator' }
        : it.replace ? { label: it.label, click: () => wc.replaceMisspelling(it.replace) }
          : it.learn ? { label: it.label, click: () => wc.session.addWordToSpellCheckerDictionary(it.learn) } : it)
      if (items.length) Menu.buildFromTemplate(items).popup({ window: w })
    })
    // What a guest may show (guest.js guestSrc): why not, said, or null.
    const refusedSrc = (url) => {
      const why = G.guestSrc(url, SHELL.schemes)
      if (why) say('guest-src', why, `<Browser> load REFUSED: ${why}`)
      return why
    }
    // A <Browser>'s guest, before it exists: it never gets Node, a weaker
    // sandbox or the app's own session (it serves aio://app: a page there
    // could read the app); a preload only one the app declared (Web {
    // preloads }), by the name the page gives it.
    w.webContents.on('will-attach-webview', (_e, wp, params) => {
      Object.assign(wp, { nodeIntegration: false, nodeIntegrationInSubFrames: false, contextIsolation: true, webSecurity: true, sandbox: true })
      delete wp.preloadURL
      const part = wp.partition || params.partition
      if (!part || session.fromPartition(part) === session.defaultSession) {
        wp.partition = 'persist:aio-webview'
        say('session', 'guest', `a <Browser> with no partition (or the app's own) gets the session "persist:aio-webview": in the app's session a page could read what it serves on aio://`)
      }
      const want = String(params.preload || wp.preload || '')
      const p = G.preload(want, SHELL.preloads)
      delete wp.preload
      delete params.preload
      if (p && p.name) wp.preload = path.join(dir, 'guest', ...p.name.split('/'))
      if (p && p.why) {
        console.error(`WARN  [aio-shell] <Browser> preload REFUSED: ${p.why}. The guest loads with no preload; declare it in Window { web: Web { preloads: &[(name, include_str!(..))], .. } }`)
        // The page hears it too (aio's `aio:guest-preload-refused`): GuestEvent::PreloadRefused.
        w.webContents.send('aio:guest-refused', { preload: want.startsWith(G.PRELOAD) ? want.slice(G.PRELOAD.length) : want, reason: p.why })
      }
      Object.assign(params, { nodeintegration: false, nodeintegrationinsubframes: false, disablewebsecurity: false })
      // Its first page, as every later one: none when refused.
      if (params.src && refusedSrc(params.src)) params.src = ''
    })
    w.webContents.on('did-attach-webview', (_e, guest) => {
      popups(guest, false, w)
      // Every later load is a loadURL (the src attribute, the page's and
      // aio::kit::Guest's); its page's own navigations are will-navigate.
      // A refused one does nothing, said once (a rejection here is a stack
      // in the log at every try, past refusal's cap).
      const load = guest.loadURL
      guest.loadURL = (url, o) => refusedSrc(url) ? Promise.resolve() : load.call(guest, url, o)
      guest.on('will-navigate', (e) => { if (refusedSrc(e.url)) e.preventDefault() })
      guest.on('did-frame-finish-load', (_e, isMainFrame, processId, routingId) => {
        const frame = !isMainFrame && frameScript && webFrameMain.fromId(processId, routingId)
        // Gone again already, or the script threw there: nothing to do.
        if (frame) frame.executeJavaScript(frameScript).catch(() => {})
      })
    })
    // A contained run (AIORT_NO_OPEN) leaves the person's browser alone.
    popups(w.webContents, true)
    // The page goes nowhere else; its own location.reload() (a navigation
    // to where it is) reloads it, as the reload key does.
    w.webContents.on('will-navigate', (e) => { if (e.url !== w.webContents.getURL()) e.preventDefault() })
    w.webContents.on('did-fail-load', (_e, code, desc, url) => console.error(`ERROR [aio-shell] load failed ${code} ${desc} ${url}`))
    w.webContents.on('preload-error', (_e, p, err) => console.error(`ERROR [aio-shell] preload ${p} failed: ${err && err.stack || err}`.replace(/\n/g, '\\n')))
    // The page's console goes to the app's log at its own level (log and
    // info as INFO; debug in a dev build only), with the file it came from:
    // 8 KB each, at most 100 a second (one line says how many were
    // dropped). The log tells the runtime's own errors from the app's by
    // both (aio::log::runtime_noise).
    let second = 0
    let count = 0
    const fold = folding((l) => console.error(l), 5000)
    w.webContents.on('console-message', (e) => {
      if (e.level === 'debug' && !dev) return
      const now = Math.floor(Date.now() / 1000)
      if (now !== second) {
        if (count > 100) console.error(`WARN  [page] ${count - 100} more messages dropped (over 100 a second)`)
        second = now
        count = 0
      }
      const word = { error: 'ERROR', warning: 'WARN ', debug: 'DEBUG' }[e.level] || 'INFO '
      const said = pageLines(word, e).join('\n')
      if (!fold(said) || ++count > 100) return
      console.error(said)
    })
    // A load cut short (a crashed renderer reloaded meanwhile) is said, not thrown.
    w.loadURL('aio://app/').catch((e) => console.error(`ERROR [aio-shell] the page did not load: ${e.message}`))
  }
})
app.on('window-all-closed', () => app.quit())

// `ax build --smoke` (--aio-smoke=1), a second after the page loaded: every
// file the page names or loaded and every built-in asset answers 200, and
// every declared guest preload attaches in a guest's sandbox. Each failure
// is a REFUSED line; one line says what passed.
let smoked = false
let gpuSaid = false
async function smoke(w) {
  const named = await w.webContents.executeJavaScript(`[
    ...performance.getEntriesByType('resource').map((e) => e.name),
    ...[...document.querySelectorAll('[src], link[href]')].map((e) => e.src || e.href),
  ]`).catch(() => [])
  const assets = []
  const walk = (d, rel) => {
    for (const e of fs.readdirSync(d, { withFileTypes: true })) {
      if (e.isDirectory()) walk(path.join(d, e.name), `${rel}/${e.name}`)
      else assets.push(`aio://app${encodeURI(`${rel}/${e.name}`)}`)
    }
  }
  try { walk(path.join(dir, 'assets'), '') } catch (_) {}
  const bare = (u) => { try { const x = new URL(u); x.hash = ''; return x.toString() } catch (_) { return '' } }
  const urls = [...new Set(['aio://app/', ...named.map(bare).filter((u) => u.startsWith('aio://app/')), ...assets])]
  let ok = 0
  for (const u of urls) {
    const r = await w.webContents.session.fetch(u).catch((e) => ({ status: String(e) }))
    if (r.status === 200) ok++
    else console.error(`ERROR [aio-shell] smoke: asset REFUSED: ${u} answers ${r.status}`)
  }
  let attached = 0
  for (const name of SHELL.preloads) {
    const why = await attaches(path.join(dir, 'guest', ...name.split('/')))
    if (why) console.error(`ERROR [aio-shell] smoke: guest preload REFUSED: ${name}: ${why}`)
    else attached++
  }
  console.error(`INFO  [aio-shell] smoke: ${ok} of ${urls.length} asset URLs answer 200, ${attached} of ${SHELL.preloads.length} guest preloads attach`)
}

// Why the preload `file` does not attach to a sandboxed guest, or null.
function attaches(file) {
  if (!fs.existsSync(file)) return Promise.resolve('it is not in the package')
  return new Promise((done) => {
    const g = new BrowserWindow({ show: false, webPreferences: { sandbox: true, contextIsolation: true, nodeIntegration: false, partition: 'aio-smoke-guest', preload: file } })
    let failed = null
    const end = (why) => { if (!g.isDestroyed()) g.destroy(); done(why) }
    const cap = setTimeout(() => end('the guest did not load within 10 s'), 10000)
    g.webContents.on('preload-error', (_e, _p, err) => { failed = String(err && err.message || err) })
    g.webContents.once('did-finish-load', () => setTimeout(() => { clearTimeout(cap); end(failed) }, 300))
    g.loadURL('data:text/html,<p>smoke</p>')
  })
}
