import { defineStore } from 'pinia'
import { computed, ref } from 'vue'
import {
  api,
  clearStoredSession,
  getStoredSession,
  saveStoredSession,
} from '@/services/api'
import { wsClient, type WsEnvelope } from '@/services/wsClient'
import {
  clearLocalHistory,
  closeUserDb,
  deleteLocalMessage,
  exportLocalBackup,
  getLocalBlob,
  getLocalStats,
  importLocalBackup,
  loadConversationMessages,
  loadLatestPreviewMap,
  openUserDb,
  recoverStaleSendingMessages,
  saveLocalBlob,
  saveLocalMessage,
  searchLocalMessages,
  toPlain,
} from '@/db/localDb'
import type {
  AttachmentRef,
  Conversation,
  FriendRequestItem,
  InteractiveCardBlock,
  LocalMessage,
  MessageBlock,
  PancakeBackupArchive,
  ReplyRef,
  UserProfile,
} from '@/types/im'
import { makeUuidV4 } from '@/utils/markdown'

export const useImStore = defineStore('im', () => {
  const user = ref<UserProfile | null>(null)
  const accessToken = ref<string | null>(null)
  const wsStatus = ref<'disconnected' | 'connecting' | 'connected'>('disconnected')
  const wsRttMs = ref<number | null>(null)

  const conversations = ref<Conversation[]>([])
  const activeConversationId = ref<number | null>(null)
  const messagesByConv = ref<Record<number, LocalMessage[]>>({})
  const latestPreviewByConv = ref<Record<number, LocalMessage>>({})
  const unreadByConv = ref<Record<number, number>>({})
  const readCursorByConv = ref<Record<number, number>>({})

  // Friends & Social Graph
  const friends = ref<UserProfile[]>([])
  const incomingRequests = ref<FriendRequestItem[]>([])
  const outgoingRequests = ref<FriendRequestItem[]>([])
  const pendingScanQr = ref<string | null>(null)

  const onlineUserIds = ref<Set<number>>(new Set())
  const typingByConv = ref<Record<number, { userId: number; name: string; action: string; expiresAt: number }>>({})

  const myBots = ref<UserProfile[]>([])
  const publicBots = ref<UserProfile[]>([])

  const theme = ref<'light' | 'dark' | 'system'>((localStorage.getItem('pancake_theme') as any) || 'system')
  const toastMessage = ref<string | null>(null)
  let toastTimer: number | null = null

  // Per-message 12s ACK watchdog timers keyed by client_msg_id
  const sendWatchdogs = new Map<string, number>()

  const activeConversation = computed(
    () => conversations.value.find((c) => c.id === activeConversationId.value) || null
  )

  const activeMessages = computed<LocalMessage[]>(() => {
    if (!activeConversationId.value) return []
    return messagesByConv.value[activeConversationId.value] || []
  })

  const activeStreamingMsg = computed<LocalMessage | null>(() => {
    return activeMessages.value.find((m) => m.status === 'streaming') || null
  })

  function showToast(msg: string) {
    toastMessage.value = msg
    if (toastTimer) clearTimeout(toastTimer)
    toastTimer = window.setTimeout(() => {
      toastMessage.value = null
    }, 3500)
  }

  function applyTheme(next: 'light' | 'dark' | 'system') {
    theme.value = next
    localStorage.setItem('pancake_theme', next)
    const prefersDark = window.matchMedia('(prefers-color-scheme: dark)').matches
    const isDark = next === 'dark' || (next === 'system' && prefersDark)
    document.documentElement.classList.toggle('dark', isDark)
  }

  function isOnline(userId?: number | null): boolean {
    if (!userId) return false
    return onlineUserIds.value.has(userId)
  }

  async function bootstrap() {
    applyTheme(theme.value)
    window.matchMedia('(prefers-color-scheme: dark)').addEventListener('change', () => {
      if (theme.value === 'system') applyTheme('system')
    })

    // Detect QR code deep link (?add_friend=uid.tok) scanned from system camera / WeChat
    const params = new URLSearchParams(location.search)
    const addFriendParam = params.get('add_friend')
    if (addFriendParam) {
      pendingScanQr.value = addFriendParam
      const cleanUrl = location.pathname + location.hash
      window.history.replaceState({}, '', cleanUrl)
    }

    const stored = getStoredSession()
    if (!stored.accessToken || !stored.user) return

    accessToken.value = stored.accessToken
    user.value = stored.user
    try {
      const meRes = await api.me()
      user.value = meRes.user
      const fresh = getStoredSession()
      if (fresh.accessToken) {
        accessToken.value = fresh.accessToken
        saveStoredSession(fresh.accessToken, fresh.refreshToken, meRes.user)
      }
      await afterAuthenticated()
    } catch {
      logout(false)
    }
  }

  async function login(account: string, password: string) {
    const res = await api.login({ account, password })
    saveStoredSession(res.access_token, res.refresh_token, res.user)
    accessToken.value = res.access_token
    user.value = res.user
    await afterAuthenticated()
  }

  async function register(payload: {
    username: string
    display_name: string
    email?: string
    password: string
  }) {
    const res = await api.register(payload)
    saveStoredSession(res.access_token, res.refresh_token, res.user)
    accessToken.value = res.access_token
    user.value = res.user
    await afterAuthenticated()
  }

  async function afterAuthenticated() {
    if (!user.value) return
    openUserDb(user.value.id)
    await recoverStaleSendingMessages(user.value.id)
    bindWsEvents()

    const previews = await loadLatestPreviewMap(user.value.id)
    const previewObj: Record<number, LocalMessage> = {}
    previews.forEach((v, k) => {
      previewObj[k] = v
    })
    latestPreviewByConv.value = previewObj

    await Promise.all([refreshConversations(), refreshFriends(), refreshBots()])
    wsClient.connect()

    if (!activeConversationId.value && conversations.value.length > 0 && window.innerWidth >= 768) {
      await selectConversation(conversations.value[0].id)
    }
  }

  async function logout(callApi = true) {
    if (callApi) {
      try {
        await api.logout()
      } catch {
        // ignore
      }
    }
    sendWatchdogs.forEach((t) => clearTimeout(t))
    sendWatchdogs.clear()
    wsClient.disconnect()
    closeUserDb()
    clearStoredSession()
    user.value = null
    accessToken.value = null
    conversations.value = []
    activeConversationId.value = null
    messagesByConv.value = {}
    latestPreviewByConv.value = {}
    unreadByConv.value = {}
    friends.value = []
    incomingRequests.value = []
    outgoingRequests.value = []
    onlineUserIds.value = new Set()
  }

  async function refreshConversations() {
    const res = await api.listConversations()
    conversations.value = res.conversations
    sortConversations()
  }

  async function refreshFriends() {
    const res = await api.listFriends()
    friends.value = res.friends
    incomingRequests.value = res.incoming_requests
    outgoingRequests.value = res.outgoing_requests
  }

  async function refreshBots() {
    const res = await api.listBots()
    myBots.value = res.my_bots
    publicBots.value = res.public_bots
  }

  function sortConversations() {
    conversations.value.sort((a, b) => {
      if (a.pinned !== b.pinned) return a.pinned ? -1 : 1
      const ta = latestPreviewByConv.value[a.id]?.server_ts || Date.parse(a.updated_at || '') || 0
      const tb = latestPreviewByConv.value[b.id]?.server_ts || Date.parse(b.updated_at || '') || 0
      return tb - ta
    })
  }

  async function selectConversation(convId: number) {
    activeConversationId.value = convId
    unreadByConv.value[convId] = 0
    if (user.value) {
      const dbMsgs = await loadConversationMessages(user.value.id, convId, 400)
      // Preserve any active in-flight `sending` / `streaming` messages in memory so they NEVER vanish!
      const inFlight = (messagesByConv.value[convId] || []).filter(
        (m) => m.status === 'sending' || m.status === 'streaming'
      )
      const merged = [...dbMsgs]
      for (const inf of inFlight) {
        const exists = merged.some(
          (x) => x.msg_id === inf.msg_id || (inf.client_msg_id && x.client_msg_id === inf.client_msg_id)
        )
        if (!exists) merged.push(inf)
      }
      merged.sort((a, b) => (a.seq_id !== b.seq_id ? a.seq_id - b.seq_id : a.server_ts - b.server_ts))
      messagesByConv.value[convId] = merged

      const last = merged[merged.length - 1]
      if (last && last.seq_id >= 1) {
        wsClient.send('read.ack', { conversation_id: convId, last_read_seq: Math.floor(last.seq_id) })
      }
    }
  }

  // --- Friends Operations ---
  async function sendFriendRequest(payload: {
    target_user_id?: number
    qr_code?: string
    message?: string
  }) {
    const res = await api.sendFriendRequest(payload)
    await refreshFriends()
    if (res.conversation) {
      upsertConversation(res.conversation)
    }
    showToast(res.message)
    return res
  }

  async function acceptFriendRequest(reqId: number): Promise<Conversation> {
    const res = await api.acceptFriendRequest(reqId)
    await Promise.all([refreshFriends(), refreshConversations()])
    upsertConversation(res.conversation)
    await selectConversation(res.conversation.id)
    showToast('已通过好友验证，可以开始聊天了')
    return res.conversation
  }

  async function rejectFriendRequest(reqId: number) {
    await api.rejectFriendRequest(reqId)
    await refreshFriends()
    showToast('已忽略该好友申请')
  }

  async function removeFriend(friendId: number) {
    await api.removeFriend(friendId)
    await Promise.all([refreshFriends(), refreshConversations()])
    showToast('已删除该好友')
  }

  async function startDirectChat(targetUserId: number): Promise<Conversation> {
    const { conversation } = await api.createDirect(targetUserId)
    upsertConversation(conversation)
    await selectConversation(conversation.id)
    return conversation
  }

  async function createGroupChat(title: string, memberIds: number[]): Promise<Conversation> {
    const { conversation } = await api.createGroup(title, memberIds)
    upsertConversation(conversation)
    await selectConversation(conversation.id)
    return conversation
  }

  async function inviteMembersToGroup(convId: number, userIds: number[]) {
    const { conversation } = await api.addMembers(convId, userIds)
    upsertConversation(conversation)
    showToast('已邀请好友/Agent 入群')
  }

  async function togglePin(convId: number) {
    const c = conversations.value.find((x) => x.id === convId)
    if (!c) return
    const next = !c.pinned
    c.pinned = next
    sortConversations()
    await api.updateConvPrefs(convId, { pinned: next })
  }

  function upsertConversation(conv: Conversation) {
    const idx = conversations.value.findIndex((c) => c.id === conv.id)
    if (idx >= 0) {
      conversations.value[idx] = conv
    } else {
      conversations.value.unshift(conv)
    }
    sortConversations()
  }

  async function markMessageFailed(convId: number, clientMsgId: string, reason: string) {
    const timer = sendWatchdogs.get(clientMsgId)
    if (timer) {
      clearTimeout(timer)
      sendWatchdogs.delete(clientMsgId)
    }

    const list = messagesByConv.value[convId]
    const target = list?.find((m) => m.client_msg_id === clientMsgId)
    if (target && target.status === 'sending') {
      target.status = 'failed'
      target.error_reason = reason
      if (user.value) {
        try {
          await saveLocalMessage(user.value.id, target)
        } catch {
          // ignore
        }
      }
    } else if (user.value) {
      // Conversation might not be open in memory right now — update directly in IndexedDB!
      const db = openUserDb(user.value.id)
      const stored = await db.messages.where('client_msg_id').equals(clientMsgId).first()
      if (stored && stored.status === 'sending' && stored.localId !== undefined) {
        await db.messages.update(stored.localId, {
          status: 'failed',
          error_reason: reason,
        })
      }
    }
    showToast(reason)
  }

  function armSendWatchdog(convId: number, clientMsgId: string) {
    const prev = sendWatchdogs.get(clientMsgId)
    if (prev) clearTimeout(prev)
    const timer = window.setTimeout(() => {
      sendWatchdogs.delete(clientMsgId)
      void markMessageFailed(convId, clientMsgId, '消息发送超时，请点击消息旁的重试按钮')
    }, 12000)
    sendWatchdogs.set(clientMsgId, timer)
  }

  async function sendMessage(
    convId: number,
    text: string,
    options?: {
      mentions?: number[]
      replyTo?: ReplyRef | null
      attachments?: AttachmentRef[]
    }
  ) {
    if (!user.value) return
    const trimmed = text.trim()
    // Strip any Vue reactive proxies from attachments & replyTo immediately!
    const plainAttachments = toPlain(options?.attachments || [])
    const plainReply = options?.replyTo ? toPlain(options.replyTo) : null
    const plainMentions = toPlain(options?.mentions || [])

    if (!trimmed && plainAttachments.length === 0) return

    const clientMsgId = makeUuidV4()
    const lastSeq = messagesByConv.value[convId]?.slice(-1)[0]?.seq_id || 0
    const tempMsg: LocalMessage = {
      msg_id: `tmp_${clientMsgId}`,
      client_msg_id: clientMsgId,
      conversation_id: convId,
      seq_id: Math.floor(lastSeq) + 0.001,
      sender: {
        id: user.value.id,
        username: user.value.username,
        display_name: user.value.display_name,
        avatar_color: user.value.avatar_color,
        user_type: 'human',
      },
      text: trimmed,
      blocks: trimmed ? [{ type: 'markdown', content: trimmed }] : [],
      mentions: plainMentions,
      reply_to: plainReply,
      attachments: plainAttachments,
      status: 'sending',
      server_ts: Date.now(),
    }

    // 1. Persist plain object to IndexedDB FIRST (so exiting conversation NEVER loses it!)
    try {
      await saveLocalMessage(user.value.id, tempMsg)
    } catch (err) {
      console.error('saveLocalMessage error:', err)
    }

    // 2. Push into reactive UI state
    pushLocalInMemory(tempMsg)

    // 3. Arm 12s ACK watchdog & dispatch via WS (auto-queued in Outbox if mobile socket is waking up!)
    armSendWatchdog(convId, clientMsgId)
    wsClient.send(
      'msg.send',
      {
        conversation_id: convId,
        client_msg_id: clientMsgId,
        text: trimmed,
        blocks: tempMsg.blocks,
        mentions: plainMentions,
        reply_to: plainReply,
        attachments: plainAttachments,
      },
      clientMsgId,
      true
    )
  }

  async function retryMessage(msg: LocalMessage) {
    if (!user.value) return
    const plain = toPlain(msg)
    plain.status = 'sending'
    plain.error_reason = undefined
    plain.server_ts = Date.now()

    await saveLocalMessage(user.value.id, plain)
    pushLocalInMemory(plain)

    armSendWatchdog(plain.conversation_id, plain.client_msg_id)
    wsClient.send(
      'msg.send',
      {
        conversation_id: plain.conversation_id,
        client_msg_id: plain.client_msg_id,
        text: plain.text,
        blocks: plain.blocks,
        mentions: plain.mentions || [],
        reply_to: plain.reply_to || null,
        attachments: plain.attachments || [],
      },
      plain.client_msg_id,
      true
    )
  }

  function sendTyping(convId: number, active = true) {
    wsClient.send('typing', { conversation_id: convId, active, action: 'typing' })
  }

  function abortActiveStream(convId: number, msgId: string) {
    wsClient.send('stream.abort', { conversation_id: convId, msg_id: msgId })
  }

  function recallMessage(msg: LocalMessage) {
    const conv = conversations.value.find((c) => c.id === msg.conversation_id)
    const isGroupAdmin = conv?.type === 'group' && (conv.role === 'owner' || conv.role === 'admin')
    if (!isGroupAdmin && Date.now() - msg.server_ts > 2 * 60 * 1000) {
      showToast('发送超过 2 分钟的消息无法撤回')
      return
    }
    const reqId = `recall_${msg.msg_id}`
    wsClient.send(
      'msg.recall',
      {
        conversation_id: msg.conversation_id,
        msg_id: msg.msg_id,
        seq_id: Math.floor(msg.seq_id),
      },
      reqId,
      true
    )
    void applyLocalRecall(msg.conversation_id, msg.msg_id)
  }

  async function removeLocalMessage(msg: LocalMessage) {
    if (!user.value) return
    const timer = sendWatchdogs.get(msg.client_msg_id)
    if (timer) {
      clearTimeout(timer)
      sendWatchdogs.delete(msg.client_msg_id)
    }
    await deleteLocalMessage(user.value.id, msg)
    const list = messagesByConv.value[msg.conversation_id]
    if (list) {
      messagesByConv.value[msg.conversation_id] = list.filter(
        (m) => m.msg_id !== msg.msg_id && (!msg.client_msg_id || m.client_msg_id !== msg.client_msg_id)
      )
      const latest = messagesByConv.value[msg.conversation_id].slice(-1)[0]
      if (latest) latestPreviewByConv.value[msg.conversation_id] = latest
      else delete latestPreviewByConv.value[msg.conversation_id]
    }
  }

  function invokeCardAction(
    convId: number,
    msgId: string,
    cardId: string,
    actionId: string,
    actionLabel: string
  ) {
    wsClient.send(
      'action.invoke',
      {
        conversation_id: convId,
        msg_id: msgId,
        card_id: cardId,
        action_id: actionId,
        action_label: actionLabel,
        payload: {},
      },
      makeUuidV4(),
      true
    )
  }

  async function uploadAndCacheFile(convId: number, file: File): Promise<AttachmentRef> {
    const att = await api.uploadTempFile(convId, file)
    if (user.value) {
      try {
        await saveLocalBlob(user.value.id, {
          file_id: att.file_id,
          conversation_id: convId,
          filename: att.filename,
          mime_type: att.mime_type,
          size_bytes: att.size_bytes,
          blob: file,
          saved_at: Date.now(),
        })
      } catch {
        // non-fatal if browser storage quota tight
      }
    }
    return toPlain(att)
  }

  async function ensureAttachmentBlob(convId: number, att: AttachmentRef): Promise<Blob> {
    if (!user.value) throw new Error('Not signed in')
    const cached = await getLocalBlob(user.value.id, att.file_id)
    if (cached) return cached.blob

    const blob = await api.fetchTempFileBlob(att.url)
    try {
      await saveLocalBlob(user.value.id, {
        file_id: att.file_id,
        conversation_id: convId,
        filename: att.filename,
        mime_type: att.mime_type,
        size_bytes: att.size_bytes,
        blob,
        saved_at: Date.now(),
      })
    } catch {
      // ignore quota
    }
    return blob
  }

  async function exportBackupFile(includeBlobs: boolean, onlyConvId?: number) {
    if (!user.value) return
    const archive = await exportLocalBackup(
      user.value.id,
      user.value.username,
      conversations.value,
      includeBlobs,
      onlyConvId
    )
    const json = JSON.stringify(archive, null, 2)
    const blob = new Blob([json], { type: 'application/json' })
    const url = URL.createObjectURL(blob)
    const a = document.createElement('a')
    const stamp = new Date().toISOString().slice(0, 19).replace(/[:T]/g, '-')
    const suffix = onlyConvId ? `chat-${onlyConvId}` : 'all'
    a.href = url
    a.download = `pancakeim-${user.value.username}-${suffix}-${stamp}.pancake.json`
    a.click()
    URL.revokeObjectURL(url)
    showToast(`已导出 ${archive.messages.length} 条本地记录`)
  }

  async function importBackupFile(file: File) {
    if (!user.value) return { importedMessages: 0, skippedDuplicates: 0, importedBlobs: 0 }
    const text = await file.text()
    const parsed = JSON.parse(text) as PancakeBackupArchive
    const allowedConvIds = new Set<number>(conversations.value.map((c) => c.id))
    const result = await importLocalBackup(user.value.id, allowedConvIds, parsed)

    const previews = await loadLatestPreviewMap(user.value.id)
    const previewObj: Record<number, LocalMessage> = {}
    previews.forEach((v, k) => {
      previewObj[k] = v
    })
    latestPreviewByConv.value = previewObj
    sortConversations()

    if (activeConversationId.value) {
      messagesByConv.value[activeConversationId.value] = await loadConversationMessages(
        user.value.id,
        activeConversationId.value,
        400
      )
    }
    showToast(`导入成功：新增 ${result.importedMessages} 条消息（跳过 ${result.skippedDuplicates} 条）`)
    return result
  }

  async function wipeLocalStorage(convId?: number) {
    if (!user.value) return
    await clearLocalHistory(user.value.id, convId)
    if (convId !== undefined) {
      messagesByConv.value[convId] = []
      delete latestPreviewByConv.value[convId]
      showToast('已清空该会话的本地记录')
    } else {
      messagesByConv.value = {}
      latestPreviewByConv.value = {}
      showToast('已清空所有本地聊天记录与缓存文件')
    }
  }

  async function fetchLocalStats() {
    if (!user.value) return { messageCount: 0, blobCount: 0, blobBytes: 0, estimatedJsonBytes: 0 }
    return getLocalStats(user.value.id)
  }

  async function searchLocal(query: string) {
    if (!user.value) return []
    return searchLocalMessages(user.value.id, query, 40)
  }

  function pushLocalInMemory(msg: LocalMessage) {
    const cid = msg.conversation_id
    if (!messagesByConv.value[cid]) {
      messagesByConv.value[cid] = []
    }
    const list = messagesByConv.value[cid]
    const idx = list.findIndex(
      (m) => m.msg_id === msg.msg_id || (msg.client_msg_id && m.client_msg_id === msg.client_msg_id)
    )
    if (idx >= 0) {
      list[idx] = msg
    } else {
      list.push(msg)
      list.sort((a, b) => (a.seq_id !== b.seq_id ? a.seq_id - b.seq_id : a.server_ts - b.server_ts))
    }
    latestPreviewByConv.value[cid] = msg
    sortConversations()
  }

  async function applyIncomingCanonical(raw: any, markUnread: boolean) {
    if (!user.value || !raw?.msg_id) return
    const clientCid = String(raw.client_msg_id || raw.msg_id)
    const timer = sendWatchdogs.get(clientCid)
    if (timer) {
      clearTimeout(timer)
      sendWatchdogs.delete(clientCid)
    }

    const msg: LocalMessage = {
      msg_id: String(raw.msg_id),
      client_msg_id: clientCid,
      conversation_id: Number(raw.conversation_id),
      seq_id: Number(raw.seq_id || 0),
      sender: toPlain(raw.sender),
      text: raw.text || '',
      blocks: Array.isArray(raw.blocks) ? toPlain(raw.blocks) : [],
      mentions: Array.isArray(raw.mentions) ? toPlain(raw.mentions) : [],
      reply_to: raw.reply_to ? toPlain(raw.reply_to) : null,
      attachments: Array.isArray(raw.attachments) ? toPlain(raw.attachments) : [],
      status: raw.status || 'final',
      server_ts: Number(raw.server_ts || Date.now()),
    }

    if (!conversations.value.some((c) => c.id === msg.conversation_id)) {
      refreshConversations().catch(() => {})
    }

    await saveLocalMessage(user.value.id, msg)
    if (messagesByConv.value[msg.conversation_id] || activeConversationId.value === msg.conversation_id) {
      pushLocalInMemory(msg)
    } else {
      latestPreviewByConv.value[msg.conversation_id] = msg
      sortConversations()
    }

    if (
      markUnread &&
      msg.sender?.id !== user.value.id &&
      activeConversationId.value !== msg.conversation_id
    ) {
      unreadByConv.value[msg.conversation_id] = (unreadByConv.value[msg.conversation_id] || 0) + 1
    } else if (activeConversationId.value === msg.conversation_id && msg.sender?.id !== user.value.id) {
      wsClient.send('read.ack', { conversation_id: msg.conversation_id, last_read_seq: msg.seq_id })
    }

    if (msg.attachments && msg.attachments.length > 0) {
      for (const att of msg.attachments) {
        if (att.mime_type.startsWith('image/') && att.size_bytes <= 5 * 1024 * 1024) {
          ensureAttachmentBlob(msg.conversation_id, att).catch(() => {})
        }
      }
    }
  }

  async function applyLocalRecall(convId: number, msgId: string) {
    const list = messagesByConv.value[convId]
    if (list) {
      const target = list.find((m) => m.msg_id === msgId)
      if (target) {
        target.status = 'recalled'
        target.text = '该消息已撤回'
        target.blocks = []
        target.attachments = []
        if (user.value) await saveLocalMessage(user.value.id, target)
      }
    }
  }

  async function applyActionUpdate(data: any) {
    const convId = Number(data.conversation_id)
    const list = messagesByConv.value[convId]
    const updateMsg = async (target: LocalMessage) => {
      target.blocks = target.blocks.map((b: any) => {
        if (b.type === 'interactive_card' && b.card_id === data.card_id) {
          const updated: InteractiveCardBlock = {
            ...b,
            state: 'resolved',
            selected_action_id: data.action_id,
            selected_action_label: data.action_label || data.action_id,
            actor_name: data.actor?.display_name || '成员',
            resolved_at: data.server_ts || Date.now(),
          }
          return updated
        }
        return b
      })
      if (user.value) await saveLocalMessage(user.value.id, target)
    }

    if (list) {
      const found = list.find((m) => m.msg_id === data.msg_id)
      if (found) await updateMsg(found)
    } else if (user.value) {
      const db = openUserDb(user.value.id)
      const stored = await db.messages.where('msg_id').equals(data.msg_id).first()
      if (stored) await updateMsg(stored)
    }
  }

  function bindWsEvents() {
    wsClient.onStatusChange = (status, rtt) => {
      wsStatus.value = status
      if (rtt !== undefined) wsRttMs.value = rtt
    }

    wsClient.onEvent = async (env: WsEnvelope) => {
      switch (env.op) {
        case 'auth.ok': {
          const next = new Set<number>()
          for (const id of env.data.online_users || []) next.add(Number(id))
          for (const id of env.data.online_bots || []) next.add(Number(id))
          onlineUserIds.value = next
          break
        }
        case 'error': {
          const errMsg = env.data?.message || '操作失败'
          if (env.req_id) {
            // Find which conversation holds this client_msg_id
            let foundConvId: number | null = null
            for (const [cid, list] of Object.entries(messagesByConv.value)) {
              if (list.some((m) => m.client_msg_id === env.req_id)) {
                foundConvId = Number(cid)
                break
              }
            }
            if (foundConvId !== null) {
              await markMessageFailed(foundConvId, env.req_id, errMsg)
              break
            }
          }
          showToast(errMsg)
          break
        }
        case 'presence': {
          const next = new Set(onlineUserIds.value)
          const uid = Number(env.data.user_id)
          if (env.data.online) next.add(uid)
          else next.delete(uid)
          onlineUserIds.value = next
          break
        }
        case 'conv.updated': {
          await refreshConversations()
          break
        }
        case 'friend.updated': {
          await Promise.all([refreshFriends(), refreshConversations()])
          if (env.data?.event === 'friend.request') {
            showToast(`收到来自 ${env.data?.from_user?.display_name || '新朋友'} 的好友申请`)
          } else if (env.data?.event === 'friend.accepted') {
            showToast('好友验证已通过，可以开始聊天了')
          }
          break
        }
        case 'msg.ack': {
          await applyIncomingCanonical(env.data, false)
          break
        }
        case 'msg.push': {
          const inboxId = env.data?._inbox_id
          await applyIncomingCanonical(env.data, true)
          if (inboxId) wsClient.queueInboxAck(inboxId)
          break
        }
        case 'inbox.batch': {
          const items = env.data?.items || []
          for (const item of items) {
            const ev = item.event
            if (ev?.kind === 'msg.push') {
              await applyIncomingCanonical(ev.data, true)
            } else if (ev?.kind === 'msg.recall') {
              await applyLocalRecall(Number(ev.data.conversation_id), ev.data.msg_id)
            } else if (ev?.kind === 'action.update') {
              await applyActionUpdate(ev.data)
            }
            if (item.inbox_id) wsClient.queueInboxAck(item.inbox_id)
          }
          break
        }
        case 'stream.start': {
          const d = env.data
          const streamMsg: LocalMessage = {
            msg_id: d.msg_id,
            client_msg_id: d.msg_id,
            conversation_id: Number(d.conversation_id),
            seq_id: Number(d.seq_id || 0),
            sender: d.sender,
            text: '',
            blocks: [],
            mentions: [],
            reply_to: d.reply_to || null,
            status: 'streaming',
            server_ts: Number(d.server_ts || Date.now()),
            model: d.model,
          }
          pushLocalInMemory(streamMsg)
          break
        }
        case 'stream.delta': {
          const { conversation_id, msg_id, block_type, delta } = env.data
          const list = messagesByConv.value[Number(conversation_id)]
          const target = list?.find((m) => m.msg_id === msg_id)
          if (!target) break
          if (block_type === 'thinking') {
            let tb = target.blocks.find((b: any) => b.type === 'thinking') as any
            if (!tb) {
              tb = { type: 'thinking', status: 'running', content: '' }
              target.blocks.unshift(tb)
            }
            tb.content += delta
          } else {
            target.text += delta
            let mb = [...target.blocks].reverse().find((b: any) => b.type === 'markdown') as any
            if (!mb) {
              mb = { type: 'markdown', content: '' }
              target.blocks.push(mb)
            }
            mb.content += delta
          }
          break
        }
        case 'stream.block': {
          const { conversation_id, msg_id, block } = env.data
          const list = messagesByConv.value[Number(conversation_id)]
          const target = list?.find((m) => m.msg_id === msg_id)
          if (!target || !block) break

          const matchKey = block.call_id || block.card_id
          if (matchKey) {
            const idx = target.blocks.findIndex(
              (b: any) => b.call_id === matchKey || b.card_id === matchKey
            )
            if (idx >= 0) target.blocks[idx] = block
            else {
              const mdIdx = target.blocks.findIndex((b: any) => b.type === 'markdown')
              if (block.type === 'tool_call' && mdIdx >= 0) {
                target.blocks.splice(mdIdx, 0, block)
              } else {
                target.blocks.push(block)
              }
            }
          } else if (block.type === 'thinking') {
            const idx = target.blocks.findIndex((b: any) => b.type === 'thinking')
            if (idx >= 0) target.blocks[idx] = block
            else target.blocks.unshift(block)
          } else {
            target.blocks.push(block as MessageBlock)
          }
          break
        }
        case 'stream.done': {
          const d = env.data
          if (d?.message) {
            const finalMsg: LocalMessage = {
              ...d.message,
              status: d.status || 'final',
              duration_ms: d.duration_ms,
              usage: d.usage,
            }
            await applyIncomingCanonical(finalMsg, true)
          }
          if (d?._inbox_id) wsClient.queueInboxAck(d._inbox_id)
          break
        }
        case 'action.update': {
          await applyActionUpdate(env.data)
          if (env.data?._inbox_id) wsClient.queueInboxAck(env.data._inbox_id)
          break
        }
        case 'msg.recall': {
          await applyLocalRecall(Number(env.data.conversation_id), env.data.msg_id)
          if (env.data?._inbox_id) wsClient.queueInboxAck(env.data._inbox_id)
          break
        }
        case 'typing': {
          const cid = Number(env.data.conversation_id)
          if (env.data.active) {
            typingByConv.value[cid] = {
              userId: Number(env.data.user_id),
              name: env.data.display_name,
              action: env.data.action || 'typing',
              expiresAt: Date.now() + 4500,
            }
            window.setTimeout(() => {
              const cur = typingByConv.value[cid]
              if (cur && cur.expiresAt <= Date.now()) {
                delete typingByConv.value[cid]
              }
            }, 4600)
          } else {
            delete typingByConv.value[cid]
          }
          break
        }
        case 'read.ack': {
          const cid = Number(env.data.conversation_id)
          const seq = Number(env.data.last_read_seq || 0)
          if (seq > (readCursorByConv.value[cid] || 0)) {
            readCursorByConv.value[cid] = seq
          }
          break
        }
      }
    }
  }

  return {
    user,
    accessToken,
    wsStatus,
    wsRttMs,
    conversations,
    activeConversationId,
    activeConversation,
    activeMessages,
    activeStreamingMsg,
    messagesByConv,
    latestPreviewByConv,
    unreadByConv,
    readCursorByConv,
    friends,
    incomingRequests,
    outgoingRequests,
    pendingScanQr,
    onlineUserIds,
    typingByConv,
    myBots,
    publicBots,
    theme,
    toastMessage,
    showToast,
    applyTheme,
    isOnline,
    bootstrap,
    login,
    register,
    logout,
    refreshConversations,
    refreshFriends,
    refreshBots,
    selectConversation,
    sendFriendRequest,
    acceptFriendRequest,
    rejectFriendRequest,
    removeFriend,
    startDirectChat,
    createGroupChat,
    inviteMembersToGroup,
    togglePin,
    upsertConversation,
    sendMessage,
    retryMessage,
    sendTyping,
    abortActiveStream,
    recallMessage,
    removeLocalMessage,
    invokeCardAction,
    uploadAndCacheFile,
    ensureAttachmentBlob,
    exportBackupFile,
    importBackupFile,
    wipeLocalStorage,
    fetchLocalStats,
    searchLocal,
  }
})
