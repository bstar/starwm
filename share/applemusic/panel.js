// Keep Apple's router, account dialogs, library and playback controls intact.
(() => {
  let openLibrary = location.hash === '#pt-library'
  function mount() {
    const app = document.querySelector('.app-container')
    // Use the same seek control Apple binds to its expanded player.
    const mini = app?.querySelector('.mini-player')
    const body = mini?.querySelector('.mini-player__body')
    if (body && !mini.querySelector('amp-playback-controls-progress, .mini-player__progress')) {
      const seek = document.createElement('amp-playback-controls-progress')
      seek.className = 'pt-seek'
      seek.setAttribute('aria-label', 'Playback position')
      seek.addEventListener('click', event => event.stopPropagation())
      const rail = document.createElement('div')
      rail.className = 'pt-rail'
      rail.append(seek)
      body.append(rail)
    }
    const header = app?.querySelector(':scope > .header')
    const nav = header?.querySelector('nav.navigation')
    if (!nav || !app.querySelector('.scrollable-page') || !nav.querySelector('.navigation-item__link')) return
    const existing = app.querySelector('#pt-music')
    if (existing?.nav === nav) {
      existing.sync()
      return
    }
    existing?.remove()
    const bar = document.createElement('div')
    bar.id = 'pt-music'
    bar.nav = nav
    const button = (label, title, click) => {
      const el = document.createElement('button')
      el.type = 'button'
      el.textContent = label
      el.title = title
      el.setAttribute('aria-label', title)
      el.onclick = click
      bar.append(el)
      return el
    }
    const toggle = button('☰', 'Library and account', () => expand(header.inert))
    function expand(open, playlists = false) {
      app.classList.toggle('pt-playlists', open && playlists)
      playlist.setAttribute('aria-expanded', String(open && playlists))
      header.inert = !open
      app.classList.toggle('pt-library', open)
      toggle.setAttribute('aria-expanded', String(open))
    }
    for (const [key,label] of [['search','Search'],['home','Home'],['new','New'],['radio','Radio']]) {
      const el = button(label,label,()=>{
        const link = nav.querySelector('.navigation-item__'+key+' a')
        expand(!link)
        link?.click()
      })
      el.dataset.tab = key
    }
    const signIn = () => nav.querySelector('button.signin')
    const recentLink = () => nav.querySelector('a[href*="/library/recently-added"],.navigation-item__recently-added a')
    function requireLogin() {
      const sign = signIn()
      if (!sign) return false
      expand(false)
      sign.click()
      return true
    }
    const playlist = button('Playlists','My playlists',()=>{
      if (requireLogin()) return
      const open = !app.classList.contains('pt-playlists')
      expand(open, open)
      if (!open) return
      // Keep Apple's playlist tree live, including lazy loading and folders.
      const first = nav.querySelector('.navigation-items--playlists, [class*="playlist-folder"], a[href*="/library/playlist/"], a[href*="/playlist/"]')
      first?.scrollIntoView({block:'start',inline:'nearest'})
    })
    playlist.dataset.tab = 'playlists'
    const recent = button('Recently Added','Recently Added',()=>{
      if (requireLogin()) return
      const link = recentLink()
      expand(!link)
      link?.click()
    })
    recent.dataset.tab = 'recent'
    const account = button('Account','Apple Music account',()=>{
      if (!requireLogin()) expand(header.inert || app.classList.contains('pt-playlists'))
    })
    account.className = 'pt-sign'
    bar.sync = () => {
      const signedOut = !!signIn()
      const connected = !signedOut && !!nav.querySelector('a[href*="/library/"],button.signout,.navigation-item__recently-added')
      const label = signedOut ? 'Sign In' : connected ? 'Signed in' : 'Account'
      if (account.textContent !== label) {
        account.textContent = label
        account.title = signedOut ? 'Sign in to Apple Music' : connected ? 'Signed in · Apple Music account' : 'Apple Music account'
        account.setAttribute('aria-label',account.title)
      }
      account.classList.toggle('pt-connected',connected)
      if (openLibrary && (signedOut || recentLink())) {
        openLibrary = false
        recent.click()
      }
    }
    header.addEventListener('click', e=>{
      if (e.target.closest('a, button.signin')) expand(false)
    })
    app.addEventListener('pointerdown', e=>{
      if (!header.inert && !header.contains(e.target) && !bar.contains(e.target)) expand(false)
    })
    app.addEventListener('keydown', e=>{
      if (e.key === 'Escape' && !header.inert) { expand(false); toggle.focus() }
    })
    expand(false)
    app.append(bar)
    app.classList.add('pt-panel')
    bar.sync()
  }
  new MutationObserver(mount).observe(document,{childList:true,subtree:true})
  mount()
})()
