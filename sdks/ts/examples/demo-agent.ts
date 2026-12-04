import { PancakeBot } from '../src/index.ts'

const server = process.env.PANCAKE_SERVER || 'http://127.0.0.1:9000'
const token = process.env.PANCAKE_BOT_TOKEN || ''

if (!token) {
  console.error('Please set PANCAKE_BOT_TOKEN')
  process.exit(1)
}

const bot = new PancakeBot({ server, token })

bot.onMessage(async (ctx) => {
  const s = await ctx.startStream({ model: 'local-ts-agent' })
  s.thinking(`Analyzing message from @${ctx.senderUsername}...`)
  await new Promise((r) => setTimeout(r, 250))

  const text = `Hello **${ctx.senderName}** from Node.js / TypeScript Agent!\n\nYou said: \`${ctx.text}\``
  for (const ch of text) {
    if (s.aborted) break
    s.delta(ch)
    await new Promise((r) => setTimeout(r, 15))
  }
  s.done()
})

bot.onAction((ctx) => {
  ctx.reply(`Action **${ctx.actionLabel}** confirmed by ${ctx.actorName}.`)
})

bot.connect()
