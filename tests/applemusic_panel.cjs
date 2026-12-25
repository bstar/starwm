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
    .shelf-grid__list{display:grid;grid-auto-flow:column;grid-auto-columns:144px;
      overflow-x:auto;width:100vw;margin-left:-25px;padding:0 25px}
    ${source('panel.css')}</style>
    <div class="app-container">
      <div class="header"><nav class="navigation">
        <div class="navigation-item__search"><a href="#search" class="navigation-item__link">Search</a></div>
        <button class="signin">Sign In</button>
      </nav></div>
      <div class="scrollable-page"><main>
        <div class="shelf-grid shelf-grid--full-width"><div class="shelf-grid__body">
          <div class="shelf-grid__list shelf-grid__list--grid-type-G">
            ${'<div class="shelf-grid__list-item">Music</div>'.repeat(8)}
          </div>
        </div></div>
      </main></div>
    </div>
    <form><input type="password"></form>
    <script>${source('visibility.js')}</script>
    <script>${source('panel.js')}</script>
    <script>
      const q = s=>document.querySelector(s)
      const check = ok=>{if(!ok) throw Error("panel regression")}
      const password=q('input'), eye=q('[aria-label="Show password"]')
      check(password.type==='password' && eye.type==='button')
      eye.click()
      check(password.type==='text' && eye.title==='Hide password')
      eye.click()
      check(password.type==='password')
      for(const [target,event] of [[window,new Event('blur')],[q('form'),new Event('submit')],[password,new KeyboardEvent('keydown',{key:'Escape'})]]) {
        eye.click()
        target.dispatchEvent(event)
        check(password.type==='password')
      }
      q('form').remove()
      const header=q('.header'), toggle=q('#pt-music button')
      check(header.inert && q('main').offsetWidth===innerWidth)
      check(q('#pt-music').scrollWidth<=innerWidth)
      const page=q('.scrollable-page'), row=q('.shelf-grid__list')
      for (const width of [360,480,599,658]) {
        page.style.width=width+'px'
        const count=width<410?2:width<570?3:4
        const box=row.getBoundingClientRect()
        check(page.scrollWidth===page.clientWidth && page.clientWidth===width)
        check(Math.abs(row.children[count-1].getBoundingClientRect().right-box.right)<1)
        check(row.children[count].getBoundingClientRect().left>=box.right)
        check(row.scrollWidth>row.clientWidth)
      }
      page.style.width=''
      toggle.click()
      check(!header.inert && header.offsetWidth===innerWidth)
      toggle.dispatchEvent(new KeyboardEvent('keydown',{key:'Escape',bubbles:true}))
      check(header.inert)
      q('[data-tab=search]').click()
      check(location.hash==='#search')
      let prompts=0
      q('.signin').onclick=()=>prompts++
      const playlists=q('[data-tab=playlists]'), recent=q('[data-tab=recent]')
      check(q('.pt-sign').textContent==='Sign In')
      for(const b of [q('.pt-sign'),playlists,recent]) b.click()
      check(prompts===3 && header.inert)
      q('.signin').remove()
      q('nav').insertAdjacentHTML('beforeend','<a href="/us/library/recently-added">Recently Added</a><div class="navigation-items--playlists"><a href="#mix">Mix</a></div>')
      queueMicrotask(()=>{
        check(!eye.isConnected && q('.pt-sign').textContent==='Signed in')
        let routed=false
        q('a[href*="recently-added"]').onclick=e=>{e.preventDefault();routed=true}
        playlists.click()
        check(!header.inert && playlists.getAttribute('aria-expanded')==='true')
        q('a[href="#mix"]').click()
        check(location.hash==='#mix' && header.inert)
        recent.click()
        check(routed && header.inert)
        q('nav').insertAdjacentHTML('beforeend','<button class="signin">Sign In</button>')
        queueMicrotask(()=>{
          check(q('.pt-sign').textContent==='Sign In')
          document.body.dataset.passed='yes'
        })
      })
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
