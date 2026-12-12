import { getHtmlProps } from '@kobalte/solidbase/server'
import { HydrationScript } from '@solidjs/web'
import type { ParentProps } from 'solid-js'

export default function Document(props: ParentProps) {
  return (
    <html {...getHtmlProps()}>
      <head>
        <meta charset="utf-8" />
        <meta name="viewport" content="width=device-width, initial-scale=1" />
        <meta name="theme-color" content="#f8f5ec" />
        <link rel="icon" href="/assets/mark.svg" type="image/svg+xml" />
        <link rel="alternate" type="text/plain" href="/llms.txt" title="Terma guides for agents" />
        <link rel="preload" href="/assets/inter-tight.woff2" as="font" type="font/woff2" crossorigin="anonymous" />
        {import.meta.env.PROD && <link rel="stylesheet" href="/pagefind/pagefind-component-ui.css" />}
        <HydrationScript />
      </head>
      <body>
        <div id="app">{props.children}</div>
      </body>
    </html>
  )
}
