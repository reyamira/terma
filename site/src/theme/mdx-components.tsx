import type { JSX } from '@solidjs/web'

// A source file is a download, not a Solid route.
export function a(props: JSX.AnchorHTMLAttributes<HTMLAnchorElement>) {
  return <a {...props} download={props.href === '/theme.py' ? 'theme.py' : undefined} />
}
