const steps = [...document.querySelectorAll('.commands button')]
const frames = document.querySelectorAll('#demo figure img')
const reply = document.querySelector('#demo figcaption')
const previous = document.querySelector('#previous')
const next = document.querySelector('#next')
const toggle = document.querySelector('#toggle')
const counter = document.querySelector('#counter')
const last = steps.length - 1
let current = 0
let timer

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
  copy.setAttribute('aria-label', 'Copy code')
  copy.innerHTML = '<svg aria-hidden="true"><use href="#copy"/></svg><span role="status"></span>'
  const status = copy.querySelector('span')
  let reset
  copy.addEventListener('click', async () => {
    clearTimeout(reset)
    try {
      await navigator.clipboard.writeText(code.textContent)
      status.textContent = 'Copied'
    } catch {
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
