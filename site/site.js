const steps = [...document.querySelectorAll('.commands button')]
const frames = document.querySelectorAll('#demo figure img')
const reply = document.querySelector('#demo figcaption')
const previous = document.querySelector('#previous')
const next = document.querySelector('#next')
const toggle = document.querySelector('#toggle')
const counter = document.querySelector('#counter')
const modes = document.querySelectorAll('.modes button')
const operation = document.querySelector('#operation')
const snippet = document.querySelector('.operation code')
const last = steps.length - 1
let current = 0
let timer

function replayCode({ action, key, wait }) {
  const input = key === 'arrowDown' ? 'down' : key
  if (action === 'launch') {
    return {
      mcp: `start_session {"name":"demo","command":["python3","theme.py"]}\nwait_for_text {"name":"demo","text":"${wait}"}`,
      cli: `terma start demo -- python3 theme.py\nterma wait demo "${wait}"`,
      tape: `Session terma-theme-demo\nViewport 48 11\nLaunch "python3" "theme.py"\nWait "${wait}"`,
    }
  }
  if (key) {
    return {
      mcp: `interact ${JSON.stringify({ name: 'demo', input: [{ type: 'key', key }], waitFor: wait })}`,
      cli: `terma interact demo ${input} --wait-for "${wait}"`,
      tape: `Key ${input}\nWait "${wait}"`,
    }
  }
  return {
    mcp: 'get_screen {"name":"demo"}',
    cli: 'terma show demo',
    tape: `Wait "${wait}"${action === 'verify' ? '\nStop' : ''}`,
  }
}

const calls = steps.map(step => replayCode(step.dataset))
const tape = calls.map(call => call.tape).join('\n') + '\n'
for (const link of document.querySelectorAll('a[download="theme.tape"]')) {
  link.href = `data:text/plain;charset=utf-8,${encodeURIComponent(tape)}`
  link.hidden = false
}
document.querySelector('#local-tape').hidden = false

function showOperation() {
  document.querySelector('.operation [role="status"]').textContent = ''
  const mode = document.querySelector('.modes [aria-pressed="true"]').value
  operation.textContent = { mcp: 'MCP tool calls', cli: 'Shell commands', tape: 'theme.tape' }[mode]
  snippet.textContent = calls[current][mode]
}

function selectOne(buttons, select) {
  for (const button of buttons) {
    button.addEventListener('click', () => {
      for (const item of buttons) item.setAttribute('aria-pressed', String(item === button))
      select(button.value)
    })
  }
}

selectOne(modes, () => {
  pause()
  showOperation()
})

const handoff = document.querySelector('#handoff')
const instructions = {
  new: handoff.textContent,
  existing: 'Use Terma to inspect the existing session. Find it with terma list or list_sessions. Confirm the target with terma show or get_screen. Ask me if more than one could match. Do not launch a second copy. Leave the session running and ask before restarting it.',
  workspace: 'Use Terma in the shared workspace. Inspect its windows and panes first. Confirm the intended pane and use its stable pane ID for every read, action, and wait. Do not switch my view, close panes, or stop the workspace.',
}
selectOne(document.querySelectorAll('.handoffs button'), mode => {
  handoff.textContent = instructions[mode]
  document.querySelector('.instructions [role="status"]').textContent = ''
})

const recipe = document.querySelector('#run-replay')
for (const link of document.querySelectorAll('a[href="#run-replay"]')) {
  link.addEventListener('click', () => { recipe.open = true })
}

function pause() {
  clearInterval(timer)
  timer = undefined
  toggle.setAttribute('aria-label', current === last ? 'Restart replay' : 'Play replay')
  toggle.querySelector('use').setAttribute('href', '#play')
}

function showStep(index) {
  steps[current].removeAttribute('aria-current')
  current = index
  const step = steps[index]
  step.setAttribute('aria-current', 'step')
  counter.textContent = `${String(index + 1).padStart(2, '0')} / ${String(steps.length).padStart(2, '0')}`
  previous.disabled = index === 0
  next.disabled = index === last
  for (const frame of frames) {
    frame.hidden = frame.id !== step.dataset.frame
  }
  reply.hidden = index !== last
  showOperation()
  if (index === last || !timer) pause()
}

function play() {
  if (current === last) showStep(0)
  toggle.setAttribute('aria-label', 'Pause replay')
  toggle.querySelector('use').setAttribute('href', '#pause')
  timer = setInterval(() => showStep(current + 1), 2800)
}

function jump(index) {
  pause()
  showStep(index)
}

steps.forEach((step, index) => step.addEventListener('click', () => jump(index)))
previous.addEventListener('click', () => jump(current - 1))
next.addEventListener('click', () => jump(current + 1))
toggle.addEventListener('click', () => timer ? pause() : play())
document.querySelector('#watch').addEventListener('click', () => {
  jump(0)
  play()
})
document.addEventListener('visibilitychange', () => {
  if (document.hidden) pause()
})

for (const code of document.querySelectorAll('pre code')) {
  const copy = document.createElement('button')
  copy.setAttribute('aria-label', code.dataset.copy || 'Copy code')
  copy.innerHTML = '<svg aria-hidden="true"><use href="#copy"/></svg><span role="status"></span>'
  const status = copy.querySelector('span')
  let reset
  copy.addEventListener('click', async () => {
    if (code === snippet) pause()
    const text = code.textContent
    clearTimeout(reset)
    try {
      await navigator.clipboard.writeText(text)
      if (text !== code.textContent) return
      status.textContent = 'Copied'
    } catch {
      if (text !== code.textContent) return
      const range = document.createRange()
      range.selectNodeContents(code)
      const selection = window.getSelection()
      selection.removeAllRanges()
      selection.addRange(range)
      status.textContent = 'Selected for manual copy'
    }
    reset = setTimeout(() => { status.textContent = '' }, 2000)
  })
  code.after(copy)
}

showOperation()
