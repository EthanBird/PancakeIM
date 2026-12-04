export interface BotOptions {
  server: string
  token: string
  reconnectDelayMs?: number
}

export interface IncomingMessage {
  conversationId: number
  conversationType: string
  msgId: string
  seqId: number
  senderId: number
  senderUsername: string
  senderName: string
  text: string
  reply: (text: string, blocks?: unknown[]) => void
  startStream: (opts?: { model?: string; quote?: boolean }) => Promise<BotStream>
}

export interface IncomingAction {
  conversationId: number
  msgId: string
  cardId: string
  actionId: string
  actionLabel: string
  actorName: string
  reply: (text: string) => void
}

export class BotStream {
  public aborted = false
  private closed = false

  constructor(
    private sendFrame: (op: string, data: Record<string, unknown>, reqId?: string) => void,
    private conversationId: number,
    public readonly msgId: string,
    private onDoneCallback: () => void
  ) {}

  thinking(delta: string) {
    if (this.aborted || this.closed) return
    this.sendFrame('bot.stream.delta', {
      conversation_id: this.conversationId,
      msg_id: this.msgId,
      block_type: 'thinking',
      delta,
    })
  }

  delta(chunk: string) {
    if (this.aborted || this.closed) return
    this.sendFrame('bot.stream.delta', {
      conversation_id: this.conversationId,
      msg_id: this.msgId,
      block_type: 'markdown',
      delta: chunk,
    })
  }

  toolCall(opts: {
    callId?: string
    name: string
    status: 'running' | 'success' | 'error'
    input?: unknown
    outputSummary?: string
    output?: unknown
    durationMs?: number
  }): string {
    const cid = opts.callId || `call_${Math.random().toString(36).slice(2, 10)}`
    if (this.aborted || this.closed) return cid
    this.sendFrame('bot.stream.block', {
      conversation_id: this.conversationId,
      msg_id: this.msgId,
      block: {
        type: 'tool_call',
        call_id: cid,
        name: opts.name,
        status: opts.status,
        input: opts.input,
        output_summary: opts.outputSummary,
        output: opts.output,
        duration_ms: opts.durationMs,
      },
    })
    return cid
  }

  card(opts: {
    cardId?: string
    title: string
    description?: string
    actions: Array<{ id: string; label: string; style?: 'primary' | 'secondary' | 'destructive' }>
  }): string {
    const cid = opts.cardId || `card_${Math.random().toString(36).slice(2, 10)}`
    if (this.aborted || this.closed) return cid
    this.sendFrame('bot.stream.block', {
      conversation_id: this.conversationId,
      msg_id: this.msgId,
      block: {
        type: 'interactive_card',
        card_id: cid,
        title: opts.title,
        description: opts.description,
        state: 'pending',
        actions: opts.actions,
      },
    })
    return cid
  }

  done(usage?: Record<string, unknown>) {
    if (this.closed) return
    this.closed = true
    this.onDoneCallback()
    this.sendFrame('bot.stream.done', {
      conversation_id: this.conversationId,
      msg_id: this.msgId,
      status: this.aborted ? 'aborted' : 'final',
      usage,
    })
  }
}

export class PancakeBot {
  private wsUrl: string
  private httpBase: string
  private token: string
  private reconnectDelayMs: number
  private ws: WebSocket | null = null
  private hbTimer: ReturnType<typeof setInterval> | null = null
  private msgHandlers: Array<(ctx: IncomingMessage) => Promise<void> | void> = []
  private actionHandlers: Array<(ctx: IncomingAction) => Promise<void> | void> = []
  private pending = new Map<string, (data: any) => void>()
  private streams = new Map<string, BotStream>()

  constructor(opts: BotOptions) {
    const raw = opts.server.replace(/\/$/, '')
    const wsBase = raw.replace(/^https:/, 'wss:').replace(/^http:/, 'ws:')
    const httpBase = raw.replace(/^wss:/, 'https:').replace(/^ws:/, 'http:')
    this.wsUrl = `${wsBase}/bot/ws`
    this.httpBase = httpBase
    this.token = opts.token
    this.reconnectDelayMs = opts.reconnectDelayMs ?? 2500
  }

