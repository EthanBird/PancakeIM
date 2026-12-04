import type { AttachmentRef, Conversation, FriendRequestItem, UserProfile } from '@/types/im'

const ACCESS_KEY = 'pancake_access_token'
const REFRESH_KEY = 'pancake_refresh_token'
const USER_KEY = 'pancake_user'
const DEVICE_KEY = 'pancake_device_id'

export function getDeviceId(): string {
  let id = localStorage.getItem(DEVICE_KEY)
  if (!id) {
    id = 'web_' + Math.random().toString(36).slice(2) + Date.now().toString(36)
    localStorage.setItem(DEVICE_KEY, id)
  }
  return id
}

export function getStoredSession(): {
  accessToken: string | null
  refreshToken: string | null
  user: UserProfile | null
} {
  try {
    const rawUser = localStorage.getItem(USER_KEY)
    return {
      accessToken: localStorage.getItem(ACCESS_KEY),
      refreshToken: localStorage.getItem(REFRESH_KEY),
      user: rawUser ? (JSON.parse(rawUser) as UserProfile) : null,
    }
  } catch {
    return { accessToken: null, refreshToken: null, user: null }
  }
}

export function saveStoredSession(
  accessToken: string,
  refreshToken: string | null,
  user: UserProfile
) {
  localStorage.setItem(ACCESS_KEY, accessToken)
  if (refreshToken) localStorage.setItem(REFRESH_KEY, refreshToken)
  localStorage.setItem(USER_KEY, JSON.stringify(user))
}

export function clearStoredSession() {
  localStorage.removeItem(ACCESS_KEY)
  localStorage.removeItem(REFRESH_KEY)
  localStorage.removeItem(USER_KEY)
}

let refreshPromise: Promise<string | null> | null = null

async function tryRefreshToken(): Promise<string | null> {
  if (refreshPromise) return refreshPromise
  const { refreshToken } = getStoredSession()
  if (!refreshToken) return null

  refreshPromise = (async () => {
    try {
      const res = await fetch('/api/v1/auth/refresh', {
        method: 'POST',
        headers: { 'Content-Type': 'application/json', Accept: 'application/json' },
        body: JSON.stringify({ refresh_token: refreshToken, device_id: getDeviceId() }),
      })
      if (!res.ok) return null
      const data = await res.json()
      saveStoredSession(data.access_token, data.refresh_token, data.user)
      return data.access_token as string
    } catch {
      return null
    } finally {
      refreshPromise = null
    }
  })()

  return refreshPromise
}

async function request<T>(path: string, init: RequestInit = {}, retryAuth = true): Promise<T> {
  const { accessToken } = getStoredSession()
  const headers = new Headers(init.headers || {})
  headers.set('Accept', 'application/json')
  if (!(init.body instanceof FormData) && !headers.has('Content-Type')) {
    headers.set('Content-Type', 'application/json')
  }
  if (accessToken) {
    headers.set('Authorization', `Bearer ${accessToken}`)
  }

  const res = await fetch(path, { ...init, headers })

  if (res.status === 401 && retryAuth) {
    const newTok = await tryRefreshToken()
    if (newTok) {
      return request<T>(path, init, false)
    }
  }

  const text = await res.text()
  let json: any = {}
  try {
    json = text ? JSON.parse(text) : {}
  } catch {
    json = { message: `请求异常 (${res.status})` }
  }
  if (!res.ok) {
    const firstErr =
      json?.errors && typeof json.errors === 'object'
        ? (Object.values(json.errors)[0] as string[])?.[0]
        : null
    throw new Error(firstErr || json?.message || `请求失败 (${res.status})`)
  }
  return json as T
}

export interface AuthResponse {
  user: UserProfile
  access_token: string
  refresh_token: string
  expires_in: number
}

