// Magic Scraper uses a browser-scoped Fetch gate. Blood 0.1.1 implements
// Fetch per page, with interception IDs local to each page. Relay over the
// two private Playwright pipes so a request must pass both owners in order.
'use strict'
const { spawn } = require('node:child_process')
const { Socket } = require('node:net')

const blood = spawn(process.argv[2], [
  'serve', '--cdp', '--remote-debugging-pipe', '--no-startup-window',
  ...(process.argv.includes('--site-per-process') ? ['--site-per-process'] : [])
], { stdio: ['ignore', 'ignore', 'inherit', 'pipe', 'pipe'] })
const input = new Socket({ fd: 3, readable: true, writable: false })
const output = new Socket({ fd: 4, writable: true, readable: false })
const [toBlood, fromBlood] = blood.stdio.slice(3)
const send = (stream, message) => stream.write(JSON.stringify(message) + '\0')
const pages = new Map()
const browsers = new Set()
const awaitingNavigation = new Set()
const internal = new Map()
const pauses = new Map()
const replies = new Map()
let seq = -10000
let gate
let observer
const Downloads = require('./blood_downloads.cjs')
const downloads = new Downloads()
const streamEvents = new Set(['Network.requestWillBeSent', 'Network.dataReceived',
  'Network.loadingFinished', 'Network.loadingFailed'])

function observe(event) {
  send(output, { sessionId: observer, method: 'Surface.streamEvent', params: event })
}

function announce(page) {
  observe({ method: 'Target.attachedToTarget', params: {
    sessionId: page.id, targetInfo: page.info, waitingForDebugger: false
  } })
}

function configure(page, done) {
  const id = --seq
  internal.set(id, done)
  const patterns = [...(page.fetch?.patterns ?? []), ...(gate?.patterns ?? [])]
  send(toBlood, { id, sessionId: page.id, method: patterns.length ? 'Fetch.enable' : 'Fetch.disable',
    params: { ...page.fetch, patterns } })
}

function updateGate(next, done) {
  gate = next
  const changes = Array.from(pages.values())
  if (!changes.length) return done({})
  let remaining = changes.length
  let error
  for (const page of changes) configure(page, reply => {
    error ||= reply.error
    if (!--remaining) done({ error })
  })
}

function fromClient(message) {
  const { method, params = {}, sessionId, id } = message
  const ack = ({ error }) => send(output, error ? { id, sessionId, error } : { id, sessionId, result: {} })
  if (browsers.has(sessionId) && method === 'Surface.watchStreams') {
    observer = sessionId
    for (const page of pages.values()) announce(page)
    return ack({})
  }
  if (observer && method === 'Target.detachFromTarget' && params.sessionId === observer)
    observer = undefined
  if (observer && sessionId === observer && method === 'Surface.streamResourceContent') {
    if (!pages.has(params.sessionId)) return ack({error: {code:-32602, message:'Unknown stream target'}})
    replies.set(id, sessionId)
    return send(toBlood, { id, sessionId: params.sessionId, method: 'Network.streamResourceContent',
      params: { requestId: params.requestId } })
  }
  if (browsers.has(sessionId) && method === 'Fetch.enable') {
    if (gate || !params.patterns?.length || params.patterns.some(p => p.urlPattern !== '*' || p.resourceType))
      return ack({ error: { code: -32602, message: 'Expected one all-URL Fetch gate' } })
    return updateGate({ id: sessionId, patterns: params.patterns }, ack)
  }
  if (gate && sessionId === gate.id && method.startsWith('Fetch.')) {
    if (method === 'Fetch.disable') return updateGate(undefined, ack)
    const pause = pauses.get(params.requestId)
    if (!pause) return ack({ error: { code: -32602, message: 'No matching paused request' } })
    pauses.delete(params.requestId)
    if (method === 'Fetch.continueRequest' && pause.forward) {
      send(output, pause.event)
      return ack({})
    }
    // The gate has already recorded the HTTP error. Blood otherwise
    // downloads that error body as a successful file before a retry.
    if (method === 'Fetch.continueRequest' && pause.failedDownload) {
      message.method = 'Fetch.failRequest'
      params.errorReason = 'Failed'
    }
    replies.set(id, sessionId)
    message.sessionId = pause.event.sessionId
    params.requestId = pause.event.params.requestId
  }
  if (gate && method === 'Target.detachFromTarget' && params.sessionId === gate.id) {
    return updateGate(undefined, () => send(toBlood, message))
  }
  const page = pages.get(sessionId)
  if (page && (method === 'Fetch.enable' || method === 'Fetch.disable')) {
    page.fetch = method === 'Fetch.enable' ? params : undefined
    if (gate) return configure(page, ack)
  }
  send(toBlood, message)
}

