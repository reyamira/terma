import { Check, CircleAlert, Copy } from '@lucide/solid'
import { copyTextToClipboard } from '@kobalte/solidbase/client'
import { createSignal, onCleanup } from 'solid-js'
import './copy-button.css'

type CopyState = 'idle' | 'success' | 'error'
type CopyButtonProps = { label: string } & (
  | { text: string }
  | { onCopy: () => Promise<boolean>; state: CopyState; disabled?: boolean }
)

export default function CopyButton(props: CopyButtonProps) {
  const [feedback, setFeedback] = createSignal<CopyState>('idle')
  const [copying, setCopying] = createSignal(false)
  let timeout: number | undefined
  onCleanup(() => clearTimeout(timeout))

  const state = () => 'state' in props ? props.state : feedback()
  const message = () => state() === 'success' ? 'Copied' : state() === 'error' ? 'Copy failed. Select text to copy.' : props.label

  async function copy() {
    if ('onCopy' in props) {
      await props.onCopy()
      return
    }
    clearTimeout(timeout)
    setCopying(true)
    try {
      await copyTextToClipboard(props.text)
      setFeedback('success')
    } catch {
      setFeedback('error')
    } finally {
      setCopying(false)
      timeout = window.setTimeout(() => setFeedback('idle'), 2500)
    }
  }

  return (
    <span class="copy-control">
      <button class="copy-button" type="button" onClick={() => void copy()} disabled={copying() || ('disabled' in props && props.disabled)}
        aria-label={message()} data-tooltip={message()} data-align="end" data-state={state()}>
        {state() === 'success' ? <Check size={18} stroke-width={1.75} aria-hidden="true" />
          : state() === 'error' ? <CircleAlert size={18} stroke-width={1.75} aria-hidden="true" />
            : <Copy size={18} stroke-width={1.75} aria-hidden="true" />}
      </button>
      <span class="copy-status" role="status" aria-live="polite" aria-atomic="true">{state() === 'idle' ? '' : message()}</span>
    </span>
  )
}