  async setCommands(commands: Array<{ command: string; description: string }>) {
    const res = await fetch(`${this.httpBase}/bot/${this.token}/setCommands`, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ commands }),
    })
    return res.json()
  }

  async downloadFile(fileId: string): Promise<ArrayBuffer> {
    const res = await fetch(`${this.httpBase}/bot/${this.token}/getFile/${fileId}`)
    if (!res.ok) throw new Error(`Failed to download file ${fileId}: ${res.status}`)
    return res.arrayBuffer()
  }

  onMessage(handler: (ctx: IncomingMessage) => Promise<void> | void) {
    this.msgHandlers.push(handler)
  }

  onAction(handler: (ctx: IncomingAction) => Promise<void> | void) {
    this.actionHandlers.push(handler)
  }

  private sendFrame(op: string, data: Record<string, unknown>, reqId?: string) {
    if (!this.ws || this.ws.readyState !== WebSocket.OPEN) return
    const env: Record<string, unknown> = { op, ts: Date.now(), data }
    if (reqId) env.req_id = reqId
    this.ws.send(JSON.stringify(env))
  }

  private startStream(
    conversationId: number,
    opts?: { model?: string; replyTo?: Record<string, unknown> }
  ): Promise<BotStream> {
    return new Promise((resolve) => {
      const reqId = crypto.randomUUID()
      this.pending.set(reqId, (data) => {
        const msgId = String(data.msg_id)
        const s = new BotStream(
          (op, d, r) => this.sendFrame(op, d, r),
          conversationId,
          msgId,
          () => this.streams.delete(msgId)
        )
        this.streams.set(msgId, s)
        resolve(s)
      })
      this.sendFrame(
        'bot.stream.start',
        {
          conversation_id: conversationId,
          model: opts?.model,
          reply_to: opts?.replyTo,
        },
        reqId
      )
    })
  }

  connect() {
    const ws = new WebSocket(this.wsUrl)
    this.ws = ws

    ws.addEventListener('open', () => {
      this.sendFrame('bot.auth', { token: this.token, sdk_version: 'ts-0.1.0' })
      this.hbTimer = setInterval(() => this.sendFrame('ping', {}), 25000)
    })

    ws.addEventListener('message', (evt) => {
      const env = JSON.parse(String(evt.data))
      if (env.req_id && this.pending.has(env.req_id)) {
        const resolve = this.pending.get(env.req_id)!
        this.pending.delete(env.req_id)
        resolve(env.data)
        return
      }
      if (env.op === 'bot.auth.ok') {
        console.log(`[PancakeBot] Connected as @${env.data.bot?.username}`)
      } else if (env.op === 'bot.message') {
        const m = env.data.message
        const cid = Number(env.data.conversation_id)
        const ctx: IncomingMessage = {
          conversationId: cid,
          conversationType: env.data.conversation_type || 'direct',
          msgId: m.msg_id,
          seqId: m.seq_id,
          senderId: m.sender.id,
          senderUsername: m.sender.username,
          senderName: m.sender.display_name,
          text: m.text || '',
          reply: (text, blocks) =>
            this.sendFrame('bot.send', {
              conversation_id: cid,
              text,
              blocks: blocks || [{ type: 'markdown', content: text }],
            }),
          startStream: (opts) =>
            this.startStream(cid, {
              model: opts?.model,
              replyTo: opts?.quote
                ? {
                    msg_id: m.msg_id,
                    seq_id: m.seq_id,
                    sender_name: m.sender.display_name,
                    preview: (m.text || '').slice(0, 80),
                  }
                : undefined,
            }),
        }
        for (const h of this.msgHandlers) void h(ctx)
      } else if (env.op === 'bot.action') {
        const cid = Number(env.data.conversation_id)
        const ctx: IncomingAction = {
          conversationId: cid,
          msgId: env.data.msg_id,
          cardId: env.data.card_id,
          actionId: env.data.action_id,
          actionLabel: env.data.action_label,
          actorName: env.data.actor?.display_name || 'Member',
          reply: (text) =>
            this.sendFrame('bot.send', {
              conversation_id: cid,
              text,
              blocks: [{ type: 'markdown', content: text }],
            }),
        }
        for (const h of this.actionHandlers) void h(ctx)
      } else if (env.op === 'bot.abort') {
        const stream = this.streams.get(env.data.msg_id)
        if (stream) stream.aborted = true
      }
    })

    ws.addEventListener('close', () => {
      if (this.hbTimer) clearInterval(this.hbTimer)
      setTimeout(() => this.connect(), this.reconnectDelayMs)
    })
  }
}
