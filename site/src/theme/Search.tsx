import { ArrowDown, ArrowUp, ArrowUpRight, Search as SearchIcon, X } from '@lucide/solid'
import { useLocation } from '@solidjs/router'
import { Portal } from '@solidjs/web'
import { For, Show, createEffect, createSignal, createUniqueId, onSettled } from 'solid-js'
import './search.css'

type SearchHit = { url: string; meta: { title?: string }; plain_excerpt: string }
type Pagefind = {
  search: (query: string) => Promise<{ results: { data: () => Promise<SearchHit> }[] }>
}
type SearchState = 'idle' | 'loading' | 'ready' | 'error'

const quickLinks = [
  { title: 'Install Terma', url: '/docs/install/', detail: 'Set up your terminal workspace.' },
  { title: 'Connect over MCP', url: '/docs/#connect-over-mcp', detail: 'Connect your agent to Terma.' },
  { title: 'Share a workspace', url: '/docs/workspaces/', detail: 'Work together in one live workspace.' },
]
const resultLimit = 12

// Pagefind encodes plain excerpts. Decode text only; never insert its HTML into the page.
function excerptText(excerpt: string) {
  return new DOMParser().parseFromString(excerpt, 'text/html').body.textContent ?? ''
}

export default function Search() {
  const id = createUniqueId()
  const location = useLocation()
  let dialog!: HTMLDialogElement
  let input!: HTMLInputElement
  let links!: HTMLUListElement
  let returnFocus: HTMLElement | null = null
  let timer: number | undefined
  let request = 0
  let pagefind: Promise<Pagefind> | undefined
  const [query, setQuery] = createSignal('')
  const [state, setState] = createSignal<SearchState>('idle')
  const [results, setResults] = createSignal<SearchHit[]>([])
  const [total, setTotal] = createSignal(0)
  const blank = () => !query().trim()
  const status = () => {
    if (blank()) return 'Quick links'
    if (state() === 'loading') return 'Searching the documentation…'
    if (state() === 'error') return 'Search could not load. Check your connection and try again.'
    if (!total()) return `No results for “${query().trim()}”. Try a different term.`
    return total() > resultLimit
      ? `Showing ${resultLimit} of ${total()} results. Refine your search for more specific results.`
      : `${total()} ${total() === 1 ? 'result' : 'results'}`
  }

  async function search(term: string, current: number) {
    try {
      // Pagefind writes its runtime after Vite has rendered the site.
      const bundle = new URL('/pagefind/pagefind.js', document.baseURI).href
      const api = await (pagefind ??= import(/* @vite-ignore */ bundle) as Promise<Pagefind>)
      if (current !== request) return
      const response = await api.search(term)
      if (current !== request) return
      const hits = await Promise.all(response.results.slice(0, resultLimit).map(result => result.data()))
      if (current !== request) return
      setResults(hits.map(hit => ({ url: hit.url, meta: hit.meta, plain_excerpt: excerptText(hit.plain_excerpt) })))
      setTotal(response.results.length)
      setState('ready')
    } catch {
      if (current !== request) return
      pagefind = undefined
      setState('error')
    }
  }

  function updateQuery(value: string) {
    const current = ++request
    clearTimeout(timer)
    setQuery(value)
    setResults([])
    setTotal(0)
    const term = value.trim()
    setState(term ? 'loading' : 'idle')
    if (term) timer = window.setTimeout(() => void search(term, current), 160)
  }

  function open() {
    if (dialog.open) return
    returnFocus = document.activeElement instanceof HTMLElement ? document.activeElement : null
    dialog.showModal()
    input.focus()
  }

  function close() {
    if (dialog?.open) dialog.close()
  }

  function closed() {
    updateQuery('')
    if (returnFocus?.isConnected) returnFocus.focus({ preventScroll: true })
    returnFocus = null
  }

  function navigateResults(event: KeyboardEvent) {
    if (event.isComposing || event.altKey || event.ctrlKey || event.metaKey) return
    // A search field otherwise consumes the first Escape to clear its value.
    if (event.key === 'Escape') {
      event.preventDefault()
      close()
      return
    }
    if (event.key !== 'ArrowDown' && event.key !== 'ArrowUp' && event.key !== 'Enter') return
    const items = Array.from(links.querySelectorAll<HTMLAnchorElement>('a[href]'))
    if (!items.length) return
    const index = items.indexOf(document.activeElement as HTMLAnchorElement)
    if (event.key === 'ArrowDown' || event.key === 'ArrowUp') {
      if (event.target !== input && index < 0) return
      event.preventDefault()
      const next = event.key === 'ArrowDown'
        ? (index + 1) % items.length
        : (index < 0 ? items.length - 1 : (index - 1 + items.length) % items.length)
      items[next].focus()
    } else if (event.key === 'Enter' && event.target === input) {
      event.preventDefault()
      items[0].click()
    }
  }

  createEffect(() => `${location.pathname}${location.search}${location.hash}`, close)

  onSettled(() => {
    function shortcut(event: KeyboardEvent) {
      if (event.defaultPrevented || event.isComposing || event.altKey || event.shiftKey ||
        !(event.metaKey || event.ctrlKey) || event.key.toLowerCase() !== 'k') return
      event.preventDefault()
      if (dialog.open) close()
      else open()
    }
    document.addEventListener('keydown', shortcut)
    return () => {
      document.removeEventListener('keydown', shortcut)
      ++request
      clearTimeout(timer)
      close()
    }
  })

  return <span class="terma-search" data-pagefind-ignore="">
    <button type="button" class="terma-search-trigger" aria-label="Search Terma"
      aria-haspopup="dialog" aria-controls={`${id}-dialog`} data-tooltip="Search (Cmd or Ctrl + K)"
      data-side="below" data-align="end" aria-keyshortcuts="Control+k Meta+k" onClick={open}>
      <SearchIcon size={20} strokeWidth={1.75} aria-hidden="true" />
    </button>
    <Portal>
    <dialog ref={dialog} id={`${id}-dialog`} class="terma-search-dialog" aria-labelledby={`${id}-title`} data-pagefind-ignore=""
      onClose={closed} onKeyDown={navigateResults}
      onClick={event => { if (event.target === dialog) close() }}>
      <div class="terma-search-panel">
        <div class="terma-search-heading">
          <h2 id={`${id}-title`}>Search Terma</h2>
          <button type="button" class="terma-search-close" aria-label="Close search"
            data-tooltip="Close search (Esc)" data-side="below" data-align="end" onClick={close}>
            <X size={20} strokeWidth={1.75} aria-hidden="true" />
          </button>
        </div>
        <label class="terma-search-field">
          <SearchIcon size={20} strokeWidth={1.75} aria-hidden="true" />
          <span class="terma-search-sr">Search the documentation</span>
          <input ref={input} type="search" placeholder="Search the documentation…" value={query()}
            autocomplete="off" spellcheck={false} aria-controls={`${id}-results`}
            onInput={event => updateQuery(event.currentTarget.value)} />
        </label>
        <p class="terma-search-status" role="status" aria-live="polite" aria-atomic="true">{status()}</p>
        <ul ref={links} id={`${id}-results`} class="terma-search-results" aria-label={blank() ? 'Quick links' : 'Search results'}
          aria-busy={state() === 'loading' ? 'true' : 'false'} onClick={event => {
            if (event.target instanceof Element && event.target.closest('a')) close()
          }}>
          <Show when={blank()} fallback={
            <For each={results()}>{hit => <li>
              <a class="terma-search-link" href={hit.url}>
                <span><strong>{hit.meta.title || hit.url}</strong><span class="terma-search-excerpt">{hit.plain_excerpt}</span></span>
                <ArrowUpRight size={18} strokeWidth={1.75} aria-hidden="true" />
              </a>
            </li>}</For>
          }>
            <For each={quickLinks}>{link => <li>
              <a class="terma-search-link" href={link.url}>
                <span><strong>{link.title}</strong><span class="terma-search-excerpt">{link.detail}</span></span>
                <ArrowUpRight size={18} strokeWidth={1.75} aria-hidden="true" />
              </a>
            </li>}</For>
          </Show>
        </ul>
        <Show when={state() === 'error' && !blank()}>
          <div class="terma-search-recovery">
            <button type="button" onClick={() => updateQuery(input.value)}>Try again</button>
            <a href="/docs/" onClick={close}>Browse documentation</a>
          </div>
        </Show>
        <div class="terma-search-footer" aria-hidden="true">
          <span><ArrowUp size={14} /><ArrowDown size={14} /> Move</span><span>Enter to open</span><span>Esc to close</span>
        </div>
      </div>
    </dialog>
    </Portal>
  </span>
}
