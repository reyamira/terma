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

function showOperation() {
  document.querySelector('.operation [role="status"]').textContent = ''
  const { key, wait } = steps[current].dataset
  const cli = document.querySelector('.modes [aria-pressed="true"]').value === 'cli'
  if (cli) {
    operation.textContent = 'Shell'
    snippet.textContent = key
      ? `terma send demo ${key === 'arrowDown' ? 'down' : key}\nterma wait demo "${wait}"`
      : 'terma show demo'
  } else {
    operation.textContent = key ? 'interact · arguments' : 'get_screen · arguments'
    snippet.textContent = JSON.stringify(key
      ? { name: 'demo', input: [{ type: 'key', key }], waitFor: wait }
      : { name: 'demo' })
  }
}

for (const mode of modes) {
  mode.addEventListener('click', () => {
    pause()
    for (const button of modes) button.setAttribute('aria-pressed', String(button === mode))
    showOperation()
  })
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
