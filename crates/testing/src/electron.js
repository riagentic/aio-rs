// The UI tests' browser (`aio::testing`): the pinned Electron runtime with
// no window on screen. Each TestUi is a hidden window showing the
// test page at aio://app/ (as the app's window does) in a session of its
// own, driven through its debugger (the DevTools protocol). Lines of JSON:
// `{id, open: {width, height}}`, `{id, page, method, params}`,
// `{id, ping}` (is it there?), `{id, shot}` (a PNG, base64: a hidden window draws for no DevTools
// screenshot) and `{id, close}` in on stdin; `{id, result}` or `{id, error}`, and the
// page's warnings and errors `{page, console}`, its refused requests
// `{page, refused}` and the ones a test answers `{page, paused}`, out on stdout. Stdin's end
// quits, and the folder this runs from goes with it. Kept warm
// (`AIO_TEST_SERVE`: a socket in a folder only its user may enter, or a
// named pipe whose DACL the first test makes its user's alone): the
// same lines with each test process that connects, its pages closed when
// it goes, and it quits after `AIO_TEST_IDLE` seconds with none.
const { app, BrowserWindow, protocol, session } = require('electron')
const fs = require('fs')
const net = require('net')
const path = require('path')

app.setPath('userData', path.join(__dirname, 'data'))
// macOS: no Dock icon, no menu bar, never brought to the front.
if (process.platform === 'darwin') app.setActivationPolicy('accessory')
protocol.registerSchemesAsPrivileged([{ scheme: 'aio', privileges: { standard: true, secure: true } }])
const PAGE = fs.readFileSync(path.join(__dirname, 'page.html'))
const SERVE = process.env.AIO_TEST_SERVE
// The socket it made there: another browser's may take its place.
let bound
// Each page with the output of the test that opened it.
const windows = new Map()
let next = 0

// The real network is refused (aio testUI): only this machine, and the
// hosts a test allowed (`Mount::network`; `*`: any). The app's page never
// needs it; a picture or a font from the internet would make a test flaky.
const LOCAL = /^(localhost|127(\.\d+){3}|\[::1\])$/
const reaches = (url, hosts) => {
  const u = new URL(url)
  return !/^(https?|wss?):$/.test(u.protocol) || LOCAL.test(u.hostname) || hosts.includes('*') || hosts.includes(u.hostname)
}

async function open({ width, height, network = [] }, out, mine) {
  const id = ++next
  // In memory and per page: one test's storage never reaches another's.
  const s = session.fromPartition(`aio-test-${id}`)
  // No spellcheck: each session would fetch its dictionary from the
  // internet, and one landing while a test types hung the page.
  s.setSpellCheckerLanguages([])
  s.webRequest.onBeforeRequest((d, cb) => {
    if (reaches(d.url, network)) return cb({})
    out({ page: id, refused: d.url })
    cb({ cancel: true })
  })
  s.protocol.handle('aio', (req) => {
    const u = new URL(req.url)
    if (u.host === 'app' && u.pathname === '/') return new Response(PAGE, { headers: { 'content-type': 'text/html' } })
    return new Response('', { status: 404 })
  })
  // Never shown, yet drawing at full speed (the flags it starts with): an
  // offscreen window copies every frame, which 30 tests at once make crawl.
  const w = new BrowserWindow({ show: false, width, height, webPreferences: { session: s, backgroundThrottling: false, spellcheck: false } })
  const wc = w.webContents
  // As the app's window: the page never navigates away and opens no window.
  wc.setWindowOpenHandler(() => ({ action: 'deny' }))
  wc.on('will-navigate', (e) => e.preventDefault())
  wc.on('console-message', (e) => {
    if (e.level === 'error' || e.level === 'warning') out({ page: id, console: `${e.level}: ${e.message}` })
    // An exception nothing caught (a throw, a rejection): the test's, with where.
    if (e.level === 'error' && e.message.startsWith('Uncaught')) out({ page: id, threw: e.sourceId ? `${e.message} (${e.sourceId}:${e.lineNumber})` : e.message })
  })
  wc.debugger.attach('1.3')
  // A request a test answers (`Mount::fetch`, through `Fetch.enable`): to the test.
  wc.debugger.on('message', (_e, method, params) => {
    if (method === 'Fetch.requestPaused') out({ page: id, paused: params })
  })
  windows.set(id, w)
  mine.add(id)
  await w.loadURL('aio://app/')
  return { page: id }
}

function handle(m, out, mine) {
  if (m.ping) return Promise.resolve({})
  if (m.open) return open(m.open, out, mine)
  const w = windows.get(m.page ?? m.shot ?? m.close)
  if (!w) return Promise.reject(new Error(`no page ${m.page ?? m.shot ?? m.close}`))
  if (m.shot) return w.webContents.capturePage(undefined, { stayHidden: true }).then((i) => ({ png: i.toPNG().toString('base64') }))
  if (m.close) {
    windows.delete(m.close)
    mine.delete(m.close)
    w.destroy()
    return Promise.resolve({})
  }
  return w.webContents.debugger.sendCommand(m.method, m.params || {})
}

// One test's lines: read from `input`, answered with `write`; when it
// ends its pages close and `gone` runs.
function attach(input, write, gone) {
  const out = (m) => write(JSON.stringify(m) + '\n')
  const mine = new Set()
  let buf = ''
  input.setEncoding('utf8')
  input.on('data', (d) => {
    buf += d
    for (let i; (i = buf.indexOf('\n')) >= 0; buf = buf.slice(i + 1)) {
      const m = JSON.parse(buf.slice(0, i))
      handle(m, out, mine).then((result) => out({ id: m.id, result }), (e) => out({ id: m.id, error: String((e && e.message) || e) }))
    }
  })
  input.on('error', () => {})
  input.on('close', () => {
    for (const id of mine) windows.get(id)?.destroy()
    for (const id of mine) windows.delete(id)
    gone()
  })
  out({ ready: true })
}

app.whenReady().then(() => {
  if (SERVE) {
    let live = 0
    let idle
    // When it was last used, for a later run to tell a stuck one (`electron.rs`).
    const used = () => fs.utimes(path.join(__dirname, 'pid'), new Date(), new Date(), () => {})
    const quiet = () => {
      used()
      idle = setTimeout(() => app.quit(), Number(process.env.AIO_TEST_IDLE || 300) * 1000)
    }
    const server = net.createServer((c) => {
      clearTimeout(idle)
      used()
      live++
      attach(c, (s) => c.writable && c.write(s), () => --live || quiet())
    })
    server.on('error', () => app.quit())
    server.listen(SERVE, () => {
      if (process.platform !== 'win32') bound = fs.statSync(SERVE).ino
      quiet()
    })
    return
  }
  // fd 0 as a socket, not `process.stdin`: on Windows that is an empty
  // stream in Electron (it ends at once), the pipe behind it is not.
  const input = new net.Socket({ fd: 0, readable: true, writable: false })
  attach(input, (s) => process.stdout.write(s), () => app.quit())
})
app.on('window-all-closed', () => {})
// On Windows the runtime's own files are still open here: the next
// browser takes the folder away (`electron.rs`).
process.on('exit', () => {
  try {
    if (bound && fs.statSync(SERVE, { throwIfNoEntry: false })?.ino === bound) fs.rmSync(SERVE, { force: true })
    fs.rmSync(__dirname, { recursive: true, force: true })
  } catch {}
})
