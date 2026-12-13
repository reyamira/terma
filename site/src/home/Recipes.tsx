import { SegmentedControl } from '@kobalte/core/segmented-control'
import { ArrowRight } from '@lucide/solid'
import { createSignal } from 'solid-js'
import CopyButton from '../theme/CopyButton'

export type Recipe = {
  label: string
  title: string
  body: string
  code: string
  link: string
  href: string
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
            <div class="snippet">
              <CopyButton label="Copy snippet" text={item.code} />
              <pre data-pagefind-weight="0.5"><code>{item.code}</code></pre>
            </div>
            <a class="more" href={item.href}>{item.link} <ArrowRight size={18} stroke-width={1.75} aria-hidden="true" /></a>
          </div>
        ))}
      </div>
    </div>
  )
}
