// Pages ignores Range. The Cloudflare Cache API can serve byte ranges from a complete response.
export async function onRequestGet({ request, next, env }) {
  const film = await next()
  const range = request.headers.get('Range')
  const etag = film.headers.get('ETag')
  const ifRange = request.headers.get('If-Range')
  if (film.status !== 200 || !range || !etag || (ifRange && ifRange !== etag)) return film

  // Key by the deployed film, not the viewer's query string or byte offset.
  const url = new URL(request.url)
  url.search = new URLSearchParams({ version: etag }).toString()
  const key = new Request(url, { headers: { Range: range } })
  const cache = caches.default
  let partial = await cache.match(key)
  if (partial) {
    await film.body.cancel()
  } else {
    const headers = new Headers(film.headers)
    headers.set('Cache-Control', 'public, max-age=86400')
    await cache.put(url, new Response(film.body, { headers }))
    partial = await cache.match(key)
    if (!partial) return env.ASSETS.fetch(request)
  }

  // Keep the versioned copy at the edge, but revalidate the stable URL in browsers.
  const result = new Response(partial.body, partial)
  result.headers.set('Cache-Control', 'public, max-age=0, must-revalidate')
  result.headers.set('Accept-Ranges', 'bytes')
  return result
}
