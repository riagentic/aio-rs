// air's side in the page: applies the app's DOM edits (a binary frame per
// flush, `air::dom`) and sends events back (`air::Raw::encode`). Nodes the
// app names are kept by id; a template is built once with the DOM's own
// calls and cloned per use (cloneNode keeps its empty text holes), its
// roots in a fragment until placed. A view is a range of siblings, first
// to last. Listeners per event type on the document (AIR
// `_ensureDelegation`): in the bubble phase, and in the capture phase for
// an event that doesn't bubble (`focus`, a media element's `loadeddata`),
// told by the event itself, so no list can miss one. An event goes to the
// app with every node on its path that listens for it, innermost first
// (the target alone if it doesn't bubble): the app's handlers bubble it.
(() => {
  const nodes = new Map([[0, document.getElementById('main')]])
  const tpls = new Map()
  const evals = new Map()
  const dec = new TextDecoder(), enc = new TextEncoder()
  // `onresize` and `onvisible` of an element: observed, told as an event of
  // its own (the box, or 1/0 for in view, in its client point).
  const tell = (n, type, x, y) => {
    const e = new Event(type)
    Object.defineProperties(e, { clientX: { value: x }, clientY: { value: y } })
    n.dispatchEvent(e)
  }
  let resizes, visibles
  const observe = (n, name) => {
    if (name === 'resize') {
      resizes ||= new ResizeObserver((es) => { for (const r of es) { const b = r.borderBoxSize && r.borderBoxSize[0]; tell(r.target, 'resize', b ? b.inlineSize : r.contentRect.width, b ? b.blockSize : r.contentRect.height) } })
      resizes.observe(n)
    } else if (name === 'visible') {
      visibles ||= new IntersectionObserver((es) => { for (const r of es) tell(r.target, 'visible', r.isIntersecting ? 1 : 0, 0) })
      visibles.observe(n)
    }
  }
  const SVG = 'http://www.w3.org/2000/svg'
  const delegated = new Set()
  // Typing is never undone: a field keeps the values it sent until the
  // app's value matches one again; an older echo is skipped (aio::page TYPING).
  const sent = new WeakMap()
  document.addEventListener('input', (e) => {
    const t = e.target
    if (typeof t.value !== 'string') return
    if (!sent.has(t)) sent.set(t, [])
    const past = sent.get(t)
    past.push(t.value)
    // A field the app never writes holds what it typed for good: keep the
    // newest few echoes to skip (an older one after a pipeline of frames),
    // not every keystroke of a long text.
    if (past.length > 64) past.shift()
  }, true)

  const frame = (parts) => {
    let n = 0
    for (const [k, v] of parts) n += k === 's' ? 4 + v.length : k === 'f' ? 8 : k === 'u32' ? 4 : k === 'u16' ? 2 : 1
    const b = new Uint8Array(n), d = new DataView(b.buffer)
    let p = 0
    for (const [k, v] of parts) {
      if (k === 's') d.setUint32(p, v.length, true), b.set(v, p + 4), (p += 4 + v.length)
      else if (k === 'f') d.setFloat64(p, v, true), (p += 8)
      else if (k === 'u32') d.setUint32(p, v >>> 0, true), (p += 4)
      else if (k === 'u16') d.setUint16(p, v, true), (p += 2)
      else b[p++] = v
    }
    return b
  }
  const s = (v) => ['s', enc.encode(v == null ? '' : String(v))]
  const f = (v) => ['f', +v || 0]

  // The target takes typing (air::Raw::field; aio::kit's claims say the same).
  const field = (t) => t instanceof HTMLInputElement ? !/^(checkbox|radio|button|submit|reset|range|color|file|image)$/.test(t.type)
    : t instanceof Element && (t.matches('textarea, select') || t.isContentEditable)
  // The key presses the focused control (air::Raw::presses).
  const CONTROL = 'button, a[href], summary, input[type=checkbox], input[type=radio], input[type=button], input[type=submit], ' +
    'input[type=reset], input[type=image], [role=button], [role=switch], [role=checkbox], [role=menuitem], [role=tab], [role=link]'
  const presses = (t, k) => (k === ' ' || k === 'Enter') && t instanceof Element && t.matches(CONTROL)
  const send = (ids, e, t) => {
    const form = e.type === 'submit' && t instanceof HTMLFormElement ? [...new FormData(t)] : []
    const sc = t instanceof Element ? t : document.scrollingElement || {}
    // A key is asked (air::ASKED) where the wire can wait for its answer:
    // its edits are in before the frame is drawn. A wire whose views run
    // in the page (`sync`: a web build) is asked every event. An answer
    // of `true`: a handler prevented the event's default.
    const wire = window.__aioWire
    const ask = (e.type === 'keydown' || wire.sync) && !reading && wire.ask
    const parts = [['u8', ask ? 3 : 1], ['u16', ids.length], ...ids.map(f), s(e.type), s(e.key), s(e.code), ['u8', e.location || 0]]
    const flags = !!e.shiftKey | (!!e.ctrlKey << 1) | (!!e.altKey << 2) | (!!e.metaKey << 3) | (!!e.repeat << 4) |
      (!!e.isComposing << 5) | ((t.checked === true) << 6) | (!!e.isPrimary << 7) | (field(t) << 8) | (presses(t, e.key) << 9)
    parts.push(['u16', flags], ['u8', typeof e.button === 'number' ? e.button : 255], ['u16', e.buttons || 0])
    for (const v of [e.clientX, e.clientY, e.pageX, e.pageY, e.offsetX, e.offsetY, e.screenX, e.screenY, e.deltaX, e.deltaY, e.deltaZ]) parts.push(f(v))
    parts.push(['u8', e.deltaMode || 0], s(e.dataTransfer ? e.dataTransfer.getData('text/plain') : typeof t.value === 'string' ? t.value : ''))
    for (const v of [sc.scrollTop, sc.scrollLeft, sc.scrollWidth, sc.scrollHeight, sc.clientWidth, sc.clientHeight]) parts.push(f(v))
    parts.push(['u32', e.pointerId || 0], s(e.pointerType), ['u16', form.length])
    for (const [k, v] of form) parts.push(s(k), s(typeof v === 'string' ? v : v.name))
    // The picked files, read here (a view can't reach the page's `File`s):
    // a file input's on its `input`/`change`, a form's on `submit`.
    const picked = e.type === 'submit' ? form.filter(([, v]) => typeof v !== 'string' && v.name)
      : (e.type === 'input' || e.type === 'change') && t instanceof HTMLInputElement && t.type === 'file' && t.files ? [...t.files].map((v) => ['', v]) : []
    const out = () => window.__aioWire.send(frame(parts))
    if (!picked.length && !reading) {
      parts.push(['u16', 0])
      if (!ask) return out()
      if (wire.ask(frame(parts)) === true) e.preventDefault()
      return
    }
    // Reading is async: the events after it wait, so the views get them in order.
    reading++
    queue = queue.then(async () => {
      const got = []
      for (const [k, v] of picked) try { got.push([k, v, new Uint8Array(await v.arrayBuffer())]) } catch {}
      parts.push(['u16', got.length])
      for (const [k, v, b] of got) parts.push(s(k), s(v.name), s(v.type), f(v.lastModified), ['s', b])
      out()
    }).catch(() => {}).finally(() => reading--)
  }
  let reading = 0, queue = Promise.resolve()
  // How many events wait for their files (a test waits for none).
  window.__airReading = () => reading
  // An event's target, but a key pressed with nothing focused (on <body>)
  // the app root's: app-wide keys hear it, no second event in the page.
  const at = (e) => (e.target === document.body && e.type.startsWith('key') && nodes.get(0).querySelector(':scope > :not(style)')) || e.target
  window.__airAt = at
  // `__airRoute(e, t)`: `e` to the app as if `t` were its target (aio::kit's claims).
  const handle = (e, t = at(e)) => {
    const ids = []
    // AIR's SPA defaults: a handled submit never navigates, nor a link
    // handled by itself or what is in it (not a box around it that hears
    // clicks); a handled right click opens the view's menu, not the window's
    // too (in a web build, whose views run in the page, the handler says).
    const link = e.type === 'click' && t.closest && t.closest('a[href]')
    let own = false
    const path = t === e.target ? e.composedPath() : []
    if (!path.length) for (let n = t; n; n = n.parentNode) path.push(n)
    for (const n of path) {
      if (n === document || n === window) break
      if (n.__airOn && n.__airOn.has(e.type)) ids.push(n.__airId), (own ||= !!link && link.contains(n))
      if (!e.bubbles && n === t) break
    }
    if (!ids.length) return
    if (e.type === 'submit' || own || (e.type === 'contextmenu' && !window.__aioWire.sync)) e.preventDefault()
    send(ids, e, t)
  }
  window.__airRoute = handle
  const unbubbled = (e) => e.bubbles || handle(e)
  // aio.sendBytes's: an ArrayBuffer's or a typed array's bytes, as they are.
  const bytes = (b) => {
    if (b instanceof ArrayBuffer) return new Uint8Array(b)
    if (ArrayBuffer.isView(b)) return new Uint8Array(b.buffer, b.byteOffset, b.byteLength)
    throw new TypeError('aio.sendBytes takes an ArrayBuffer or a typed array')
  }
  const reply = (id, kind, v) => window.__aioWire.send(frame([['u8', 2], ['f', id], ['u8', kind], s(v)]))
  let execs = 0
  const run = (id, js) => {
    const inbox = [], waiting = []
    const aio = {
      send: (v) => reply(id, 0, JSON.stringify(v === undefined ? null : v)),
      // Bytes as they are (PCM, a file): no JSON, no base64 (Eval::recv_bytes).
      sendBytes: (b) => window.__aioWire.send(frame([['u8', 2], ['f', id], ['u8', 3], ['s', bytes(b)]])),
      recv: () => new Promise((r) => (inbox.length ? r(inbox.shift()) : waiting.push(r))),
      node: (n) => nodes.get(n),
    }
    // An `exec` (id 0) has no answer: a slot of its own, so the several of
    // one batch (their scripts load later, one by one) each find theirs.
    const slot = id || `x${++execs}`
    if (id) evals.set(id, { aio, put: (v) => (waiting.length ? waiting.shift()(v) : inbox.push(v)) })
    window.__airEval = window.__airEval || new Map()
    window.__airEval.set(slot, [aio, (ok, v) => {
      window.__airEval.delete(slot)
      // One whose view ended (EVAL_END) is answered to no one. Its route
      // stays: what Rust sends reaches its listeners until EVAL_END.
      if (id && !evals.has(id)) return
      ok ? reply(id, 1, JSON.stringify(v === undefined ? null : v)) : reply(id, 2, String((v && v.message) || v))
    }])
    // A script of the page's own making where the page's policy allows no eval (aio::page RUN);
    // `js` starts on its first line, so its lines are the script's (an island's stacks).
    // Its slot is needed until it starts, and gone as its first line takes it:
    // a script that never settles keeps no map entry (so does one whose view
    // ended, whose load still finds its slot).
    const key = JSON.stringify(slot)
    const code = `(() => { const e = window.__airEval.get(${key}); window.__airEval.delete(${key}); if (!e) return; const [aio, done] = e; (async () => {${js}\n})().then((v) => done(true, v), (e) => done(false, e)); })();`
    if (window.__aioRun) return window.__aioRun(code)
    const u = URL.createObjectURL(new Blob([code], { type: 'text/javascript' })), el = document.createElement('script')
    // A script that doesn't parse never runs its first line: its slot goes too.
    el.onerror = () => (URL.revokeObjectURL(u), el.remove(), window.__airEval.delete(slot))
    el.onload = () => (URL.revokeObjectURL(u), el.remove())
    // In the order asked: a script the page adds runs as soon as it is loaded, unless it is not `async`.
    el.async = false, el.src = u
    document.head.appendChild(el)
  }
  const forget = (n) => {
    if (n.__airId !== undefined) nodes.delete(n.__airId)
    if (n.__airOn) resizes?.unobserve(n), visibles?.unobserve(n)
    for (let c = n.firstChild; c; c = c.nextSibling) forget(c)
  }
  // The siblings of a view, first to last.
  const span = (first, last) => {
    const a = []
    for (let n = first; n; n = n.nextSibling) {
      a.push(n)
      if (n === last) break
    }
    return a
  }
  // A property the view set: hydration hands it to the page's node.
  const own = (n, k) => (n.__airProps ||= new Set()).add(k)
  const prop = (n, k, v) => {
    if (!(k in n)) return n.setAttribute(k, v)
    own(n, k)
    // What the view holds, for a dev build's control-drift check (aio::ui::audit).
    if (k === 'value') n.__airValue = v
    const past = k === 'value' ? sent.get(n) : undefined
    if (past) {
      if (v === n.value) return void sent.delete(n)
      if (past.includes(v)) return
      sent.delete(n)
    }
    n[k] = v
  }

  // A page the server painted (`air::ssr`, `data-aio-painted` on #main):
  // the first frame is built apart, then its nodes' ids, listeners and
  // values go to the page's own nodes, which stay (no flash; scroll, focus
  // and typed text kept, what was typed told to the views). A node of
  // another kind takes the built one in its place; an attribute or a text
  // that differs is written.
  let painted = nodes.get(0).hasAttribute('data-aio-painted')
  // The page's children of `p` as air built them: `<!--a-->` marks a text
  // node HTML would have merged or dropped (`air::ssr::TEXT_MARK`).
  const built = (p) => {
    const out = []
    for (let c = p.firstChild; c; c = c.nextSibling) {
      if (c.nodeType !== 8 || c.data !== 'a') { out.push(c); continue }
      const t = c.nextSibling && c.nextSibling.nodeType === 3 ? c.nextSibling : document.createTextNode('')
      c.replaceWith(t)
      out.push((c = t))
    }
    return out
  }
  const alike = (v, r) => v.nodeType === r.nodeType && (v.nodeType !== 1 || (v.namespaceURI === r.namespaceURI && v.tagName === r.tagName))
  const adopt = (v, r, told) => {
    told.n++
    v.__airReal = r
    if (v.__airId !== undefined) (r.__airId = v.__airId), nodes.set(v.__airId, r)
    if (v.__airOn) {
      r.__airOn = v.__airOn
      resizes?.unobserve(v), visibles?.unobserve(v)
      for (const k of v.__airOn) observe(r, k)
    }
    if (v.nodeType !== 1) return void (r.nodeValue !== v.nodeValue && (r.nodeValue = v.nodeValue))
    const typed = 'defaultValue' in r && r.value !== r.defaultValue
    const ticked = (r.type === 'checkbox' || r.type === 'radio') && r.checked !== r.defaultChecked
    for (const a of [...r.attributes]) if (!v.hasAttribute(a.name)) r.removeAttribute(a.name)
    for (const a of v.attributes) if (r.getAttribute(a.name) !== a.value) r.setAttribute(a.name, a.value)
    if (typed) told.push([r, 'input'])
    else if ('value' in v && r.value !== v.value) r.value = v.value
    if (ticked) told.push([r, 'change'])
    else if ('checked' in v && r.checked !== v.checked) r.checked = v.checked
    for (const k of v.__airProps || []) if (!['value', 'checked', 'innerHTML'].includes(k) && r[k] !== v[k]) r[k] = v[k]
    if (r.tagName !== 'TEXTAREA' || v.childNodes.length) kids(v, r, told)
  }
  const kids = (v, r, told) => {
    const vs = [...v.childNodes], rs = built(r)
    vs.forEach((c, i) => {
      if (rs[i] && alike(c, rs[i])) adopt(c, rs[i], told)
      else (rs[i] ? rs[i].replaceWith(c) : r.appendChild(c)), told.missed++
    })
    for (const c of rs.slice(vs.length)) c.remove(), told.missed++
  }

  // A component drawn again with new props (MORPH): its new nodes' ids,
  // listeners, attributes and what the view set go to the page's nodes
  // where they are alike, which stay (focus, scroll, a field's selection
  // and what was typed where the view sets no value); a node of another
  // kind takes the new one's place.
  const retake = (v, r) => {
    if (r.__airId !== undefined && r.__airId !== v.__airId) nodes.delete(r.__airId)
    if (v.__airId === undefined) delete r.__airId
    else (r.__airId = v.__airId), nodes.set(v.__airId, r)
    v.__airReal = r
    if (r.__airOn) resizes?.unobserve(r), visibles?.unobserve(r)
    if (v.__airOn) {
      resizes?.unobserve(v), visibles?.unobserve(v)
      r.__airOn = v.__airOn
      for (const k of v.__airOn) observe(r, k)
    } else delete r.__airOn
    if (v.nodeType !== 1) return void (r.nodeValue !== v.nodeValue && (r.nodeValue = v.nodeValue))
    for (const a of [...r.attributes]) if (!v.hasAttribute(a.name)) r.removeAttribute(a.name)
    for (const a of v.attributes) if (r.getAttribute(a.name) !== a.value) r.setAttribute(a.name, a.value)
    const set = v.__airProps
    if (set) for (const k of set) if (k !== 'innerHTML' && r[k] !== v[k]) prop(r, k, v[k])
    r.__airProps = set
    if (set && set.has('innerHTML')) return void (r.innerHTML !== v.innerHTML && (r.innerHTML = v.innerHTML))
    if (r.tagName === 'TEXTAREA' && !v.childNodes.length) return
    const was = [...r.childNodes]
    // An island's box: what its script put after the view's own nodes
    // (its canvas, its <webview>) is the script's, and stays.
    if (r.hasAttribute('data-aio-island')) while (was.length && was[was.length - 1].__airId === undefined) was.pop()
    retakeAll(r, [...v.childNodes], was, was.length ? null : r.firstChild)
  }
  // `now` in the place of the page's `was`, pair by pair.
  const retakeAll = (parent, now, was, before = null) => {
    const end = was.length ? was[was.length - 1].nextSibling : before
    now.forEach((v, i) => {
      const r = was[i]
      if (r && alike(v, r)) retake(v, r)
      else if (r) forget(r), r.replaceWith(v)
      else parent.insertBefore(v, end)
    })
    for (const r of was.slice(now.length)) forget(r), r.remove()
  }

  const apply = (fr) => {
    const t0 = performance.now()
    const main = painted && nodes.get(0)
    if (main) (painted = false), nodes.set(0, document.createElement('div'))
    const b = fr instanceof Uint8Array ? fr : new Uint8Array(fr)
    const v = new DataView(b.buffer, b.byteOffset, b.byteLength)
    let p = 0
    const u8 = () => b[p++]
    const u16 = () => ((p += 2), v.getUint16(p - 2, true))
    const u32 = () => ((p += 4), v.getUint32(p - 4, true))
    // A node id: LEB128 (`air::dom`), exact to 2^53 as a long session's grow.
    const nid = () => {
      let id = 0, m = 1, c
      do (c = b[p++]), (id += (c & 127) * m), (m *= 128); while (c > 127)
      return id
    }
    const str = () => {
      const n = u32()
      return (p += n), n ? dec.decode(b.subarray(p - n, p)) : ''
    }
    const node = () => {
      const id = nid(), n = nodes.get(id)
      if (!n) throw new Error('air: no node ' + id)
      return n
    }
    const range = () => span(node(), node())
    // Elements whose animation changed: their box, measured below.
    const moving = new Set()
    const animating = (e, was) => e.style.animation !== was && e.style.animationName && moving.add(e)
    // `style:<property>`: a CSS property (rsx!'s style attributes), else an
    // attribute. A `style` string keeps the properties it doesn't set:
    // `position: "fixed", style: "inset: 0"` is both.
    const attr = (n, k, v) => {
      if (k.startsWith('style:')) return n.style.setProperty(k.slice(6), v)
      if (k !== 'style') return n.setAttribute(k, v)
      const s = n.style, had = [...s].map((p) => [p, s.getPropertyValue(p), s.getPropertyPriority(p)])
      n.setAttribute(k, v)
      for (const [p, x, pr] of had) if (!s.getPropertyValue(p)) s.setProperty(p, x, pr)
    }
    const build = (marks, path, svg) => {
      const k = u8()
      let n, mark = path.length === 1
      if (k === 1 || k === 5) {
        const tag = str(), inSvg = svg || k === 5 || tag === 'svg'
        n = inSvg ? document.createElementNS(SVG, tag) : document.createElement(tag)
        for (let a = u8(); a > 0; a--) attr(n, str(), str())
        const children = u16()
        if (u8()) mark = true
        if (mark) marks.push(path.slice())
        // Inside a foreignObject is HTML again.
        const under = inSvg && tag !== 'foreignObject'
        for (let i = 0; i < children; i++) path.push(i), n.appendChild(build(marks, path, under)), path.pop()
        return n
      }
      if (k === 2) n = document.createTextNode(str())
      else if (k === 3) (n = document.createTextNode('')), (mark = true)
      else (n = document.createComment('')), (mark = true)
      if (mark) marks.push(path.slice())
      return n
    }
    while (p < b.length) {
      switch (u8()) {
        case 1: {
          const id = u32(), roots = u32()
          u32()
          const t = { roots: [], marks: [] }
          for (let r = 0; r < roots; r++) t.roots.push(build(t.marks, [r], false))
          tpls.set(id, t)
          break
        }
        case 2: {
          const t = tpls.get(u32()), base = nid(), frag = document.createDocumentFragment()
          const cl = t.roots.map((r) => frag.appendChild(r.cloneNode(true)))
          for (let j = 0; j < t.marks.length; j++) {
            const path = t.marks[j]
            let n = cl[path[0]]
            for (let k = 1; k < path.length; k++) n = n.childNodes[path[k]]
            n.__airId = base + j
            nodes.set(base + j, n)
          }
          break
        }
        case 3: node().nodeValue = str(); break
        case 4: { const n = node(), was = n.style?.animation; attr(n, str(), str()); if (n.style) animating(n, was); break }
        case 5: { const n = node(), k = str(); k.startsWith('style:') ? n.style.removeProperty(k.slice(6)) : n.removeAttribute(k); break }
        case 6: { const n = node(); prop(n, str(), str()); break }
        case 7: {
          const n = node(), k = str(), on = u8() !== 0
          if (k === 'checked') n.__airChecked = on
          if (k in n) own(n, k), (n[k] = on)
          else on ? n.setAttribute(k, '') : n.removeAttribute(k)
          break
        }
        case 8: {
          const n = node(), name = str()
          ;(n.__airOn ||= new Set()).add(name)
          observe(n, name)
          if (!delegated.has(name)) {
            delegated.add(name)
            document.addEventListener(name, handle)
            document.addEventListener(name, unbubbled, true)
          }
          break
        }
        case 9: {
          const at = node(), list = range()
          if (list.length === 1) at.parentNode.insertBefore(list[0], at)
          else {
            const frag = document.createDocumentFragment()
            frag.append(...list)
            at.parentNode.insertBefore(frag, at)
          }
          break
        }
        case 10: { const parent = node(); parent.append(...range()); break }
        case 11: for (const n of range()) forget(n), n.remove(); break
        case 12: { const id = nid(), n = document.createTextNode(str()); n.__airId = id; nodes.set(id, n); break }
        case 13: { const frag = document.createDocumentFragment(); frag.append(...range()); break }
        case 14: { const id = nid(); run(id, str()); break }
        case 15: {
          const id = nid(), m = str(), e = evals.get(id)
          // A value the app sent that is no JSON: the eval hears nothing,
          // the rest of the frame still applies.
          if (e) try { e.put(JSON.parse(m)) } catch (err) { console.warn('[air] an eval was sent text that is not JSON', err) }
          break
        }
        case 16: {
          const list = range(), k = str(), v = str(), e = list.find((n) => n.nodeType === 1)
          if (e) {
            const was = e.style.animation
            e.style.setProperty(k, v)
            animating(e, was)
          }
          break
        }
        case 17: { const was = range(), now = range(); retakeAll(was[0].parentNode, now, was); break }
        // A script whose view ended runs on (one just asked for still runs:
        // a view's cleanup asks the page for its last work so), but what it
        // sends goes nowhere.
        case 18: { const id = nid(), e = evals.get(id); if (e) (e.aio.send = e.aio.sendBytes = () => {}), evals.delete(id); break }
        // Bytes for a script (Eval::send_bytes): a copy of its own, the frame's buffer goes.
        case 19: { const id = nid(), n = u32(), e = evals.get(id); p += n; if (e) e.put(b.slice(p - n, p)); break }
        default: throw new Error('air: unknown edit at ' + (p - 1))
      }
    }
    if (main) {
      const told = Object.assign([], { n: 0, missed: 0 })
      kids(nodes.get(0), main, told)
      nodes.set(0, main)
      main.removeAttribute('data-aio-painted')
      for (const [n, e] of told) n.dispatchEvent(new Event(e, { bubbles: true }))
      // What hydration kept and what it put in place (`air::ssr`).
      window.__airHydrated = { kept: told.n, replaced: told.missed }
      if (told.missed) console.warn('[air] ' + told.missed + ' nodes of the server paint differed from the view and were replaced')
    }
    // A motion measures the page's node that took the built one's place.
    for (const e of [...moving]) if (e.__airReal) moving.delete(e), moving.add(e.__airReal)
    // A motion may measure what it moves (aio's TransitionFn got the node):
    // `--aio-w` and `--aio-h`, the element's box without the animation, set
    // before its first frame, all of them in one layout.
    if (moving.size) {
      const els = [...moving].filter((e) => e.isConnected), held = els.map((e) => e.style.animation)
      for (const e of els) e.style.animation = 'none'
      const box = els.map((e) => (e.offsetWidth === undefined ? e.getBoundingClientRect() : { width: e.offsetWidth, height: e.offsetHeight }))
      els.forEach((e, i) => {
        e.style.animation = held[i]
        e.style.setProperty('--aio-w', box[i].width + 'px')
        e.style.setProperty('--aio-h', box[i].height + 'px')
      })
    }
    if (window.__aioPainted) window.__aioPainted(t0)
  }
  window.__airApply = apply
  // A named node, for the page's readers (a component's first and last node).
  window.__airNode = (id) => nodes.get(id)
  window.__aioWire.listen(apply)
})()
