const { ipcRenderer } = require('electron')
window.addEventListener('click', event => {
    const button = event.target
    if (button.tagName !== 'BUTTON') return
    if (button.hasAttribute('aria-pressed')) button.ariaPressed = String(button.ariaPressed !== 'true')
    if (button.innerText === 'Следующая песня') button.disabled = true
    const target = button.closest('section') ? 'player' : 'outside'
    ipcRenderer.send('button', [target, button.innerText, button.ariaPressed].filter(Boolean).join(' '))
    const toggles = {
        'Воспроизведение': 'Пауза', 'Пауза': 'Воспроизведение',
        'Выключить звук': 'Включить звук', 'Включить звук': 'Выключить звук',
        'Повтор': 'Повтор списка воспроизведения',
        'Повтор списка воспроизведения': 'Повтор трека', 'Повтор трека': 'Повтор',
    }
    if (toggles[button.innerText]) button.innerText = toggles[button.innerText]
})
window.addEventListener('input', event => {
    const slider = event.target
    const target = slider.closest('section') ? 'player' : 'outside'
    ipcRenderer.send('button', [target, slider.ariaLabel, slider.value].join(' '))
})
