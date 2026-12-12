import { useCurrentPageData, useFrontmatter, useSolidBaseContext } from '@kobalte/solidbase/client'
import { Link, Meta } from '@solidjs/meta'
import { useLocation } from '@solidjs/router'
import { onSettled, Show, type ParentProps } from 'solid-js'
import Guide from './Guide'
import './site.css'

function Search() {
  // Pagefind generates both web components and their index after prerendering.
  onSettled(() => {
    const bundle = '/pagefind/pagefind-component-ui.js'
    void import(/* @vite-ignore */ bundle)
  })
  return <span class="search" innerHTML={'<pagefind-modal-trigger compact></pagefind-modal-trigger><pagefind-modal></pagefind-modal>'} />
}

export default function Layout(props: ParentProps) {
  const location = useLocation()
  const page = useCurrentPageData()
  const frontmatter = useFrontmatter<{ notFound?: boolean }>()
  const { config, metaTitle } = useSolidBaseContext()
  const home = () => location.pathname === '/'
  const canonical = () => new URL(location.pathname.replace(/\/?$/, '/'), config().siteUrl).href
  return (
    <>
      <Show when={!frontmatter()?.notFound} fallback={<Meta name="robots" content="noindex" />}>
        <Link rel="canonical" href={canonical()} />
        <Meta property="og:url" content={canonical()} />
      </Show>
      <Meta property="og:site_name" content="Terma" />
      <Meta property="og:type" content={home() ? 'website' : 'article'} />
      <Meta property="og:title" content={metaTitle()} />
      <Meta property="og:description" content={page()?.frontmatter.description ?? config().description} />
      <Meta property="og:image" content={new URL('/assets/terminal.webp', config().siteUrl).href} />
      <Meta name="twitter:card" content="summary_large_image" />
      <a class="skip" href="#main">Skip to content</a>
      <header class="mast wrap" id="top">
        <a class="brand" href="/"><img src="/assets/mark.svg" alt="" width="42" height="38" />Terma</a>
        <nav aria-label="Main">
          <a class="section-link" href="/#demo">Replay</a>
          <a href="/docs/agent-skill/">For agents</a>
          <a href="/docs/" aria-current={!home() ? 'location' : undefined}>Docs</a>
          <a class="github section-link" href="https://github.com/reyamira/terma">GitHub <span aria-hidden="true">↗</span></a>
          {import.meta.env.PROD && <Search />}
        </nav>
      </header>
      <main class="wrap" id="main">
        <Show when={home() || frontmatter()?.notFound} fallback={<Guide>{props.children}</Guide>}>
          <Show when={home()} fallback={<article class="prose" data-pagefind-ignore="" style={{ margin: '80px 0' }}>{props.children}</article>}>
            {props.children}
          </Show>
        </Show>
      </main>
      <footer class="foot wrap">
        <span>Terma by <a href="https://github.com/reyamira">Reyamira</a></span>
        <a href="https://github.com/reyamira/terma">GitHub</a>
        <a href="https://github.com/reyamira/terma/blob/main/LICENSE">MIT License</a>
        <a href="/llms.txt" target="_self">llms.txt</a>
        <a href="#top">Back to top ↑</a>
      </footer>
    </>
  )
}
