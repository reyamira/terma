import { createSolidBase, defineTheme } from '@kobalte/solidbase/config'
import solid from '@solidjs/vite-plugin'
import { defineConfig } from 'vite'

const site = createSolidBase(defineTheme({ componentsPath: import.meta.resolve('./src/theme') }))

// Preview the files we deploy, without Solid's server-side rendering middleware.
export default defineConfig(({ isPreview }) => isPreview ? { appType: 'mpa' } : {
  plugins: [
    site.plugin({
      title: 'Terma',
      titleTemplate: ':title · Terma',
      description: 'Run interactive terminal apps, share persistent workspaces, and test what an AI agent sees on screen.',
      siteUrl: process.env.SITE_URL || 'https://terma.reyamira.com',
      lang: 'en',
      sitemap: true,
      robots: true,
      llms: true,
      lastUpdated: false,
      prerender: { crawlLinks: false },
      markdown: { toc: { minDepth: 2, maxDepth: 2 }, expressiveCode: { themes: ['github-dark'] } },
    }),
    solid(site.startConfig()),
  ],
})
