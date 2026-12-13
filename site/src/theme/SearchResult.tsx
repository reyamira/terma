import { ArrowUpRight } from '@lucide/solid'
import { For, Show, createMemo } from 'solid-js'

export type SearchHit = {
  url: string
  meta: { title?: string; description?: string }
  matchedName?: string
  excerpt: string
  sub_results: {
    title: string
    url: string
    excerpt: string
    weighted_locations: { weight: number }[]
    anchor?: { element: string }
  }[]
}

function HighlightedExcerpt(props: { html: string }) {
  // Pagefind escapes the source text. Only its own <mark> elements denote matches.
  const parts = createMemo(() => {
    const { body } = new DOMParser().parseFromString(props.html, 'text/html')
    return Array.from(body.childNodes, node => ({ text: node.textContent, matched: node.nodeName === 'MARK' }))
  })
  return <span class="terma-search-excerpt">
    <For each={parts()}>{part => part.matched ? <mark>{part.text}</mark> : part.text}</For>
  </span>
}

export default function SearchResult(props: { hit: SearchHit }) {
  const title = () => props.hit.meta.title || props.hit.url
  const matched = () => props.hit.matchedName
  const presentation = createMemo(() => {
    const hit = props.hit
    const byAnchor = new Map<string, { section: SearchHit['sub_results'][number]; score: number }>()
    let intro = ''
    for (const section of hit.sub_results) {
      if (!section.weighted_locations.length) continue
      // SolidBase gives the page title its own anchor, just like a subsection.
      if (section.anchor?.element === 'h1' || section.url === hit.url || !section.url.includes('#')) {
        intro = section.excerpt
        continue
      }
      // Exact names already explain the page match. Only show sections that match in a heading.
      if (hit.matchedName && !section.weighted_locations.some(location => location.weight > 1)) continue
      const score = section.weighted_locations.reduce((sum, location) => sum + location.weight, 0)
      const previous = byAnchor.get(section.url)
      if (!previous || previous.score < score) byAnchor.set(section.url, { section, score })
    }
    // Use Pagefind's heading and code weights, then restore document order.
    const headings = [...byAnchor.values()]
    const strongest = headings.toSorted((a, b) => b.score - a.score).slice(0, 3)
    const sections = headings.filter(heading => strongest.includes(heading)).map(entry => entry.section)
    const pageExcerpt = sections.length ? intro : hit.excerpt
    return { sections, pageExcerpt: sections.some(section => section.excerpt === pageExcerpt) ? '' : pageExcerpt }
  })

  return <li>
    <a class="terma-search-link" href={props.hit.url}>
      <span>
        <strong>
          <Show when={matched()} fallback={title()}>{name => {
            const start = title().toLowerCase().indexOf(name().toLowerCase())
            return start < 0
              ? <>{title()} · <mark>{name()}</mark></>
              : <>{title().slice(0, start)}<mark>{title().slice(start, start + name().length)}</mark>{title().slice(start + name().length)}</>
          }}</Show>
        </strong>
        <Show when={matched() && props.hit.meta.description} fallback={
          <Show when={presentation().pageExcerpt}>{excerpt => <HighlightedExcerpt html={excerpt()} />}</Show>
        }>{description => <span class="terma-search-excerpt">{description()}</span>}</Show>
      </span>
      <ArrowUpRight size={18} strokeWidth={1.75} aria-hidden="true" />
    </a>
    <For each={presentation().sections}>{section =>
      <a class="terma-search-link terma-search-section" href={section.url}>
        <span><strong>{section.title}</strong><HighlightedExcerpt html={section.excerpt} /></span>
        <ArrowUpRight size={16} strokeWidth={1.75} aria-hidden="true" />
      </a>
    }</For>
  </li>
}
