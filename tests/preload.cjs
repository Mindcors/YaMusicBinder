const { ipcRenderer } = require('electron')
window.addEventListener('click', event => {
    const button = event.target
    if (button.hasAttribute('aria-pressed')) button.ariaPressed = String(button.ariaPressed !== 'true')
    if (button.innerText === 'Следующая песня') button.disabled = true
    const target = button.closest('section') ? 'player' : 'outside'
    ipcRenderer.send('button', [target, button.innerText, button.ariaPressed].filter(Boolean).join(' '))
})