function fromBrowser(message) {
  const { method, params = {}, sessionId, id } = message
  if (internal.has(id)) {
    const done = internal.get(id)
    internal.delete(id)
    return done(message)
  }
  if (replies.has(id)) {
    message.sessionId = replies.get(id)
    replies.delete(id)
  }
  if (method === 'Target.attachedToTarget' && (!sessionId || pages.has(sessionId))) {
    const { targetInfo: info, sessionId: sid } = params
    if (info.type === 'browser') browsers.add(sid)
    if (info.type === 'page' || info.type === 'iframe') {
      // A frame can move from its parent's session to its own between
      // request and response. Blood keeps one request namespace per page.
      const parent = pages.get(sessionId)
      const page = { id: sid, info, requests: parent?.requests ?? new Map() }
      pages.set(sid, page)
      if (observer) announce(page)
      if (gate && !parent) downloads.install((method, params) => {
        const id = --seq
        internal.set(id, reply => {
          if (reply.error) throw Error('Blood download observation unavailable')
        })
        send(toBlood, { id, method, params, sessionId: sid })
      })
      if (info.openerId && info.url === '') awaitingNavigation.add(sid)
      if (gate) configure(page, reply => {
        if (reply.error) throw Error('Blood cannot intercept the new page')
      })
    }
  }
  if (method === 'Target.detachedFromTarget') {
    const sid = params.sessionId
    if (pages.has(sid)) {
      downloads.detached(pages.get(sid).info.targetId)
      if (observer) observe({ method, params })
      pages.delete(sid)
    }
    browsers.delete(sid)
    awaitingNavigation.delete(sid)
    for (const [key, pause] of pauses) if (pause.event.sessionId === sid) pauses.delete(key)
  }
  // A pending popup reports DOMContentLoaded for its transient empty frame.
  // Only publish readiness after the initial navigation has actually started.
  if (awaitingNavigation.has(sessionId)) {
    if (method === 'Page.frameNavigated' || (method === 'Page.lifecycleEvent' && params.name === 'init'))
      awaitingNavigation.delete(sessionId)
    else if (method === 'Page.lifecycleEvent' && ['DOMContentLoaded', 'load'].includes(params.name)) return
  }
  const page = pages.get(sessionId)
  if (page && method === 'Runtime.bindingCalled' && downloads.notice(page.info, params)) return
  if (gate && method === 'Browser.downloadWillBegin')
    params.frameId = downloads.owner(params.frameId, params.url, true)
  if (page && (gate || observer) && method === 'Network.requestWillBeSent') {
    // The first request can be emitted on the parent while the child
    // session attaches. Use the real frame target when one exists.
    const child = observer && params.frameId !== page.info.targetId
      ? Array.from(pages.values()).find(p => p.info.targetId === params.frameId) : undefined
    // Redirects reuse a Network ID. A new Fetch ID per hop makes the gate
    // check scope and request budgets again before continuing.
    const previous = page.requests.get(params.requestId)
    page.requests.set(params.requestId, {
      stream: child?.id ?? page.id,
      requestId: sessionId + ':' + params.requestId + ':' + (--seq),
      redirectedRequestId: params.redirectResponse ? previous?.requestId : undefined
    })
  }
  if (observer && page && streamEvents.has(method)) {
    const owner = page.requests.get(params.requestId)?.stream ?? page.id
    observe({ method, params, sessionId: owner })
  }
  if (page && (method === 'Network.loadingFinished' || method === 'Network.loadingFailed'))
    page.requests.delete(params.requestId)
  if (gate && page && method === 'Fetch.requestPaused') {
    const stage = params.responseStatusCode || params.responseErrorReason ? 'Response' : 'Request'
    const wants = p => (p.requestStage || 'Request') === stage
    if (gate.patterns.some(wants)) {
      // Blood assigns the response pause another ID. The gate joins both
      // stages on a single Fetch ID, scoped to the owning session.
      const identity = page.requests.get(params.networkId) ??
        { requestId: sessionId + ':' + (params.networkId || params.requestId) }
      const event = { ...params, requestId: identity.requestId, redirectedRequestId: identity.redirectedRequestId }
      // Blood reports anchor downloads as Other with a Network ID.
      // Give the native gate sole ownership of these untyped requests.
      const native = page.fetch && params.resourceType === 'Other'
      if (native) {
        delete event.networkId
        event.frameId = downloads.owner(params.frameId, params.request.url, false)
      }
      pauses.set(event.requestId, {
        event: message,
        failedDownload: native && params.responseStatusCode >= 400,
        forward: !native && page.fetch?.patterns?.some(wants)
      })
      send(output, { method, sessionId: gate.id, params: event })
      return
    }
  }
  send(output, message)
}

function read(stream, target, handle) {
  let rest = ''
  stream.setEncoding('utf8')
  stream.on('data', chunk => {
    const frames = (rest + chunk).split('\0')
    rest = frames.pop()
    for (const frame of frames) if (frame) handle(JSON.parse(frame))
    if (target.writableNeedDrain) {
      stream.pause()
      target.once('drain', () => stream.resume())
    }
  })
}
read(input, toBlood, fromClient)
read(fromBlood, output, fromBrowser)
input.on('end', () => toBlood.end())
fromBlood.on('end', () => output.end())
blood.on('exit', code => { input.destroy(); process.exitCode = code ?? 1 })
