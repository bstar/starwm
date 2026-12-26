// Keep WhatsApp's own linking, contact list, composer and dialogs in place.
// Only the layout changes. Never read chat text, QR data or account state.
(() => {
  const host = document.createElement("div");
  host.id = "whatsapp-panel";
  const shadow = host.attachShadow({mode: "closed"});
  function add(parent, tag, text = "") {
    const el = document.createElement(tag);
    el.textContent = text;
    parent.append(el);
    return el;
  }
  function icon(parent, d) {
    const svg = document.createElementNS("http://www.w3.org/2000/svg", "svg");
    svg.setAttribute("viewBox", "0 0 24 24");
    svg.setAttribute("aria-hidden", "true");
    const path = document.createElementNS(svg.namespaceURI, "path");
    path.setAttribute("d", d);
    svg.append(path);
    parent.append(svg);
  }
  add(shadow, "style", `
    * {box-sizing:border-box}
    header {height:32px;display:flex;align-items:center;padding:0 4px 0 12px;gap:10px;
      color:#e6e9ed;background:#25292d;box-shadow:inset 0 1px #373e44,inset 0 -1px #373e44;
      font:500 13px/18px "IBM Plex Sans",sans-serif}
    strong {font:600 14px/16px "IBM Plex Sans",sans-serif;letter-spacing:.1px}
    header>svg {color:#83e3ae}
    i {flex:1;height:12px;background:radial-gradient(#555c63 .8px,transparent 1px) 0 0/4px 4px}
    small {font:11px/16px "IBM Plex Mono",monospace;color:#a0acb6}
    svg {display:block;width:16px;height:16px;stroke:currentColor;fill:none;stroke-width:1.75;
      stroke-linecap:round;stroke-linejoin:round}
    header>svg {width:18px;height:18px}
    nav {display:flex}
    nav button {display:flex;gap:6px}
    button:disabled {opacity:.4;cursor:default}
    @media(max-width:455px){nav svg{display:none}}
    [hidden] {display:none}
    button {display:grid;place-items:center;height:32px;min-width:32px;padding:0 9px;border:0;
      background:transparent;color:#b0bac3;font:inherit;cursor:pointer}
    button:enabled:hover {background:#373e44;color:#fff}
    button:focus-visible {outline:1px solid #83e3ae;outline-offset:-2px}
    button[aria-pressed="true"] {color:#83e3ae;box-shadow:inset 0 -2px;background:#233631}
    @media(max-width:365px){header{gap:5px;padding-left:7px}strong{letter-spacing:.5px}
      small{display:none}button{padding:0 5px}}
  `);
  const bar = add(shadow, "header");
  icon(bar, "M4 16.7a9.3 9.3 0 1 1 3.35 3.35L2.7 21.3ZM9 7.5l1.5 2.4-1 1.2q1.25 2.25 3.6 3.4l1.2-1 2.2 1.4q-.6 2.6-4.1.9-3.1-1.5-4.5-4.8Q6.8 8.3 9 7.5Z");
  add(bar, "strong", "WhatsApp");
  add(bar, "i");
  const domain = add(bar, "small", "web.whatsapp.com");
  const nav = add(bar, "nav");
  nav.setAttribute("aria-label", "Panel view");
  function paneButton(label, path, title) {
    const button = add(nav, "button");
    icon(button, path);
    add(button, "span", label);
    button.title = title;
    return button;
  }
  const list = paneButton("Chats", "M4 5h1m4 0h11M4 12h1m4 0h11M4 19h1m4 0h11",
    "All conversations and new chat (Alt+L)");
  const thread = paneButton("Thread", "M3 4h18v13H9l-5 4v-4H3Z", "Show the conversation and quick switcher");
  const refresh = add(bar, "button");
  refresh.setAttribute("aria-label", refresh.title = "Refresh WhatsApp");
  icon(refresh, "M20 9a8 8 0 1 0 .1 6M20 3v6h-6");
  refresh.onclick = () => location.reload();

  let side, main, sideBox, mainBox;
  let view = "chats";
  function show(requested) {
    view = mainBox ? requested : "chats";
    nav.hidden = !sideBox;
    domain.hidden = !nav.hidden;
    thread.disabled = !mainBox;
    list.setAttribute("aria-pressed", String(view === "chats"));
    thread.setAttribute("aria-pressed", String(view === "thread"));
    if (nav.hidden) delete host.dataset.pane;
    else host.dataset.pane = view;
  }
  list.onclick = () => show("chats");
  thread.onclick = () => show("thread");
  document.addEventListener("keydown", event => {
    if (nav.hidden || !mainBox || !event.altKey || event.ctrlKey || event.metaKey || event.shiftKey ||
        event.code !== "KeyL" || event.repeat) return;
    event.preventDefault();
    show(view === "chats" ? "thread" : "chats");
    nav.querySelector('[aria-pressed="true"]').focus();
  });
  // Follow a chosen row, including when WhatsApp reuses the open thread.
  function selectRow(event) {
    if (!side?.contains(event.target) ||
        !event.target.closest('#pane-side [role="row"], #pane-side [role="listitem"], #pane-side [role="button"], #pane-side [data-testid="cell-frame-container"]')) return;
    if (event.target.closest('[aria-haspopup], [role="menu"], [data-icon="down"]')) return;
    requestAnimationFrame(() => { if (main?.isConnected) show("thread"); });
  }
  document.addEventListener("click", selectRow, true);
  document.addEventListener("keydown", event => {
    if (event.key === "Enter") selectRow(event);
  }, true);

  // A mouse wheel already scrolls WhatsApp's virtual list. Map horizontal
  // touchpad swipes to that same scroll axis only inside the top strip.
  function scrollStrip(event) {
    if (host.dataset.pane !== "thread" || event.ctrlKey ||
        Math.abs(event.deltaX) <= Math.abs(event.deltaY)) return;
    const pane = event.target.closest("#pane-side");
    if (!pane || pane.scrollHeight <= pane.clientHeight) return;
    event.preventDefault();
    const unit = event.deltaMode === 1 ? 16 : event.deltaMode === 2 ? pane.clientHeight : 1;
    pane.scrollTop += event.deltaX * unit;
  }

  // Pick the two branches at their common layout container. Preserve the
  // navigation actions and any modal layers outside those branches.
  function sync() {
    if (!host.isConnected) document.documentElement.append(host);
    const nextSide = document.getElementById("side");
    const nextMain = document.getElementById("main");
    if (side === nextSide && main === nextMain && (!sideBox || sideBox.isConnected) &&
        (!mainBox || mainBox.isConnected)) return;
    if (sideBox) delete sideBox.dataset.starBox;
    if (mainBox) delete mainBox.dataset.starBox;
    const opened = nextMain && nextMain !== main;
    if (side !== nextSide) {
      side?.removeEventListener("wheel", scrollStrip);
      side = nextSide;
      side?.addEventListener("wheel", scrollStrip, {passive: false});
    }
    main = nextMain;
    sideBox = side;
    mainBox = main;
    if (side && main) {
      while (!sideBox.parentElement.contains(main)) sideBox = sideBox.parentElement;
      while (!mainBox.parentElement.contains(side)) mainBox = mainBox.parentElement;
      if (sideBox === mainBox || sideBox.parentElement !== mainBox.parentElement) {
        sideBox = mainBox = null;
      }
    }
    if (sideBox) sideBox.dataset.starBox = "chats";
    if (mainBox) mainBox.dataset.starBox = "thread";
    show(opened ? "thread" : view);
  }
  sync();
  new MutationObserver(sync).observe(document.documentElement, {childList: true, subtree: true});
})();

// Keep WhatsApp's own numeric title when it supplies one. Some views use only
// an unread badge, so signal that state without copying names or message text.
(() => {
  const badge = [
    '#pane-side [data-testid="icon-unread-count"]',
    '#pane-side [data-testid="unread-count"]',
    '#pane-side [aria-label$=" unread messages" i]',
    '#pane-side [aria-label$=" unread message" i]',
    '[data-testid="navbar-primary-section"] [aria-label*="unread chat" i]',
  ].join(",");
  let pending = false;
  function update() {
    pending = false;
    const title = document.title.replace(/^• /, "");
    const dot = !/^\(\d+\+?\)/.test(title) && document.querySelector(badge);
    const next = dot ? "• " + (title || "WhatsApp") : title;
    if (document.title !== next) document.title = next;
  }
  function schedule() {
    if (pending) return;
    pending = true;
    setTimeout(update, 150);
  }
  new MutationObserver(schedule).observe(document.documentElement, {
    childList: true, subtree: true, attributeFilter: ["aria-label"],
  });
  update();
})();
