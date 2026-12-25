// Keep Apple's router, account dialogs, library and playback controls intact.
(() => {
  function mount() {
    const app = document.querySelector('.app-container')
    const header = app?.querySelector(':scope > .header')
    const nav = header?.querySelector('nav.navigation')
    if (!nav || !app.querySelector('.scrollable-page') || !nav.querySelector('.navigation-item__link')) return
    const existing = app.querySelector('#pt-music')
    if (existing?.header === header) return
    existing?.remove()
    const bar = document.createElement('div')
    bar.id = 'pt-music'
    bar.header = header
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
    function expand(open) {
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
    const account = button('Sign In','Sign in to Apple Music',()=>{
      const sign = nav.querySelector('button.signin')
      expand(!sign)
      sign?.click()
    })
    account.className = 'pt-sign'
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
  }
  new MutationObserver(mount).observe(document.body,{childList:true,subtree:true})
  mount()
})()
