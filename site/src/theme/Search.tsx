import { ArrowDown, ArrowUp, ArrowUpRight, Search as SearchIcon, X } from '@lucide/solid'
import { useLocation } from '@solidjs/router'
import { Portal } from '@solidjs/web'
import { For, Show, createEffect, createSignal, createUniqueId, onSettled } from 'solid-js'
import SearchResult, { type SearchHit } from './SearchResult'
import './search.css'

type PageMatch = { id: string; data: () => Promise<SearchHit> }
type NameFilter = { name: string } | { heading: string }
type Pagefind = {
  options: (options: { excerptLength: number; excerptEllipsis: string; ranking: { metaWeights: Record<string, number> } }) => Promise<void>
  filters: () => Promise<{ name: Record<string, number>; heading: Record<string, number> }>
  search: (query: string | null, options?: { filters: NameFilter }) => Promise<{ results: PageMatch[] }>
}
type SearchState = 'idle' | 'loading' | 'ready' | 'error'

const quickLinks = [
  { title: 'Install Terma', url: '/docs/install/', detail: 'Set up your terminal workspace.' },
  { title: 'Connect over MCP', url: '/docs/#connect-over-mcp', detail: 'Connect your agent to Terma.' },
  { title: 'Share a workspace', url: '/docs/workspaces/', detail: 'Work together in one live workspace.' },
]
const batchSize = 5

async function loadPagefind() {
  // Pagefind writes its runtime after Vite has rendered the site.
  const bundle = new URL('/pagefind/pagefind.js', document.baseURI).href
  const api = await import(/* @vite-ignore */ bundle) as Pagefind
  await api.options({ excerptLength: 18, excerptEllipsis: '…', ranking: { metaWeights: { label: 5, aliases: 2 } } })
  const { name, heading } = await api.filters()
  const names = new Map<string, NameFilter>()
  for (const value of Object.keys(heading)) names.set(value.toLowerCase(), { heading: value })
  for (const value of Object.keys(name)) names.set(value.toLowerCase(), { name: value })

  return async (term: string) => {
    const key = term.replace(/^"(.+)"$/, '$1').trim().replace(/\s+/g, ' ').toLowerCase()
    const filters = names.get(key)
    if (!filters) return (await api.search(term)).results

    // Quoted searches can miss metadata. Find exact names without loading every page.
    const [{ results }, pinned] = await Promise.all([api.search(term), api.search(null, { filters })])
    const exact = 'name' in filters ? filters.name : filters.heading
    for (const match of pinned.results) {
      const index = results.findIndex(page => page.id === match.id)
      const page = index < 0 ? match : results.splice(index, 1)[0]
      results.unshift({ id: page.id, data: async () => ({ ...await page.data(), matchedName: exact }) })
    }
    return results
  }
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
  let pagefind: ReturnType<typeof loadPagefind> | undefined
  const [query, setQuery] = createSignal('')
  const [state, setState] = createSignal<SearchState>('idle')
  const [results, setResults] = createSignal<SearchHit[]>([])
  const [matches, setMatches] = createSignal<PageMatch[]>([])
  const hasMore = () => results().length < matches().length
  const blank = () => !query().trim()
  const status = () => {
    if (blank()) return 'Quick links'
    const count = results().length
    if (state() === 'loading') return count ? 'Loading more results…' : 'Searching the documentation…'
    if (state() === 'error') return count ? 'Could not load more results.' : 'Search could not load. Check your connection and try again.'
    if (!count) return `No results for “${query().trim()}”. Try a different term.`
    return hasMore() ? `Showing ${count} of ${matches().length} pages` : `${count} ${count === 1 ? 'page' : 'pages'}`
  }

  async function search(term: string, current: number, offset = 0) {
    try {
      let pages = matches()
      if (!offset) {
        const findPages = await (pagefind ??= loadPagefind())
        if (current !== request) return
        pages = await findPages(term)
        if (current !== request) return
        setMatches(pages)
      }
      const batch = pages.slice(offset, offset + batchSize)
      const hits = await Promise.all(batch.map(page => page.data()))
      if (current !== request) return
      const moveFocus = offset > 0 && document.activeElement === links.querySelector('button')
      setResults(previous => offset ? [...previous, ...hits] : hits)
      setState('ready')
      if (moveFocus) {
        requestAnimationFrame(() => {
          if (current === request && dialog.open) links.children[offset]?.querySelector('a')?.focus()
        })
      }
    } catch {
      if (current !== request) return
      if (!offset) pagefind = undefined
      setState('error')
    }
  }

  function loadMore() {
    if (!hasMore() || state() === 'loading') return
    setState('loading')
    void search(query().trim(), ++request, results().length)
  }

  function scrollResults() {
    if (state() === 'ready' && links.scrollHeight - links.scrollTop - links.clientHeight < 120) loadMore()
  }

  function updateQuery(value: string) {
    const current = ++request
    clearTimeout(timer)
    setQuery(value)
    setResults([])
    setMatches([])
    links.scrollTop = 0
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
    const items = Array.from(links.querySelectorAll<HTMLElement>('a[href], button'))
    if (!items.length) return
    const index = items.indexOf(document.activeElement as HTMLElement)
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
          aria-busy={state() === 'loading' ? 'true' : 'false'} onScroll={scrollResults} onClick={event => {
            if (event.target instanceof Element && event.target.closest('a')) close()
          }}>
          <Show when={blank()} fallback={
            <For each={results()}>{hit => <SearchResult hit={hit} />}</For>
          }>
            <For each={quickLinks}>{link => <li>
              <a class="terma-search-link" href={link.url}>
                <span><strong>{link.title}</strong><span class="terma-search-excerpt">{link.detail}</span></span>
                <ArrowUpRight size={18} strokeWidth={1.75} aria-hidden="true" />
              </a>
            </li>}</For>
          </Show>
          <Show when={results().length && hasMore()}>
            <li>
              <button type="button" class="terma-search-more" aria-disabled={state() === 'loading' ? 'true' : 'false'} onClick={loadMore}>
                {state() === 'error' ? 'Try again' : state() === 'loading' ? 'Loading…' : 'Load more results'}
              </button>
            </li>
          </Show>
        </ul>
        <Show when={state() === 'error' && !results().length}>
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
