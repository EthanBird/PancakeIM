import Dexie, { type Table } from 'dexie'
import type { Conversation, LocalBlobRecord, LocalMessage, PancakeBackupArchive } from '@/types/im'

class PancakeLocalDatabase extends Dexie {
  messages!: Table<LocalMessage, number>
  blobs!: Table<LocalBlobRecord, string>
  meta!: Table<{ key: string; value: unknown }, string>

  constructor(userId: number) {
    super(`PancakeIM_u_${userId}`)
    this.version(1).stores({
      messages: '++localId, &msg_id, client_msg_id, [conversation_id+seq_id], [conversation_id+server_ts], conversation_id, server_ts',
      blobs: '&file_id, conversation_id, saved_at',
      meta: '&key',
    })
  }
}

let activeDb: PancakeLocalDatabase | null = null
let activeUserId: number | null = null

/**
 * Strip all Vue reactive Proxies before passing objects into IndexedDB.
 * Passing a Vue Proxy directly to IDB throws DataCloneError!
 */
export function toPlain<T>(value: T): T {
  return JSON.parse(JSON.stringify(value)) as T
}

export function openUserDb(userId: number): PancakeLocalDatabase {
  if (activeDb && activeUserId === userId) {
    return activeDb
  }
  if (activeDb) {
    activeDb.close()
  }
  activeUserId = userId
  activeDb = new PancakeLocalDatabase(userId)
  return activeDb
}

export function closeUserDb() {
  if (activeDb) {
    activeDb.close()
    activeDb = null
    activeUserId = null
  }
}

export async function saveLocalMessage(userId: number, rawMsg: LocalMessage): Promise<void> {
  const db = openUserDb(userId)
  const msg = toPlain(rawMsg)
  delete msg.localId

  if (msg.client_msg_id) {
    const byClient = await db.messages.where('client_msg_id').equals(msg.client_msg_id).first()
    if (byClient && byClient.localId !== undefined) {
      await db.messages.put({ ...msg, localId: byClient.localId })
      return
    }
  }
  const byMsg = await db.messages.where('msg_id').equals(msg.msg_id).first()
  if (byMsg && byMsg.localId !== undefined) {
    await db.messages.put({ ...msg, localId: byMsg.localId })
    return
  }
  await db.messages.add(msg)
}

/**
 * On cold start, mark any stale `sending` messages older than 15s as `failed`
 * so the user sees them persisted and can one-tap retry.
 */
export async function recoverStaleSendingMessages(userId: number): Promise<void> {
  const db = openUserDb(userId)
  const cutoff = Date.now() - 15_000
  const all = await db.messages.toArray()
  for (const m of all) {
    if (m.status === 'sending' && m.server_ts < cutoff && m.localId !== undefined) {
      await db.messages.update(m.localId, {
        status: 'failed',
        error_reason: '连接中断未收到回执，点击可重发',
      })
    }
  }
}

export async function loadConversationMessages(userId: number, convId: number, limit = 300): Promise<LocalMessage[]> {
  const db = openUserDb(userId)
  const rows = await db.messages
    .where('conversation_id')
    .equals(convId)
    .sortBy('server_ts')
  rows.sort((a, b) => {
    if (a.seq_id !== b.seq_id) return a.seq_id - b.seq_id
    return a.server_ts - b.server_ts
  })
  return rows.length > limit ? rows.slice(rows.length - limit) : rows
}

export async function loadLatestPreviewMap(userId: number): Promise<Map<number, LocalMessage>> {
  const db = openUserDb(userId)
  const all = await db.messages.toArray()
  const map = new Map<number, LocalMessage>()
  for (const m of all) {
    const prev = map.get(m.conversation_id)
    if (!prev || m.server_ts >= prev.server_ts) {
      map.set(m.conversation_id, m)
    }
  }
  return map
}

export async function searchLocalMessages(userId: number, query: string, limit = 40): Promise<LocalMessage[]> {
  const q = query.trim().toLowerCase()
  if (!q) return []
  const db = openUserDb(userId)
  const matched: LocalMessage[] = []
  await db.messages.orderBy('server_ts').reverse().each((m) => {
    if (matched.length >= limit) return
    if (m.status === 'recalled') return
    const textHit = m.text?.toLowerCase().includes(q)
    const senderHit = m.sender?.display_name?.toLowerCase().includes(q)
    if (textHit || senderHit) {
      matched.push(m)
    }
  })
  return matched
}

export async function saveLocalBlob(userId: number, rec: LocalBlobRecord): Promise<void> {
  const db = openUserDb(userId)
  await db.blobs.put({
    file_id: String(rec.file_id),
    conversation_id: Number(rec.conversation_id),
    filename: String(rec.filename),
    mime_type: String(rec.mime_type),
    size_bytes: Number(rec.size_bytes),
    blob: rec.blob,
    saved_at: Number(rec.saved_at),
  })
}

export async function getLocalBlob(userId: number, fileId: string): Promise<LocalBlobRecord | undefined> {
  const db = openUserDb(userId)
  return db.blobs.get(fileId)
}

export async function getLocalStats(userId: number): Promise<{
  messageCount: number
  blobCount: number
  blobBytes: number
  estimatedJsonBytes: number
}> {
  const db = openUserDb(userId)
  const [msgs, blobs] = await Promise.all([db.messages.toArray(), db.blobs.toArray()])
  const blobBytes = blobs.reduce((acc, b) => acc + (b.size_bytes || b.blob.size || 0), 0)
  const estimatedJsonBytes = new Blob([JSON.stringify(msgs)]).size
  return {
    messageCount: msgs.length,
    blobCount: blobs.length,
    blobBytes,
    estimatedJsonBytes,
  }
}

