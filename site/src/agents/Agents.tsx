import { ArrowRight, ArrowUpRight, Download, FileText, FolderOpen } from '@lucide/solid'
import Recipes from '../home/Recipes'
import CopyButton from '../theme/CopyButton'
import { discovery, instructions, introduction, quickstarts, tasks, verification } from './content'
import './agents.css'

export default function Agents() {
  return (
    <article class="agents" data-pagefind-body="">
      <header>
        <p class="eyebrow">Agent guide</p>
        <h1>Terma for agents.</h1>
        <p>{introduction}</p>
      </header>
      <div class="agent-setup">
        <section>
          <h2>Project instructions</h2>
          <p>Copy this rule into <code>AGENTS.md</code> or your agent’s instructions.</p>
          <div class="snippet">
            <CopyButton label="Copy project instructions" text={instructions} />
            <pre data-pagefind-weight="0.5"><code>{instructions}</code></pre>
          </div>
        </section>
        <section id="skill">
          <h2>Agent files</h2>
          <p>For a skill loader, extract the archive and register the whole <code>terma</code> folder. Keep its references alongside <code>SKILL.md</code>.</p>
          <a class="agent-download" href="/skills/terma.tar.gz" download="terma.tar.gz">
            <Download size={19} aria-hidden="true" /> Download skill <small>.tar.gz</small>
          </a>
          <a href="/docs/agent-skill/"><FolderOpen size={19} aria-hidden="true" /> Read the skill <ArrowRight size={17} aria-hidden="true" /></a>
          <a href="/llms.txt" target="_self"><FileText size={19} aria-hidden="true" /> llms.txt <ArrowUpRight size={17} aria-hidden="true" /></a>
        </section>
      </div>
      <section class="agent-check">
        <div>
          <p class="eyebrow">Quickstart</p>
          <h2>Verify one interaction.</h2>
          <p><a href="/docs/install/">Install Terma</a>, then choose either the CLI or MCP. Both use the same named sessions.</p>
          <p>{discovery}</p>
          <p>{verification}</p>
        </div>
        <Recipes items={quickstarts} label="Quickstart interface" />
      </section>
      <section class="agent-tasks">
        <h2>Choose a task</h2>
        <div>{tasks.map(task => (
          <a href={task.href}>
            <h3>{task.title} <ArrowRight size={18} aria-hidden="true" /></h3>
            <p>{task.detail}</p>
          </a>
        ))}</div>
      </section>
    </article>
  )
}
