import type { Plugin } from 'vite'
import { discovery, instructions, introduction, quickstarts, tasks, verification } from '../src/agents/content.ts'

// SolidBase emits a Markdown copy of each guide. Keep its index in sync with those files.
export function agentIndex(siteUrl: string): Plugin {
  const url = (path: string) => new URL(path, siteUrl).href
  const overview = [
    '# Terma',
    `> ${introduction}`,
    `Read the [skill](${url('/skills/terma/SKILL.md')}) or [download it with its references](${url('/skills/terma.tar.gz')}).`,
    '## Project instructions',
    instructions,
    '## Try one session',
    `Use either interface after [installing Terma](${url('/docs/install.md')}). ${discovery}`,
    ...quickstarts.map(item => `### ${item.label}\n\n${item.body}\n\n\`\`\`\n${item.code}\n\`\`\``),
    verification,
    '## Tasks',
    tasks.map(task => `- [${task.title}](${url(task.href.split('#')[0].replace(/\/$/, '.md'))}): ${task.detail}`).join('\n'),
  ].join('\n\n')

  return {
    name: 'terma:agent-index',
    configureServer(server) {
      server.middlewares.use('/llms.txt', (_request, response) => {
        response.setHeader('Content-Type', 'text/plain; charset=utf-8')
        response.end(overview)
      })
    },
    generateBundle: {
      order: 'post',
      handler(_, bundle) {
        if (this.environment.name !== 'client') return
        const index = bundle['llms.txt']
        if (index?.type !== 'asset') throw new Error('SolidBase did not generate llms.txt')
        const markdown = Buffer.from(index.source).toString('utf8')
        const links = markdown.split('\n').filter(line => line.startsWith('- [')).map(line =>
          line.replace(/\]\((\/[^)]+)\)/, (_, path) => `](${url(path)})`),
        )
        if (!links.length) throw new Error('No Markdown guides in the SolidBase index')
        index.source = `${overview}\n\n## All guides\n\n${links.join('\n')}\n`
      },
    },
  }
}
