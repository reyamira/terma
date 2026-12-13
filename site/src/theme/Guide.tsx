import { FileCode2 } from '@lucide/solid'
import { toMarkdownPath, useCopyPageMarkdown, useCurrentPageData } from '@kobalte/solidbase/client'
import { useLocation } from '@solidjs/router'
import { For, Show, type ParentProps } from 'solid-js'
import CopyButton from './CopyButton'
import './guide.css'

// Keep searchable names next to the sidebar labels that readers see.
const sections = {
  'Start here': {
    '/docs/': ['Overview', 'Docs', 'Getting started'],
    '/docs/install/': ['Install Terma', 'Install', 'Installation', '@reyamira/terma'],
    '/docs/workspace-replay/': ['Explore a session', 'Replay', 'Orbit'],
  },
  'Use Terma': {
    '/docs/agent-skill/': ['Agent skill', 'CLI skill', 'SKILL.md'],
    '/docs/workspaces/': ['Share a workspace', 'Workspaces', 'Workspace', 'Panes'],
    '/docs/sessions/': ['Sessions & recording', 'Sessions', 'Recording', 'Terminal video'],
    '/docs/mcp/': ['MCP & events', 'MCP', 'Model Context Protocol', 'Events'],
    '/docs/tape-scripting/': ['Tape scripts', 'Tapes'],
  },
  'Build & test': {
    '/docs/typescript-client/': ['TypeScript & Vitest', 'TypeScript client', 'Vitest', '@reyamira/terma-test'],
    '/docs/semantic-controls/': ['Semantic controls', 'Semantic actions', 'Locators', '@reyamira/terma-opentui'],
    '/docs/rust-library/': ['Rust library', 'Rust API'],
    '/docs/driver-protocol/': ['Driver protocol', 'JSON Lines driver'],
    '/docs/semantic-protocol/': ['Semantic protocol', 'Semantic socket'],
  },
}
const pageNames = Object.fromEntries(Object.values(sections).flatMap(group => Object.entries(group)))

function Navigation() {
  const location = useLocation()
  return <nav aria-label="Documentation">
    {Object.entries(sections).map(([section, items]) => (
      <div>
        <p class="nav-title">{section}</p>
        {Object.entries(items).map(([path, [label]]) =>
          <a href={path} aria-current={location.pathname.replace(/\/?$/, '/') === path ? 'page' : undefined}>{label}</a>
        )}
      </div>
    ))}
  </nav>
}

export default function Guide(props: ParentProps) {
  const page = useCurrentPageData()
  const location = useLocation()
  const names = () => pageNames[location.pathname.replace(/\/?$/, '/')]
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
          <Show when={names()}>{entries => <>
            <span hidden data-label={entries()[0]} data-aliases={entries().slice(1).join(', ')}
              data-pagefind-meta="label[data-label], aliases[data-aliases]" />
            <For each={entries().filter(name => name.toLowerCase() !== page()?.frontmatter.title?.toLowerCase())}>
              {name => <span hidden data-pagefind-filter={`name:${name}`} />}
            </For>
          </>}</Show>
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
