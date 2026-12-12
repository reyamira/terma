import { SegmentedControl } from '@kobalte/core/segmented-control'
import { copyTextToClipboard } from '@kobalte/solidbase/client'
import { createSignal, onSettled } from 'solid-js'

export type Recipe = {
  label: string
  title: string
  body: string
  code: string
  link: string
  href: string
}

function Snippet(props: { text: string }) {
  const [feedback, setFeedback] = createSignal('Copy')
  let timeout: number | undefined
  onSettled(() => () => clearTimeout(timeout))
  async function copy() {
    try {
      await copyTextToClipboard(props.text)
      setFeedback('Copied')
    } catch {
      setFeedback('Select text to copy')
    }
    clearTimeout(timeout)
    timeout = window.setTimeout(() => setFeedback('Copy'), 2400)
  }
  return (
    <div class="snippet">
      <button type="button" onClick={copy} aria-live="polite">{feedback()}</button>
      <pre><code>{props.text}</code></pre>
    </div>
  )
}

export default function Recipes(props: { label: string; items: Recipe[] }) {
  const [selected, select] = createSignal(() => props.items[0].label)
  return (
    <div class="recipes">
      <SegmentedControl aria-label={props.label} value={selected()} onChange={select}>
        {props.items.map(item => (
          <SegmentedControl.Item value={item.label}>
            <SegmentedControl.ItemInput />
            <SegmentedControl.ItemLabel>{item.label}</SegmentedControl.ItemLabel>
          </SegmentedControl.Item>
        ))}
      </SegmentedControl>
      <div class="panels">
        {props.items.map(item => (
          <div data-selected={selected() === item.label ? '' : undefined}>
            <h3>{item.title}</h3>
            <p>{item.body}</p>
            <Snippet text={item.code} />
            <a class="more" href={item.href}>{item.link} →</a>
          </div>
        ))}
      </div>
    </div>
  )
}