export async function deleteLocalMessage(userId: number, msg: { msg_id: string; client_msg_id?: string }): Promise<void> {
  const db = openUserDb(userId)
  if (msg.client_msg_id) {
    await db.messages.where('client_msg_id').equals(msg.client_msg_id).delete()
  }
  await db.messages.where('msg_id').equals(msg.msg_id).delete()
}

export async function clearLocalHistory(userId: number, convId?: number): Promise<void> {
  const db = openUserDb(userId)
  if (convId !== undefined) {
    await db.messages.where('conversation_id').equals(convId).delete()
    await db.blobs.where('conversation_id').equals(convId).delete()
  } else {
    await db.messages.clear()
    await db.blobs.clear()
  }
}

function blobToBase64(blob: Blob): Promise<string> {
  return new Promise((resolve, reject) => {
    const reader = new FileReader()
    reader.onloadend = () => {
      const res = String(reader.result || '')
      const idx = res.indexOf(',')
      resolve(idx >= 0 ? res.slice(idx + 1) : res)
    }
    reader.onerror = reject
    reader.readAsDataURL(blob)
  })
}

function base64ToBlob(b64: string, mimeType: string): Blob {
  const binary = atob(b64)
  const len = binary.length
  const bytes = new Uint8Array(len)
  for (let i = 0; i < len; i++) {
    bytes[i] = binary.charCodeAt(i)
  }
  return new Blob([bytes], { type: mimeType })
}

export async function exportLocalBackup(
  userId: number,
  ownerUsername: string,
  conversations: Conversation[],
  includeBlobs: boolean,
  onlyConversationId?: number
): Promise<PancakeBackupArchive> {
  const db = openUserDb(userId)
  const messages =
    onlyConversationId !== undefined
      ? await db.messages.where('conversation_id').equals(onlyConversationId).sortBy('server_ts')
      : await db.messages.orderBy('server_ts').toArray()

  const cleanMessages = messages.map(({ localId: _ignored, ...rest }) => toPlain(rest))

  let encodedBlobs: PancakeBackupArchive['blobs'] = undefined
  if (includeBlobs) {
    const rawBlobs =
      onlyConversationId !== undefined
        ? await db.blobs.where('conversation_id').equals(onlyConversationId).toArray()
        : await db.blobs.toArray()

    encodedBlobs = []
    for (const b of rawBlobs) {
      encodedBlobs.push({
        file_id: b.file_id,
        conversation_id: b.conversation_id,
        filename: b.filename,
        mime_type: b.mime_type,
        size_bytes: b.size_bytes,
        data_base64: await blobToBase64(b.blob),
      })
    }
  }

  const convSummary = conversations
    .filter((c) => onlyConversationId === undefined || c.id === onlyConversationId)
    .map((c) => ({ id: c.id, type: c.type, title: c.title }))

  return {
    format: 'pancakeim-backup',
    version: 1,
    exported_at: new Date().toISOString(),
    owner_username: ownerUsername,
    scope: onlyConversationId !== undefined ? 'conversation' : 'all',
    conversations: convSummary,
    messages: cleanMessages,
    blobs: encodedBlobs,
  }
}

export async function importLocalBackup(
  userId: number,
  allowedConvIds: Set<number>,
  archive: PancakeBackupArchive
): Promise<{ importedMessages: number; skippedDuplicates: number; importedBlobs: number }> {
  if (!archive || archive.format !== 'pancakeim-backup' || !Array.isArray(archive.messages)) {
    throw new Error('无效的 PancakeIM 备份文件格式')
  }

  const db = openUserDb(userId)
  let importedMessages = 0
  let skippedDuplicates = 0

  for (const m of archive.messages) {
    if (!m.msg_id || !m.conversation_id) continue
    // Boundary safety: only import messages belonging to conversations the user is a member of (if conv list non-empty)
    if (allowedConvIds.size > 0 && !allowedConvIds.has(Number(m.conversation_id))) {
      skippedDuplicates++
      continue
    }
    const exists = await db.messages.where('msg_id').equals(String(m.msg_id)).first()
    if (exists) {
      skippedDuplicates++
      continue
    }
    const clean = toPlain(m)
    delete clean.localId
    await db.messages.add(clean)
    importedMessages++
  }

  let importedBlobs = 0
  if (Array.isArray(archive.blobs)) {
    for (const b of archive.blobs) {
      if (!b.file_id || !b.data_base64) continue
      if (allowedConvIds.size > 0 && !allowedConvIds.has(Number(b.conversation_id))) continue
      const exists = await db.blobs.get(b.file_id)
      if (!exists) {
        await db.blobs.put({
          file_id: String(b.file_id),
          conversation_id: Number(b.conversation_id),
          filename: String(b.filename || 'file'),
          mime_type: String(b.mime_type || 'application/octet-stream'),
          size_bytes: Number(b.size_bytes || 0),
          blob: base64ToBlob(b.data_base64, b.mime_type || 'application/octet-stream'),
          saved_at: Date.now(),
        })
        importedBlobs++
      }
    }
  }

  return { importedMessages, skippedDuplicates, importedBlobs }
}