export const api = {
  register(payload: {
    username: string
    display_name: string
    email?: string
    password: string
  }): Promise<AuthResponse> {
    return request('/api/v1/auth/register', {
      method: 'POST',
      body: JSON.stringify({ ...payload, device_id: getDeviceId() }),
    }, false)
  },

  login(payload: { account: string; password: string }): Promise<AuthResponse> {
    return request('/api/v1/auth/login', {
      method: 'POST',
      body: JSON.stringify({ ...payload, device_id: getDeviceId() }),
    }, false)
  },

  logout(): Promise<{ ok: boolean }> {
    const { refreshToken } = getStoredSession()
    return request('/api/v1/auth/logout', {
      method: 'POST',
      body: JSON.stringify({ refresh_token: refreshToken }),
    }, false)
  },

  me(): Promise<{ user: UserProfile }> {
    return request('/api/v1/auth/me')
  },

  updateMe(payload: { display_name?: string; bio?: string; avatar_color?: string }) {
    return request<{ user: UserProfile; access_token: string }>('/api/v1/auth/me', {
      method: 'PATCH',
      body: JSON.stringify(payload),
    })
  },

  searchUsers(q: string, type?: 'human' | 'bot'): Promise<{ users: UserProfile[] }> {
    const params = new URLSearchParams()
    if (q) params.set('q', q)
    if (type) params.set('type', type)
    return request(`/api/v1/users/search?${params.toString()}`)
  },

  // --- Friends & QR Code API ---
  listFriends(): Promise<{
    friends: UserProfile[]
    incoming_requests: FriendRequestItem[]
    outgoing_requests: FriendRequestItem[]
  }> {
    return request('/api/v1/friends')
  },

  getMyQrCode(): Promise<{ qr_code: string; qr_uri: string }> {
    return request('/api/v1/friends/qrcode')
  },

  resetMyQrCode(): Promise<{ qr_code: string; qr_uri: string }> {
    return request('/api/v1/friends/qrcode/reset', { method: 'POST' })
  },

  previewQrCode(raw: string): Promise<{
    user: UserProfile
    is_friend: boolean
    is_self: boolean
    qr_code: string
  }> {
    return request('/api/v1/friends/qrcode/preview', {
      method: 'POST',
      body: JSON.stringify({ raw }),
    })
  },

  sendFriendRequest(payload: {
    target_user_id?: number
    qr_code?: string
    message?: string
  }): Promise<{
    status: 'pending' | 'accepted' | 'already_friends'
    request_id?: number
    conversation?: Conversation
    message: string
  }> {
    return request('/api/v1/friends/requests', {
      method: 'POST',
      body: JSON.stringify(payload),
    })
  },

  acceptFriendRequest(reqId: number): Promise<{ ok: boolean; conversation: Conversation }> {
    return request(`/api/v1/friends/requests/${reqId}/accept`, { method: 'POST' })
  },

  rejectFriendRequest(reqId: number): Promise<{ ok: boolean }> {
    return request(`/api/v1/friends/requests/${reqId}/reject`, { method: 'POST' })
  },

  removeFriend(friendId: number): Promise<{ ok: boolean }> {
    return request(`/api/v1/friends/${friendId}`, { method: 'DELETE' })
  },

  // --- Conversations ---
  listConversations(): Promise<{ conversations: Conversation[] }> {
    return request('/api/v1/conversations')
  },

  createDirect(target_user_id: number): Promise<{ conversation: Conversation }> {
    return request('/api/v1/conversations/direct', {
      method: 'POST',
      body: JSON.stringify({ target_user_id }),
    })
  },

  createGroup(title: string, member_ids: number[]): Promise<{ conversation: Conversation }> {
    return request('/api/v1/conversations/group', {
      method: 'POST',
      body: JSON.stringify({ title, member_ids }),
    })
  },

  addMembers(conversationId: number, user_ids: number[]): Promise<{ conversation: Conversation }> {
    return request(`/api/v1/conversations/${conversationId}/members`, {
      method: 'POST',
      body: JSON.stringify({ user_ids }),
    })
  },

  removeMember(conversationId: number, memberId: number): Promise<{ ok: boolean; conversation: Conversation | null }> {
    return request(`/api/v1/conversations/${conversationId}/members/${memberId}`, {
      method: 'DELETE',
    })
  },

  updateConvPrefs(conversationId: number, prefs: { pinned?: boolean; muted?: boolean }) {
    return request(`/api/v1/conversations/${conversationId}/preferences`, {
      method: 'PATCH',
      body: JSON.stringify(prefs),
    })
  },

  // --- Local AI Agent Studio ---
  listBots(): Promise<{ my_bots: UserProfile[]; public_bots: UserProfile[] }> {
    return request('/api/v1/bots')
  },

  createBot(payload: {
    username: string
    display_name: string
    bot_description?: string
    avatar_color?: string
    bot_is_public?: boolean
  }): Promise<{ bot: UserProfile; bot_token: string; conversation: Conversation }> {
    return request('/api/v1/bots', {
      method: 'POST',
      body: JSON.stringify(payload),
    })
  },

  updateBot(
    id: number,
    payload: {
      display_name?: string
      bot_description?: string
      bot_is_public?: boolean
      avatar_color?: string
    }
  ): Promise<{ bot: UserProfile }> {
    return request(`/api/v1/bots/${id}`, {
      method: 'PATCH',
      body: JSON.stringify(payload),
    })
  },

  rotateBotToken(id: number): Promise<{ bot: UserProfile; bot_token: string }> {
    return request(`/api/v1/bots/${id}/rotate-token`, { method: 'POST' })
  },

  deleteBot(id: number): Promise<{ ok: boolean }> {
    return request(`/api/v1/bots/${id}`, { method: 'DELETE' })
  },

  async uploadTempFile(conversationId: number, file: File): Promise<AttachmentRef> {
    const form = new FormData()
    form.append('conversation_id', String(conversationId))
    form.append('file', file)
    return request<AttachmentRef>('/api/v1/files/upload', {
      method: 'POST',
      body: form,
    })
  },

  async fetchTempFileBlob(url: string): Promise<Blob> {
    const { accessToken } = getStoredSession()
    const res = await fetch(url, {
      headers: accessToken ? { Authorization: `Bearer ${accessToken}` } : {},
    })
    if (!res.ok) {
      throw new Error(res.status === 410 ? '服务端临时文件已过期清理' : `下载失败 (${res.status})`)
    }
    return res.blob()
  },
}
