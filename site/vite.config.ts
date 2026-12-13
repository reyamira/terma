import { createSolidBase, defineTheme } from '@kobalte/solidbase/config'
import solid from '@solidjs/vite-plugin'
import { defineConfig } from 'vite'
import { agentIndex } from './scripts/agent-index.ts'

const site = createSolidBase(defineTheme({ componentsPath: import.meta.resolve('./src/theme') }))
const siteUrl = process.env.SITE_URL || 'https://terma.reyamira.com'

// Preview the files we deploy, without Solid's server-side rendering middleware.
export default defineConfig(({ isPreview }) => isPreview ? { appType: 'mpa' } : {
  plugins: [
    site.plugin({
      title: 'Terma',
      titleTemplate: ':title · Terma',
      description: 'Run interactive terminal apps, share persistent workspaces, and test what an AI agent sees on screen.',
      siteUrl,
      lang: 'en',
      sitemap: true,
      robots: true,
      llms: true,
      lastUpdated: false,
      prerender: { crawlLinks: false },
      markdown: { toc: { minDepth: 2, maxDepth: 2 }, expressiveCode: { themes: ['github-dark'] } },
    }),
    agentIndex(siteUrl),
    solid(site.startConfig()),
  ],
})
