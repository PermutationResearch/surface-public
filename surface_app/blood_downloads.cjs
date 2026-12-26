// Blood 0.1.1 drains popup anchor downloads from the opener's queue.
// Navigation events still originate on the window that clicked the link.
'use strict'
const { randomUUID } = require('node:crypto')
const binding = '__surfaceDownload_' + randomUUID().replaceAll('-', '')
const script = `(() => {
  if (window !== window.top || !window.navigation) return
  const report = globalThis.${binding}
  delete globalThis.${binding}
  navigation.addEventListener('navigate', event => {
    if (event.downloadRequest != null && !event.defaultPrevented)
      report(event.destination.url)
  })
})()`

class Downloads {
  constructor() {
    this.pending = new Map()
  }

  install(call) {
    call('Runtime.addBinding', { name: binding })
    call('Page.addScriptToEvaluateOnNewDocument', { source: script })
  }

  notice(info, params) {
    if (params.name !== binding) return false
    // The page supplies only a destination. Ownership comes from its
    // DevTools session, never from a page-supplied target ID.
    const key = (info.openerId || info.targetId) + ':' + params.payload
    if (this.pending.size < 128) {
      const entry = this.pending.get(key)
      if (entry) {
        entry.count++
        if (entry.owner !== info.targetId) entry.owner = null
      } else this.pending.set(key, { owner: info.targetId, count: 1 })
    }
    return true
  }

  owner(frame, url, consume) {
    const key = frame + ':' + url
    const entry = this.pending.get(key)
    if (entry && consume && !--entry.count) this.pending.delete(key)
    return entry?.owner || frame
  }

  detached(target) {
    for (const [key, entry] of this.pending)
      if (entry.owner === target || key.startsWith(target + ':')) this.pending.delete(key)
  }
}

module.exports = Downloads
