const { app, BrowserWindow, ipcMain } = require('electron')
const { appendFileSync, existsSync } = require('node:fs')
const { join } = require('node:path')
const folder = process.argv[2]
const log = message => appendFileSync(join(folder, 'events.log'), message + '\n')
app.setPath('userData', join(folder, 'electron'))
app.whenReady().then(async () => {
    const player = new BrowserWindow({
        width: 540, height: 300, show: false, frame: false,
        webPreferences: { preload: join(__dirname, 'preload.cjs') },
    })
    player.on('show', () => log('shown'))
    player.on('focus', () => log('focused'))
    ipcMain.on('button', (_, name) => log(name))
    const buttons = '<button aria-pressed="false">Нравится</button><button aria-pressed="false">Не нравится</button>'
        + '<button>Предыдущая песня</button><button>Следующая песня</button>'
        + '<button>Воспроизведение</button><button>Выключить звук</button>'
        + '<button aria-pressed="false">В случайном порядке</button><button>Повтор</button>'
        + '<input aria-label="Управление громкостью" type="range" min="0" max="1" step="0.01" value="0.66">'
        + '<input aria-label="Управление таймкодом" aria-valuetext="30 секунд / 3 минуты" type="range" min="0" max="180" value="30">'
    const playerBar = process.argv[3] === 'bar'
        ? `<section aria-labelledby="name"><div><h3 id="name">Плеер</h3><div>${buttons}</div></div></section>`
        : `<section aria-label="Плеер" role="region">${buttons}</section>`
    const page = `<html lang="ru"><body>${buttons}${playerBar}${buttons}</body></html>`
    await player.loadURL('data:text/html;charset=utf-8,' + encodeURIComponent(page))
    log('ready')
    setInterval(() => {
        if (existsSync(join(folder, 'done'))) app.quit()
    }, 100)
    setTimeout(() => app.quit(), 30000)
})
