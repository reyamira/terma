import { Check, Copy } from '@lucide/solid'
import type { JSX } from '@solidjs/web'

// A source file is a download, not a Solid route.
export function a(props: JSX.AnchorHTMLAttributes<HTMLAnchorElement>) {
  const href = () => typeof props.href === 'string' ? props.href : ''
  return <a {...props} target={href().startsWith('/skills/') ? '_self' : props.target}
    aria-current={href().startsWith('#') ? 'false' : props['aria-current']}
    download={props.href === '/theme.py' ? 'theme.py' : props.download} />
}

// Expressive Code handles copying, the fallback for older browsers, and live feedback.
export function button(props: JSX.ButtonHTMLAttributes<HTMLButtonElement> & { 'data-code'?: string }) {
  if (props['data-code'] === undefined) return <button {...props} />
  return (
    <button {...props} type="button" aria-label={props.title}>
      <Copy size={18} stroke-width={1.75} aria-hidden="true" />
      <Check size={18} stroke-width={1.75} aria-hidden="true" />
    </button>
  )
}

// Some guides have a visible headline distinct from their page title.
export function h1(props: JSX.HTMLAttributes<HTMLHeadingElement>) {
  return <h1 {...props} data-pagefind-filter="heading" />
}

export function pre(props: JSX.HTMLAttributes<HTMLPreElement>) {
  return <pre {...props} data-pagefind-weight="0.5" />
}
