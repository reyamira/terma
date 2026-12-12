import { toMarkdownPath, useCopyPageMarkdown, useCurrentPageData } from '@kobalte/solidbase/client'
import { useLocation } from '@solidjs/router'
import { For, Show, type ParentProps } from 'solid-js'
import './guide.css'

const sections = {
  'Start here': { '': 'Overview', install: 'Install Terma', 'workspace-replay': 'Watch a session' },
  'Use Terma': {
    'agent-skill': 'Agent skill', workspaces: 'Share a workspace', sessions: 'Sessions & recording',
    mcp: 'MCP & events', 'tape-scripting': 'Tape scripts',
  },
  'Build & test': {
    'typescript-client': 'TypeScript & Vitest', 'semantic-controls': 'Semantic controls',
    'rust-library': 'Rust library', 'driver-protocol': 'Driver protocol', 'semantic-protocol': 'Semantic protocol',
  },
}

function Navigation() {
  const location = useLocation()
  return <nav aria-label="Documentation">
    {Object.entries(sections).map(([section, items]) => (
      <div>
        <p class="nav-title">{section}</p>
        {Object.entries(items).map(([slug, name]) => {
          const path = slug ? `/docs/${slug}` : '/docs'
          return <a href={`${path}/`} aria-current={location.pathname.replace(/\/$/, '') === path ? 'page' : undefined}>{name}</a>
        })}
      </div>
    ))}
  </nav>
}

export default function Guide(props: ParentProps) {
  const page = useCurrentPageData()
  const location = useLocation()
  const markdown = useCopyPageMarkdown()
  return (
    <div class="guide">
      <aside class="guide-nav"><Navigation /></aside>
      <details class="guide-menu" onClick={event => {
        if (event.target instanceof Element && event.target.closest('a')) event.currentTarget.open = false
      }}>
        <summary>Browse documentation</summary><Navigation />
      </details>
      <div class="reading">
        <Show when={markdown.canCopy()}>
          <div class="guide-tools">
            <a href={toMarkdownPath(location.pathname)} target="_self">Markdown ↗</a>
            <button type="button" onClick={() => void markdown.copy()} aria-live="polite">
              {{ idle: 'Copy page', success: 'Copied', error: 'Copy failed' }[markdown.state()]}
            </button>
          </div>
        </Show>
        <article class="prose" data-pagefind-body="">{props.children}</article>
      </div>
      <Show when={page()?.toc?.length}>
        <nav class="contents" aria-label="On this page">
          <p class="nav-title">On this page</p>
          <For each={page()?.toc}>{item => <a href={item.href}>{item.title}</a>}</For>
        </nav>
      </Show>
    </div>
  )
}
