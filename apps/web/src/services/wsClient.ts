import { getDeviceId, getStoredSession } from './api'

export interface WsEnvelope {
  op: string
  req_id?: string
  ts: number
  data: any
}

type EventHandler = (env: WsEnvelope) => void

export class PancakeWsClient {
  private ws: WebSocket | null = null
  private authenticated = false
  private reconnectTimer: number | null = null
  private pingTimer: number | null = null
  private pongWatchdog: number | null = null
  private ackTimer: number | null = null
  private pendingAcks = new Set<string>()
  private outbox: WsEnvelope[] = []
  private shouldReconnect = false
  private attempt = 0
  private lastPingSentAt = 0
  private lifecycleBound = false

  public onEvent: EventHandler = () => {}
  public onStatusChange: (status: 'disconnected' | 'connecting' | 'connected', rttMs?: number) => void = () => {}

  connect() {
    this.shouldReconnect = true
    this.bindLifecycleListeners()
    this.clearTimers()

    const { accessToken } = getStoredSession()
    if (!accessToken) {
      this.authenticated = false
      this.onStatusChange('disconnected')
      return
    }

    if (this.ws && (this.ws.readyState === WebSocket.OPEN || this.ws.readyState === WebSocket.CONNECTING)) {
      if (this.authenticated) return
      try {
        this.ws.onclose = null
        this.ws.close()
      } catch {
        // ignore
      }
      this.ws = null
    }

    this.authenticated = false
    this.onStatusChange('connecting')
    const proto = location.protocol === 'https:' ? 'wss:' : 'ws:'
    const wsUrl = `${proto}//${location.host}/ws`

    try {
      const ws = new WebSocket(wsUrl)
      this.ws = ws

      ws.onopen = () => {
        this.attempt = 0
        const latestToken = getStoredSession().accessToken || accessToken
        ws.send(
          JSON.stringify({
            op: 'auth',
            ts: Date.now(),
            data: {
              token: latestToken,
              device_id: getDeviceId(),
              platform: /Mobi|Android|iPhone/i.test(navigator.userAgent) ? 'mobile-web' : 'web',
            },
          })
        )
      }

      ws.onmessage = (evt) => {
        try {
          const env = JSON.parse(evt.data as string) as WsEnvelope
          if (env.op === 'auth.ok') {
            this.authenticated = true
            this.onStatusChange('connected')
            this.startHeartbeat()
            this.flushOutbox()
          } else if (env.op === 'pong') {
            if (this.pongWatchdog) {
              clearTimeout(this.pongWatchdog)
              this.pongWatchdog = null
            }
            if (this.lastPingSentAt > 0) {
              const rtt = Math.max(1, Math.round(performance.now() - this.lastPingSentAt))
              this.onStatusChange('connected', rtt)
            }
          }
          this.onEvent(env)
        } catch {
          // ignore malformed frame
        }
      }

      ws.onclose = () => {
        this.authenticated = false
        this.stopHeartbeat()
        this.onStatusChange('disconnected')
        if (this.shouldReconnect) {
          this.scheduleReconnect()
        }
      }

      ws.onerror = () => {
        try {
          ws.close()
        } catch {
          // ignore
        }
      }
    } catch {
      this.scheduleReconnect()
    }
  }

  disconnect() {
    this.shouldReconnect = false
    this.authenticated = false
    this.outbox = []
    this.clearTimers()
    if (this.ws) {
      this.ws.onclose = null
      this.ws.close()
      this.ws = null
    }
    this.onStatusChange('disconnected')
  }

