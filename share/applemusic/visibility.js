// Only change the native field's presentation. Apple owns its contents and submission.
(() => {
  let field, eye, timeout
  const resize = new ResizeObserver(position)
  function position() {
    if (!field) return
    const rect = field.getBoundingClientRect()
    eye.hidden = !rect.width || !rect.height
    eye.style.left = (rect.right - 40) + 'px'
    eye.style.top = (rect.top + (rect.height - 32) / 2) + 'px'
  }
  function reveal(show) {
    clearTimeout(timeout)
    if (!field) return
    field.type = show ? 'text' : 'password'
    eye.title = show ? 'Hide password' : 'Show password'
    eye.setAttribute('aria-label', eye.title)
    eye.setAttribute('aria-pressed', String(show))
    eye.querySelector('path:last-child').style.display = show ? '' : 'none'
    if (show) timeout = setTimeout(mask, 15000)
  }
  function mask() { reveal(false) }
  function sync() {
    if (field?.isConnected && field.getClientRects().length) return
    if (field) {
      mask()
      resize.disconnect()
      eye.remove()
      field.style.paddingRight = eye.originalPadding
      field = null
    }
    field = [...document.querySelectorAll('input[type=password]')].find(el =>
      el.getClientRects().length && !el.disabled && el.autocomplete !== 'one-time-code')
    if (!field) return
    eye = document.createElement('button')
    eye.type = 'button'
    eye.originalPadding = field.style.paddingRight
    field.style.paddingRight = '44px'
    eye.style.cssText = 'position:fixed;z-index:2147483647;width:32px;height:32px;padding:5px;border:none;border-radius:6px;background:transparent;color:inherit;cursor:pointer;line-height:1'
    eye.innerHTML = '<svg width="22" height="22" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round"><path d="M2 12Q12 -2 22 12Q12 26 2 12Z"/><circle cx="12" cy="12" r="3"/><path d="M4 4L20 20"/></svg>'
    eye.onmousedown = e => e.preventDefault()
    eye.onclick = () => reveal(field.type === 'password')
    mask()
    ;(field.closest('dialog[open]') || document.body).append(eye)
    resize.observe(field)
    position()
  }
  window.addEventListener('resize', position)
  window.addEventListener('scroll', position, true)
  window.addEventListener('blur', mask)
  document.addEventListener('visibilitychange', mask)
  document.addEventListener('submit', mask, true)
  document.addEventListener('keydown', e => {
    if (e.key === 'Escape' || (e.key === 'Enter' && e.target === field)) mask()
  }, true)
  new MutationObserver(sync).observe(document, {subtree:true, childList:true, attributes:true, attributeFilter:['disabled','hidden','type']})
  sync()
})()
