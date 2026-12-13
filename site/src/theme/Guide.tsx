import { FileCode2 } from '@lucide/solid'
import { toMarkdownPath, useCopyPageMarkdown, useCurrentPageData } from '@kobalte/solidbase/client'
import { useLocation } from '@solidjs/router'
import { For, Show, type ParentProps } from 'solid-js'
import CopyButton from './CopyButton'
import './guide.css'

const sections = {
  'Start here': { '': 'Overview', install: 'Install Terma', 'workspace-replay': 'Explore a session' },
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
        <article class="prose" data-pagefind-body="">
          <Show when={markdown.canCopy()}>
            <div class="guide-tools" data-pagefind-ignore="">
              <a class="markdown-action" href={toMarkdownPath(location.pathname)} target="_self"
                aria-label="View Markdown" data-tooltip="View Markdown" data-align="end">
                <FileCode2 size={18} stroke-width={1.75} aria-hidden="true" />
              </a>
              <CopyButton label="Copy page" onCopy={markdown.copy} state={markdown.state()}
                disabled={!markdown.isReady() || markdown.isCopying()} />
            </div>
          </Show>
          {props.children}
        </article>
      </div>
      <Show when={page()?.toc?.length}>
        <nav class="contents" aria-label="On this page">
          <p class="nav-title">On this page</p>
          <For each={page()?.toc}>{item =>
            <a href={item.href} aria-current={location.hash === item.href ? 'location' : 'false'}>{item.title}</a>
          }</For>
        </nav>
      </Show>
    </div>
  )
}