  /**
   * Sends immediately if authenticated; if socket is reconnecting (e.g. mobile woke from file picker),
   * queues reliable operations (`msg.send`, `action.invoke`, `msg.recall`) in the Outbox and triggers connect!
   */
  send(op: string, data: Record<string, unknown>, reqId?: string, queueIfOffline = false): boolean {
    const payload: WsEnvelope = {
      op,
      ts: Date.now(),
      data,
    }
    if (reqId) payload.req_id = reqId

    if (this.ws && this.ws.readyState === WebSocket.OPEN && this.authenticated) {
      try {
        this.ws.send(JSON.stringify(payload))
        return true
      } catch {
        // socket broke mid-write; fall through to outbox + reconnect
      }
    }

    if (queueIfOffline) {
      // Deduplicate by req_id in outbox
      if (reqId) {
        this.outbox = this.outbox.filter((item) => item.req_id !== reqId)
      }
      if (this.outbox.length < 100) {
        this.outbox.push(payload)
      }
      if (this.shouldReconnect) {
        this.connect()
      }
      return true
    }

    return false
  }

  private flushOutbox() {
    if (!this.ws || this.ws.readyState !== WebSocket.OPEN || !this.authenticated) return
    const pending = [...this.outbox]
    this.outbox = []
    for (const env of pending) {
      try {
        this.ws.send(JSON.stringify(env))
      } catch {
        this.outbox.push(env)
        break
      }
    }
  }

  queueInboxAck(inboxId: string) {
    if (!inboxId) return
    this.pendingAcks.add(inboxId)
    if (!this.ackTimer) {
      this.ackTimer = window.setTimeout(() => {
        this.ackTimer = null
        if (this.pendingAcks.size > 0) {
          const ids = Array.from(this.pendingAcks)
          this.pendingAcks.clear()
          this.send('inbox.ack', { ids })
        }
      }, 150)
    }
  }

  /**
   * Crucial for mobile browsers: when user returns from Camera / Photo Album / File Picker
   * or unlocks screen, verify socket liveness immediately via ping + 3.5s watchdog!
   */
  private bindLifecycleListeners() {
    if (this.lifecycleBound) return
    this.lifecycleBound = true

    document.addEventListener('visibilitychange', () => {
      if (document.visibilityState !== 'visible' || !this.shouldReconnect) return
      if (!this.ws || this.ws.readyState !== WebSocket.OPEN || !this.authenticated) {
        this.attempt = 0
        this.connect()
      } else {
        this.sendPingWithWatchdog()
      }
    })

    window.addEventListener('online', () => {
      if (this.shouldReconnect) {
        this.attempt = 0
        this.connect()
      }
    })
  }

  private sendPingWithWatchdog() {
    if (!this.ws || this.ws.readyState !== WebSocket.OPEN || !this.authenticated) return
    this.lastPingSentAt = performance.now()
    try {
      this.ws.send(JSON.stringify({ op: 'ping', ts: Date.now(), data: {} }))
    } catch {
      this.connect()
      return
    }
    if (this.pongWatchdog) clearTimeout(this.pongWatchdog)
    this.pongWatchdog = window.setTimeout(() => {
      // Socket is half-open zombie after mobile sleep -> force reconnect
      if (this.ws) {
        try {
          this.ws.close()
        } catch {
          // ignore
        }
      }
    }, 4000)
  }

  private startHeartbeat() {
    this.stopHeartbeat()
    window.setTimeout(() => this.sendPingWithWatchdog(), 250)
    this.pingTimer = window.setInterval(() => {
      this.sendPingWithWatchdog()
    }, 22000)
  }

  private stopHeartbeat() {
    if (this.pingTimer) {
      clearInterval(this.pingTimer)
      this.pingTimer = null
    }
    if (this.pongWatchdog) {
      clearTimeout(this.pongWatchdog)
      this.pongWatchdog = null
    }
  }

  private scheduleReconnect() {
    if (this.reconnectTimer) return
    const base = Math.min(8000, 400 * Math.pow(1.6, this.attempt))
    const jitter = Math.random() * 300
    this.attempt++
    this.reconnectTimer = window.setTimeout(() => {
      this.reconnectTimer = null
      if (this.shouldReconnect) this.connect()
    }, base + jitter)
  }

  private clearTimers() {
    this.stopHeartbeat()
    if (this.reconnectTimer) {
      clearTimeout(this.reconnectTimer)
      this.reconnectTimer = null
    }
    if (this.ackTimer) {
      clearTimeout(this.ackTimer)
      this.ackTimer = null
    }
  }
}

export const wsClient = new PancakeWsClient()
