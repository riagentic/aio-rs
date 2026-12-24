// The page's only way out: bytes to and from the app, and the host keys of
// its <Browser>s (main.js checks the sender and the guest).
const { contextBridge, ipcRenderer, webUtils } = require('electron')

let onFrame = null
const early = []
// The app's frames in the order main.js numbered them: a key's answer
// (`ask`) overtakes the frames still on their way, which wait for it.
// A new page, said before anything else of it (main.js: its own
// connection): its first frame is the one after those sent before it.
let next = ipcRenderer.sendSync('aio:page') + 1
const held = new Map()
const take = (n, f) => {
  if (n < next) return
  held.set(n, f)
  for (let g; (g = held.get(next)) !== undefined; next++) held.delete(next), onFrame ? onFrame(g) : early.push(g)
}
ipcRenderer.on('aio:wire', (_e, f, n) => take(n, f))
// A large frame comes in pieces (main.js `pieces`, in order): whole once
// its last one is here. `joined(take)` takes a piece.
function joined(take) {
  const parts = new Map()
  return (n, len, at, bytes) => {
    let p = parts.get(n)
    if (!p) parts.set(n, (p = { buf: new Uint8Array(len), left: len }))
    p.buf.set(bytes, at)
    if ((p.left -= bytes.length) > 0) return
    parts.delete(n)
    take(n, p.buf)
  }
}
const piece = joined(take)
ipcRenderer.on('aio:part', (_e, n, len, at, bytes) => piece(n, len, at, bytes))
// A large frame of a key's answer (main.js `pulled`: its length in place
// of its bytes), pulled piece by piece.
const whole = (n, len) => {
  const buf = new Uint8Array(len)
  for (let at = 0; at < len;) {
    const part = ipcRenderer.sendSync('aio:part', n, at)
    if (!part.length) return null
    buf.set(part, at)
    at += part.length
  }
  return buf
}

contextBridge.exposeInMainWorld('__aioWire', {
  send: (bytes) => ipcRenderer.send('aio:wire', bytes),
  // An event whose answer the page waits for (main.js `aio:ask`): its
  // frames, and those sent before it not yet here, are applied before
  // this returns. True: a handler prevented the event's default.
  ask: (bytes) => {
    let prevented = false
    for (const [n, f] of ipcRenderer.sendSync('aio:ask', bytes, next)) {
      if (n < 0) {
        prevented = true
        continue
      }
      const g = typeof f === 'number' ? whole(n, f) : f
      if (g) take(n, g)
    }
    return prevented
  },
  listen: (f) => {
    onFrame = f
    early.splice(0).forEach(f)
  },
})

let onKey = null
ipcRenderer.on('aio:key', (_e, id, k) => onKey && onKey(id, k))
// A <Browser>'s preload the shell refused ({ preload, reason }).
let onRefused = null
ipcRenderer.on('aio:guest-refused', (_e, d) => onRefused && onRefused(d))

// A guest's new window the app shows itself (Web { popup_tabs }).
let onPopup = null
ipcRenderer.on('aio:guest-popup', (_e, id, url, background) => onPopup && onPopup(id, url, background))

contextBridge.exposeInMainWorld('__aioGuest', {
  keys: (id, keys) => ipcRenderer.send('aio:keys', id, keys),
  onKey: (f) => { onKey = f },
  onRefused: (f) => { onRefused = f },
  onPopup: (f) => { onPopup = f },
})

// Files dragged in from the desktop may be dropped anywhere on the page,
// and the app hears their paths (WindowEvent::Dropped): the page itself
// sees a dropped file's bytes and name, never where it is. The page's own
// drop handlers still run.
const files = (e) => !!e.dataTransfer && [...e.dataTransfer.types].includes('Files')
window.addEventListener('dragover', (e) => { if (files(e)) e.preventDefault() }, true)
window.addEventListener('drop', (e) => {
  if (!files(e)) return
  e.preventDefault()
  const paths = [...e.dataTransfer.files].map((f) => webUtils.getPathForFile(f)).filter(Boolean)
  if (paths.length) ipcRenderer.send('aio:drop', paths, e.clientX, e.clientY)
}, true)

// The page's own window.close() closes through the window, as its title
// bar's button and aio_shell::page::close() do: left to Chromium the page
// is destroyed first and the window's 'close' never fires (close-to-tray
// and the saved bounds with it; aio measured it on Electron 44).
contextBridge.exposeInMainWorld('__aioClose', () => ipcRenderer.send('aio:close'))
// The window's buttons, for a title bar the page draws (Window { chrome }).
contextBridge.exposeInMainWorld('__aioWindow', {
  minimize: () => ipcRenderer.send('aio:win', 'minimize'),
  maximize: () => ipcRenderer.send('aio:win', 'maximize'),
  close: () => ipcRenderer.send('aio:close'),
})
try {
  contextBridge.executeInMainWorld({ func: () => { window.close = () => window.__aioClose() } })
} catch (e) {
  console.error(`WARN  [aio-shell] window.close() is not routed through the window: ${(e && e.message) || e}`)
}
