import { useCurrentPageData, useFrontmatter, useSolidBaseContext } from '@kobalte/solidbase/client'
import { ArrowUp, ArrowUpRight } from '@lucide/solid'
import { Link, Meta } from '@solidjs/meta'
import { useLocation } from '@solidjs/router'
import { Show, type ParentProps } from 'solid-js'
import Guide from './Guide'
import Search from './Search'
import './site.css'

export default function Layout(props: ParentProps) {
  const location = useLocation()
  const page = useCurrentPageData()
  const frontmatter = useFrontmatter<{ notFound?: boolean }>()
  const { config, metaTitle } = useSolidBaseContext()
  const agents = () => /^\/agents\/?$/.test(location.pathname)
  const docs = () => /^\/docs(?:\/|$)/.test(location.pathname)
  const canonical = () => new URL(location.pathname.replace(/\/?$/, '/'), config().siteUrl).href
  const searchTitle = () => (docs() || agents()) && !frontmatter()?.notFound ? page()?.frontmatter.title : undefined
  return (
    <>
      <Show when={!frontmatter()?.notFound} fallback={<Meta name="robots" content="noindex" />}>
        <Link rel="canonical" href={canonical()} />
        <Meta property="og:url" content={canonical()} />
      </Show>
      <Meta property="og:site_name" content="Terma" />
      <Meta property="og:type" content={docs() ? 'article' : 'website'} />
      <Meta property="og:title" content={metaTitle()} />
      <Meta property="og:description" content={page()?.frontmatter.description ?? config().description} />
      <Meta property="og:image" content={new URL(location.pathname === '/' ? '/replays/orbit.webp' : '/assets/terminal.webp', config().siteUrl).href} />
      <Meta name="twitter:card" content="summary_large_image" />
      <a class="skip" href="#main">Skip to content</a>
      <header class="mast wrap" id="top">
        <a class="brand" href="/"><img src="/assets/mark.svg" alt="" width="42" height="38" />Terma</a>
        <nav aria-label="Main">
          <a class="section-link" href="/#demo" aria-current={location.pathname === '/' && location.hash === '#demo' ? 'location' : 'false'}>Film</a>
          <a href="/agents/" aria-current={agents() ? 'page' : undefined}>For agents</a>
          <a href="/docs/" aria-current={docs() ? 'location' : undefined}>Docs</a>
          <a class="github section-link" href="https://github.com/reyamira/terma">GitHub <ArrowUpRight size={17} aria-hidden="true" /></a>
          {import.meta.env.PROD && <Search />}
        </nav>
      </header>
      <main class="wrap" id="main" data-title={searchTitle()} data-description={searchTitle() ? page()?.frontmatter.description : undefined}
        data-pagefind-meta={searchTitle() ? 'title[data-title], description[data-description]' : undefined}
        data-pagefind-filter={searchTitle() ? 'name[data-title]' : undefined}>
        <Show when={!docs() || frontmatter()?.notFound} fallback={<Guide>{props.children}</Guide>}>
          <Show when={!frontmatter()?.notFound} fallback={<article class="prose" data-pagefind-ignore="" style={{ margin: '80px 0' }}>{props.children}</article>}>
            {props.children}
          </Show>
        </Show>
      </main>
      <footer class="foot wrap">
        <span>Terma by <a href="https://github.com/reyamira">Reyamira</a></span>
        <a href="https://github.com/reyamira/terma">GitHub</a>
        <a href="https://github.com/reyamira/terma/blob/main/LICENSE">MIT License</a>
        <a href="/llms.txt" target="_self">llms.txt</a>
        <a href="#top">Back to top <ArrowUp size={16} aria-hidden="true" /></a>
      </footer>
    </>
  )
}
