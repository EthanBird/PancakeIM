export interface BotCommand {
  command: string
  description: string
}

export interface UserProfile {
  id: number
  username: string
  display_name: string
  avatar_color: string
  bio?: string | null
  user_type: 'human' | 'bot'
  role?: string
  is_friend?: boolean
  relation?: 'friends' | 'outgoing' | 'incoming' | 'none' | 'bot'
  remark?: string | null
  friend_since?: string
  direct_conversation_id?: number | null
  online?: boolean
  bot_owner_id?: number | null
  bot_description?: string | null
  bot_commands?: BotCommand[]
  bot_capabilities?: string[]
  bot_is_public?: boolean
  bot_token_prefix?: string | null
}

export interface FriendRequestItem {
  id: number
  from_user?: UserProfile
  to_user?: UserProfile
  message?: string | null
  source: 'search' | 'qrcode' | string
  status: 'pending' | 'accepted' | 'rejected'
  created_at: string
}

export interface Conversation {
  id: number
  type: 'direct' | 'group'
  title: string
  avatar_color: string
  peer?: UserProfile | null
  members: UserProfile[]
  pinned: boolean
  muted: boolean
  role: string
  has_bot: boolean
  created_at?: string
  updated_at?: string
}

export interface ReplyRef {
  msg_id: string
  seq_id: number
  sender_name: string
  preview: string
}

export interface AttachmentRef {
  file_id: string
  filename: string
  mime_type: string
  size_bytes: number
  url: string
  expires_at?: string
}

export interface ThinkingBlock {
  type: 'thinking'
  status: 'running' | 'done'
  duration_ms?: number
  content: string
}

export interface ToolCallBlock {
  type: 'tool_call'
  call_id: string
  name: string
  status: 'running' | 'success' | 'error'
  duration_ms?: number
  input?: unknown
  output_summary?: string
  output?: unknown
}

export interface InteractiveCardAction {
  id: string
  label: string
  style?: 'primary' | 'secondary' | 'destructive'
}

export interface InteractiveCardBlock {
  type: 'interactive_card'
  card_id: string
  title: string
  description?: string
  state: 'pending' | 'resolved'
  selected_action_id?: string
  selected_action_label?: string
  actor_name?: string
  resolved_at?: number
  actions: InteractiveCardAction[]
}

export interface MarkdownBlock {
  type: 'markdown'
  content: string
}

export type MessageBlock =
  | ThinkingBlock
  | ToolCallBlock
  | InteractiveCardBlock
  | MarkdownBlock
  | Record<string, unknown>

export interface SenderSummary {
  id: number
  username: string
  display_name: string
  avatar_color: string
  user_type: 'human' | 'bot' | string
}

export interface LocalMessage {
  localId?: number
  msg_id: string
  client_msg_id: string
  conversation_id: number
  seq_id: number
  sender: SenderSummary
  text: string
  blocks: MessageBlock[]
  mentions: number[]
  reply_to?: ReplyRef | null
  attachments?: AttachmentRef[]
  status: 'sending' | 'streaming' | 'final' | 'aborted' | 'recalled' | 'failed'
  error_reason?: string
  server_ts: number
  model?: string
  duration_ms?: number
  usage?: Record<string, unknown>
}

export interface LocalBlobRecord {
  file_id: string
  conversation_id: number
  filename: string
  mime_type: string
  size_bytes: number
  blob: Blob
  saved_at: number
}

export interface PancakeBackupArchive {
  format: 'pancakeim-backup'
  version: 1
  exported_at: string
  owner_username: string
  scope: 'all' | 'conversation'
  conversations: Array<{
    id: number
    type: string
    title: string
  }>
  messages: LocalMessage[]
  blobs?: Array<{
    file_id: string
    conversation_id: number
    filename: string
    mime_type: string
    size_bytes: number
    data_base64: string
  }>
}
