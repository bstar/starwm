// node tests/whatsapp_panel.cjs — offline layout check in a disposable profile.
const fs = require('node:fs')
const path = require('node:path')
const os = require('node:os')
const { execFileSync } = require('node:child_process')
const { pathToFileURL } = require('node:url')
const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'whatsapp-layout-'))
const source = (name, app = 'whatsapp') => fs.readFileSync(path.join(__dirname, '../share', app, name), 'utf8')
const fixture = path.join(dir, 'fixture.html')
const rows = [0, 1].map(i => `
  <div role="row" style="position:absolute;width:100%;height:76px;transform:translateY(${i*76}px)">
    <div data-testid="cell-frame-container">
      <div><div><div></div></div></div>
      <div><div data-testid="cell-frame-title"><span dir="auto">Example ${i}</span></div></div>
    </div>
  </div>`).join('')
try {
  fs.writeFileSync(fixture, `<!doctype html><style>
    body{margin:0} #app{position:absolute;width:100%}
    .two{display:flex;position:relative;min-width:1000px;height:100%}
    .two>header{width:64px} #left{flex:0 0 380px} #right{flex:1}
    #side,#pane-side,#main{height:100%}
    [data-testid=drawer-middle]{position:absolute;left:50%;height:100%;border-left:1px solid;pointer-events:none}
    ${source('panel.css')}
  </style><div id="app"><div><div><div><div class="two">
    <header data-testid="chatlist-header"></header>
    <div data-testid="drawer-middle"></div>
    <div id="left"><header><span data-testid="wa-wordmark">WhatsApp</span></header>
      <div id="side"><div id="pane-side"><div role="grid" style="position:relative">${rows}</div></div></div>
    </div>
    <div id="right"><section style="min-width:504px">Intro</section></div>
  </div></div></div></div></div>
  <script>${source('panel.js')}</script>
  <script>
    const q = s => document.querySelector(s)
    const rect = s => q(s).getBoundingClientRect()
    const check = (ok, label) => { if (!ok) throw Error(label) }
    const wait = () => new Promise(resolve => setTimeout(resolve, 50))
    const toggle = () => document.dispatchEvent(new KeyboardEvent('keydown', {code:'KeyL',altKey:true}))
    let selected = -1
    document.querySelectorAll('[role=row]').forEach((row, i) => row.onclick = () => {
      if (!q('#main')) q('#right').innerHTML = '<div id="main"><header>Conversation</header></div>'
      selected = i
    })
    async function test() {
      check(rect('#side').width > 0, 'signed-in list hidden')
      document.title = 'WhatsApp'
      const badge = document.createElement('span')
      badge.setAttribute('aria-label', '1 unread message')
      q('#pane-side').append(badge)
      const settle = () => new Promise(resolve => setTimeout(resolve, 200))
      await settle()
      check(document.title === '• WhatsApp', 'unread badge')
      document.title = '(2) WhatsApp'
      await settle()
      check(document.title === '(2) WhatsApp', 'native unread count')
      badge.remove()
      document.title = 'WhatsApp'
      await settle()
      check(document.title === 'WhatsApp', 'clear unread')
      check(rect('#side').width === innerWidth, 'intro obscures list')
      q('[role=row]').click()
      await wait()
      check(rect('#main').width === innerWidth && rect('#main').y === 88, 'full-width chat')
      check(rect('#left').height === 56 && rect('#left').width === innerWidth, 'strip size')
      const second = document.querySelectorAll('[data-testid=cell-frame-container]')[1].getBoundingClientRect()
      check(second.x === 76 && second.y === 32, 'quick switch position')
      q('[role=row]').setAttribute('aria-selected', 'true')
      const card = q('[data-testid=cell-frame-container]')
      const underline = getComputedStyle(card, '::after')
      check(underline.width === '26px' && underline.height === '2px', 'selection marker')
      check(getComputedStyle(card).backgroundColor === 'rgba(0, 0, 0, 0)', 'no black tile')
      check(getComputedStyle(q('[dir=auto]')).textAlign === 'center', 'centered names')
      document.elementFromPoint(second.x+30, second.y+20).click()
      check(selected === 1, 'quick switch target')
      await wait()
      toggle()
      check(!rect('#main').width && rect('#side').width === innerWidth, 'show chats')
      toggle()
      check(rect('#main').width === innerWidth, 'return to thread')
      q('#main').remove()
      await wait()
      check(rect('#side').width === innerWidth, 'return to list on close')
    }
    test().then(() => document.title = 'PASS', e => document.title = e.message)
  </script>`)
  function checkPage(width) {
    const browser = fs.existsSync('/usr/lib/chromium/chromium') ? '/usr/lib/chromium/chromium' : 'chromium'
    const output = execFileSync(browser, ['--headless', '--disable-gpu', '--disable-background-networking',
      '--no-first-run', '--user-data-dir=' + path.join(dir, 'profile'), '--window-size=' + width + ',850',
      '--virtual-time-budget=1200', '--dump-dom', pathToFileURL(fixture).href],
      {encoding:'utf8', stdio:['ignore','pipe','pipe'],timeout:15000})
    const result = output.match(/<title>(.*?)<\/title>/)?.[1]
    if (result !== 'PASS') throw Error(width + 'px: ' + (result || 'test did not finish'))
  }
  for (const width of [380, 586, 1040, 1500]) {
    checkPage(width)
    console.log('WhatsApp layout and alerts passed at ' + width + 'px')
  }
  fs.writeFileSync(fixture, `<!doctype html><title>Home / X</title>
    <style>body {margin:0;display:flex} header {width:70px} header div, nav {display:flex;flex-direction:column}
      ${source('panel.css', 'startwitter')}</style>
    <header role="banner"><div><div><nav><a href="/messages"></a><a href="/home"></a></nav></div></div></header>
    <main role="main"><div><div data-testid="primaryColumn"><span>12</span></div></div></main>
    <script>${source('panel.js', 'startwitter')}</script>
    <script>
      const inbox = document.querySelector('a[href="/messages"]')
      const wait = () => new Promise(resolve => setTimeout(resolve, 210))
      async function check() {
        if (document.title !== 'Home / X') throw Error('unrelated count')
        const header = document.querySelector('header'), main = document.querySelector('main')
        if (header.offsetWidth || main.offsetWidth !== innerWidth) throw Error('side navigation visible')
        document.documentElement.dataset.starNavigation = 'open'
        if (header.offsetWidth !== innerWidth || header.offsetHeight !== 44 ||
            main.offsetWidth !== innerWidth || main.getBoundingClientRect().top !== 116 ||
            document.querySelector('a[href="/home"]').offsetLeft <= inbox.offsetLeft) throw Error('shortcut row')
        document.documentElement.dataset.starNavigation = 'closed'
        inbox.innerHTML = '<span>2</span>'
        await wait()
        if (document.title !== '• Home / X') throw Error('inbox badge')
        inbox.replaceChildren()
        await wait()
        if (document.title !== 'Home / X') throw Error('badge stayed on')
      }
      check().then(() => document.title = 'PASS', e => document.title = e.message)
    </script>`)
  for (const width of [380, 586, 1040]) checkPage(width)
  console.log('X full-width timeline, horizontal shortcuts and inbox alerts passed')
} finally {
  fs.rmSync(dir, {recursive:true})
}
