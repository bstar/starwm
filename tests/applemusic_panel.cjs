// Exercise the panel in Chromium without an account, network, or music playback.
const fs = require('node:fs')
const path = require('node:path')
const os = require('node:os')
const {execFileSync} = require('node:child_process')
const {pathToFileURL} = require('node:url')
const tmp = fs.mkdtempSync(path.join(os.tmpdir(), 'applemusic-panel-'))
const source = file => fs.readFileSync(path.join(__dirname, '../share/applemusic', file), 'utf8')
try {
  const page = path.join(tmp, 'index.html')
  fs.writeFileSync(page, `<!doctype html><style>
    body{margin:0}.app-container{display:grid;grid-template-columns:203px 1fr}
    .scrollable-page{grid-column:1/-1;padding-left:203px}
    ${source('panel.css')}</style>
    <div class="app-container">
      <div class="header"><nav class="navigation">
        <div class="navigation-item__search"><a href="#search" class="navigation-item__link">Search</a></div>
        <button class="signin">Sign In</button>
      </nav></div>
      <div class="scrollable-page"><main>Music</main></div>
    </div>
    <script>${source('panel.js')}</script>
    <script>
      const q = s=>document.querySelector(s)
      const check = ok=>{if(!ok) throw Error("panel regression")}
      const header=q('.header'), toggle=q('#pt-music button')
      check(header.inert && q('main').offsetWidth===innerWidth)
      check(q('#pt-music').scrollWidth<=innerWidth)
      toggle.click()
      check(!header.inert && header.offsetWidth===innerWidth)
      toggle.dispatchEvent(new KeyboardEvent('keydown',{key:'Escape',bubbles:true}))
      check(header.inert)
      q('[data-tab=search]').click()
      check(location.hash==='#search')
      let signed=false
      q('.signin').onclick=()=>signed=true
      q('.pt-sign').click()
      check(signed && header.inert)
      document.body.dataset.passed='yes'
    </script>`)
  for (const width of [360, 599, 900]) {
    const html = execFileSync('/usr/lib/chromium/chromium', [
      '--headless=new','--no-first-run','--disable-background-networking',
      '--user-data-dir='+tmp+'/browser','--window-size='+width+',800',
      '--dump-dom',pathToFileURL(page).href
    ], {encoding:'utf8',stdio:['ignore','pipe','pipe'],timeout:15000})
    if (!html.includes('data-passed="yes"')) throw Error('Failed at width '+width)
    console.log('PASS navigation and sign-in handoff at '+width)
  }
} finally {
  fs.rmSync(tmp,{recursive:true,force:true})
}
